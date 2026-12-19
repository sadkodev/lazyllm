use tracing::info;
use lazyllm_core::llm::LlmMessage;
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use crate::agent_loop::AgentLoop;
use crate::use_cases::chat_management::{ChatService, ChatServiceError};
use crate::prompt_builder::compute_max_tokens;

pub async fn run_agent_loop(
    svc: &mut ChatService,
    user_content: &str,
    event_tx: tokio::sync::mpsc::Sender<lazyllm_core::events::AppEvent>,
    agent_mode: AgentMode,
    cancel_token: Option<tokio_util::sync::CancellationToken>,
) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
    let active_id = svc
        .sessions
        .active_chat_id()
        .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
        .clone();

    let mut active_chat = svc
        .sessions.chats()
        .get(&active_id)
        .cloned()
        .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

    active_chat
        .add_message(MessageRole::User, user_content)
        .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

    svc.index_message(&active_id, MessageRole::User, user_content, &active_chat);

    if svc.rag.is_enabled() {
        tracing::info!("RAG_RETRIEVE | user_message_chars={}", user_content.len());
    }

    let (mut messages, system_tokens) = svc.build_conversation_messages(&active_chat, agent_mode).await?;
    svc.last_system_prompt_tokens = system_tokens;

    let processed_content = svc.process_mentions(user_content).await;
    if let Some(last) = messages.last_mut()
        && last.role == MessageRole::User {
            last.content = processed_content;
        }

    let model_name = svc.llm.current_model().name().to_string();
    let context_limit = svc.llm.provider().get_context_limit();
    let max_tokens = compute_max_tokens(&messages, context_limit);

    let all_defs = svc.get_tool_definitions();
    tracing::info!("TOOL_DEFS | all_defs={}", all_defs.len());
    let tool_definitions = match agent_mode.allowed_tools() {
        None => all_defs,
        Some(allowed) if allowed.is_empty() => Vec::new(),
        Some(allowed) => all_defs.into_iter()
            .filter(|d| allowed.contains(&d.name.as_str()))
            .collect(),
    };

    let allowed_tool_names: Option<Vec<String>> = match agent_mode.allowed_tools() {
        None => None,
        Some(allowed) if allowed.is_empty() => Some(Vec::new()),
        Some(allowed) => Some(allowed.iter().map(std::string::ToString::to_string).collect()),
    };

    info!(
        "AGENT_LOOP_REQ | model={} | msgs={} | max_tok={} | tools={} | mode={:?} | allowed={:?}",
        model_name, messages.len(), max_tokens, tool_definitions.len(), agent_mode, allowed_tool_names
    );

    let mut agent_loop = AgentLoop::new()
        .with_max_tokens(max_tokens)
        // CriticAgent disabled temporarily: produces empty output on this prompt
        // (the new agent prompt is more verbose than the old assistant prompt,
        // and the critic was tuned for shorter responses). Re-enable with
        // .with_critic(2) once CriticAgent is updated to handle the new prompt style.
        // .with_critic(2)
        .with_token_budget(100_000)
        .with_prefix_meter(std::sync::Arc::clone(&svc.prefix_meter))
        .with_journal(std::sync::Arc::clone(&svc.journal));
    // The journal follows the active chat: its saved history is loaded the
    // first time a run happens in it.
    svc.journal.open_session(&active_id);
    if let Some(token) = cancel_token {
        agent_loop = agent_loop.with_cancel_token(token);
    }
    let mut work: Vec<LlmMessage> = Vec::new();

    if agent_mode == AgentMode::Build {
        // Files read in earlier turns: raw tool messages in old sessions, the
        // turn digest in new ones.
        let has_plan_context = messages.iter().any(|m| {
            (m.role == MessageRole::Tool && m.tool_name.as_deref() == Some("read_file"))
                || (crate::turn_digest::is_digest(&m.content) && m.content.contains("- read `"))
        });
        if has_plan_context {
            work.push(LlmMessage {
                role: MessageRole::System,
                content: "You are switching from PLAN to BUILD mode. The plan above is based on files read in earlier turns; their contents are no longer in context. Do NOT explore the project again (no tree/ls). Read only the files you are about to change, once each, then edit them with replace_in_file/write_file.".to_string(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            });
        }
    }

    let chat_history = messages.clone();
    let result = agent_loop
        .run(
            svc.llm.provider(),
            svc.tools.executor(),
            &chat_history,
            &mut work,
            &tool_definitions,
            &allowed_tool_names,
            &event_tx,
            Some(svc.permissions.handle()),
            agent_mode,
        )
        .await
        .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

    let (cleaned, stripped_chars) = lazyllm_core::text_utils::strip_thinking_blocks(&result.content);
    let final_content = if cleaned.is_empty() && stripped_chars > 0 {
        info!("AGENT_LOOP_FINALIZE | EMPTY after stripping — using raw response");
        result.content.clone()
    } else {
        cleaned
    };

    // The turn is kept as a digest of its tool calls plus the final answer:
    // raw tool output would be re-sent on every later turn, unpaired with the
    // calls that produced it (see `turn_digest`).
    if let Some(digest) = crate::turn_digest::turn_digest(&result.messages) {
        active_chat.add_message(MessageRole::System, &digest)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
    }
    if !final_content.trim().is_empty() {
        active_chat.add_message(MessageRole::Assistant, &final_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
    }

    // Record which mode generated the most recent assistant message so future
    // calls can detect a mode change and inject a [MODE CHANGED] notification.
    active_chat.set_last_mode(agent_mode);

    if !final_content.trim().is_empty() {
        svc.index_message(&active_id, MessageRole::Assistant, &final_content, &active_chat);
    }

    svc.sessions.chats_mut().insert(active_id.clone(), active_chat);

    Ok(crate::agent_loop::AgentLoopResult {
        content: final_content,
        messages: result.messages,
        input_tokens: result.input_tokens,
        output_tokens: result.output_tokens,
        terminated_reason: result.terminated_reason,
    })
}
