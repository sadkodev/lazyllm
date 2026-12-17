use tracing::info;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::message::MessageRole;
use lazyllm_core::llm::LlmRequest;
use lazyllm_core::events::AppEvent;
use crate::use_cases::chat_management::{ChatService, ChatServiceError};
use crate::prompt_builder::compute_max_tokens;

/// Run a simple chat completion — no tools, no `agent_loop`.
/// Used for CHAT mode (`AgentMode::None`) where the model answers conversationally.
pub async fn run_chat(
    svc: &mut ChatService,
    user_content: &str,
    event_tx: tokio::sync::mpsc::Sender<AppEvent>,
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

    let (messages, system_tokens) = svc.build_conversation_messages(&active_chat, AgentMode::None).await?;
    svc.last_system_prompt_tokens = system_tokens;

    let model_name = svc.llm.current_model().name().to_string();
    let context_limit = svc.llm.provider().get_context_limit();
    let max_tokens = compute_max_tokens(&messages, context_limit);

    info!(
        "CHAT_STREAM | model={} | msgs={} | max_tok={} | tools=0 | mode=CHAT",
        model_name, messages.len(), max_tokens
    );

    let mut final_content = String::new();
    let mut total_input_tokens: u64 = 0;
    let mut total_output_tokens: u64 = 0;

    // Attempt 1 lets the model think (if its profile allows it). If all the
    // budget went to reasoning and nothing was answered, attempt 2 retries
    // without thinking so the user never gets an empty reply.
    for attempt in 0..2 {
        let request = LlmRequest {
            messages: messages.clone(),
            max_tokens,
            temperature: 0.7,
            tools: None,
            tool_choice: None,
            thinking: attempt == 0,
        };

        let stream = svc.llm.provider()
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut thinking_chars = 0usize;
        let mut finish_reason: Option<String> = None;
        use futures::StreamExt;
        let mut stream = Box::pin(stream);
        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(chunk) => {
                    if !chunk.thinking.is_empty() {
                        thinking_chars += chunk.thinking.len();
                        let _ = event_tx.send(AppEvent::LlmThinkingChunk(chunk.thinking)).await;
                    }
                    if chunk.finish_reason.is_some() {
                        finish_reason = chunk.finish_reason;
                    }
                    if !chunk.content.is_empty() {
                        final_content.push_str(&chunk.content);
                        let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content)).await;
                    }
                    if let Some(inp) = chunk.input_tokens {
                        total_input_tokens += inp;
                    }
                    if let Some(out) = chunk.output_tokens {
                        total_output_tokens += out;
                    }
                }
                Err(e) => {
                    if final_content.is_empty() {
                        return Err(ChatServiceError::ProviderError(e.to_string()));
                    }
                    break;
                }
            }
        }

        if final_content.trim().is_empty() && thinking_chars > 0 && attempt == 0 {
            tracing::warn!(
                "CHAT_STREAM_EMPTY_AFTER_THINKING | thinking_chars={} | finish={:?} | retrying without thinking",
                thinking_chars, finish_reason
            );
            continue;
        }
        break;
    }

    let (cleaned, stripped_chars) = lazyllm_core::text_utils::strip_thinking_blocks(&final_content);
    let final_response = if cleaned.is_empty() && stripped_chars > 0 {
        info!("CHAT_STREAM | EMPTY after stripping — using raw response");
        final_content.clone()
    } else {
        cleaned
    };

    if !final_response.trim().is_empty() {
        active_chat.add_message(MessageRole::Assistant, &final_response)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
    }

    // Record CHAT mode for mode-change detection on subsequent runs.
    active_chat.set_last_mode(AgentMode::None);

    svc.index_message(&active_id, MessageRole::Assistant, &final_response, &active_chat);

    svc.sessions.chats_mut().insert(active_id.clone(), active_chat);

    let _ = event_tx
        .send(AppEvent::LlmResponseEnd {
            input_tokens: total_input_tokens as u32,
            output_tokens: total_output_tokens as u32,
        })
        .await;

    Ok(crate::agent_loop::AgentLoopResult {
        content: final_response,
        messages: vec![],
        input_tokens: total_input_tokens,
        output_tokens: total_output_tokens,
        terminated_reason: None,
    })
}
