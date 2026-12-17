use std::io;
use std::sync::Arc;

use tracing::{debug, info};
use lazyllm_core::model::ModelProvider;
use tokio_util::sync::CancellationToken;
use crate::event::AppEvent;
use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::components::header::CallStatus;
use crate::components::{TuiMode, View};
use crate::controllers::MessageProcessor;
use crate::components::file_injection;
use crate::tui::Tui;
use crate::icons::{ICON_SUCCESS, ICON_WARNING, TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES, TOOL_PREVIEW_BOTTOM_LINES};
use lazyllm_core::message::PrefixedMessage;
use crate::handle;

pub(crate) async fn handle_send_message(tui: &mut Tui, text: String) -> io::Result<bool> {
    tui.thinking_bar.end_tool();

    let result = tui.commands_ctrl.handle_slash_command(
        &text,
        tui.event_sender.clone(),
        &mut Vec::new(),
    ).await;
    match result {
        Some(AppEvent::ClearChat) => {
            tui.chat_area.clear();
            tui.clear_active_session().await;
            return Ok(false);
        }
        Some(AppEvent::SendMessage(_t)) => {}
        None => return Ok(false),
        _ => {}
    }

    if let Some(model_name) = text.strip_prefix("/model ") {
        let provider = tui.global_config.default_provider.parse::<ModelProvider>().unwrap_or(ModelProvider::Ollama);
        tui.apply_model_change(provider, model_name.trim().to_string()).await;
        return Ok(false);
    }

    let parsed = MessageProcessor::parse(&text);
    tui.last_tool_output = parsed.clean_text.clone();

    let repetition_msg = PrefixedMessage::parse(&text);
    if let PrefixedMessage::ToolOutput(stripped) = &repetition_msg {
        if *stripped == tui.last_tool_call_hash {
            tui.repetition_count += 1;
        } else {
            tui.last_tool_call_hash = stripped.clone();
            tui.repetition_count = 0;
        }
    }
    if matches!(&repetition_msg, PrefixedMessage::Normal(_)) {
        tui.repetition_count = 0;
    }

    let (role, display_type, clean_text, should_trigger_llm, visual_indicator) =
        (parsed.role, parsed.display_type, parsed.clean_text, parsed.should_trigger_llm, parsed.visual_indicator);

    let role_label = match role {
        lazyllm_core::message::MessageRole::User => "User",
        lazyllm_core::message::MessageRole::System => "System",
        lazyllm_core::message::MessageRole::Tool => "Tool",
        lazyllm_core::message::MessageRole::Assistant => "Assistant",
    };
    info!(
        "EVENT SendMessage | role={} | trigger_llm={} | preview={}",
        role_label, should_trigger_llm,
        text.lines().next().unwrap_or("").chars().take(80).collect::<String>()
    );

    if !should_trigger_llm {
        handle_non_llm_message(tui, &role, display_type, clean_text, visual_indicator).await;
        return Ok(false);
    }

    handle_llm_message(tui, &role, display_type, clean_text, visual_indicator, role_label).await
}

async fn handle_non_llm_message(
    tui: &mut Tui,
    role: &lazyllm_core::message::MessageRole,
    display_type: ChatMessageType,
    clean_text: String,
    visual_indicator: Option<String>,
) -> io::Result<bool> {
    if let Some(ref port) = tui.session_port {
        let _ = port.add_message(role.clone(), clean_text.clone()).await;
        tui.status_bar.context_tokens = port.active_token_count().await as u32;
        tui.status_bar.max_context_tokens = port.max_context_tokens().await as u32;
        let _ = port.flush().await;
        tracing::debug!("CHECKPOINT | tool result persisted");
    }
    if let Some(indicator) = visual_indicator {
        tui.chat_area.push_message(display_type, indicator);
    }
    tui.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
    tui.header.data.status = CallStatus::Idle;
    tui.thinking_bar.end_request();
    tui.thinking_bar.end_tool();
    Ok(false)
}

async fn handle_llm_message(
    tui: &mut Tui,
    role: &lazyllm_core::message::MessageRole,
    display_type: ChatMessageType,
    clean_text: String,
    visual_indicator: Option<String>,
    role_label: &str,
) -> io::Result<bool> {
    if tui.session_ctrl.has_port().await {
        persist_and_compact(tui, &role, &clean_text).await;
    }

    display_message_with_preview(tui, display_type, &clean_text, visual_indicator, &role);

    tui.chat_area.clear_ai_buffer();
    tui.chat_area.enable_auto_scroll();
    tui.header.data.status = CallStatus::Active;
    tui.input_area.set_input_mode(TuiMode::Normal);
    tui.thinking_bar.start_request();
    tui.discard_stream = false;
    let model = tui.header.data.model.clone();
    let url = tui.ollama_url();
    tui.activity.begin(&model, url.as_deref());

    spawn_llm_request(tui, clean_text, role_label).await
}

async fn persist_and_compact(tui: &mut Tui, role: &lazyllm_core::message::MessageRole, clean_text: &str) {
    let raw_content = if let Some(stripped) = clean_text.strip_prefix("Tool Result") {
        stripped.splitn(2, ':').nth(1).unwrap_or(stripped).trim().to_string()
    } else {
        clean_text.to_string()
    };
    let (tokens, max) = tui.session_ctrl.add_message(role.clone(), raw_content.clone()).await.unwrap_or((0, 0));
    tui.status_bar.context_tokens = tokens;
    tui.status_bar.max_context_tokens = max;
    debug!("LINEAR_DEBUG_SEND | add_message | ctx={} max={}", tokens, max);
    tracing::debug!("CHECKPOINT | user message persisted | chars={}", raw_content.len());

    if tui.session_ctrl.needs_compaction().await {
        match tui.session_ctrl.compact().await {
            Ok(result) => {
                tracing::info!("AUTO_COMPACT | strategy={} | before={} | after={}", result.strategy_name, result.original_tokens, result.compacted_tokens);
                tui.status_bar.context_tokens = tui.session_ctrl.get_context_state().await.0;
                if let Some(ctx) = tui.session_ctrl.get_active_context().await {
                    let msgs: Vec<(lazyllm_core::message::MessageRole, String)> = ctx.messages.iter()
                        .map(|m| (m.role().clone(), m.content().to_string()))
                        .collect();
                    let _ = tui.chat_port.sync_session_context(msgs, String::new()).await;
                }
                tui.chat_area.push_message(
                    ChatMessageType::System,
                    format!("{} Context compacted ({}→{} tokens, {} messages trimmed)",
                        ICON_SUCCESS, result.original_tokens,
                        result.compacted_tokens, result.messages_removed),
                );
            }
            Err(e) => { tracing::warn!("AUTO_COMPACT_FAILED | error={}", e); }
        }
    }
}

fn display_message_with_preview(
    tui: &mut Tui,
    display_type: ChatMessageType,
    clean_text: &str,
    visual_indicator: Option<String>,
    role: &lazyllm_core::message::MessageRole,
) {
    let is_pure_json = clean_text.trim().starts_with("{") || 
                     (clean_text.contains("\"name\":") && clean_text.contains("\"input\":"));

    if is_pure_json && *role == lazyllm_core::message::MessageRole::Assistant {
    } else if let Some(indicator) = visual_indicator {
        let line_count = clean_text.lines().count();
        if line_count > TOOL_PREVIEW_MAX_LINES {
            let top: Vec<&str> = clean_text.lines().take(TOOL_PREVIEW_TOP_LINES).collect();
            let bottom: Vec<&str> = clean_text.lines().rev().take(TOOL_PREVIEW_BOTTOM_LINES).collect::<Vec<_>>().into_iter().rev().collect();
            let hidden = line_count.saturating_sub(TOOL_PREVIEW_MAX_LINES);
            tui.chat_area.push_message(display_type, format!("{}", indicator));
            tui.chat_area.push_formatted(display_type, format!("{}\n... [{} lines hidden] ...\n{}", top.join("\n"), hidden, bottom.join("\n")), ContentFormat::Terminal);
        } else {
            tui.chat_area.push_message(display_type, format!("{}", indicator));
            tui.chat_area.push_formatted(display_type, clean_text.to_string(), ContentFormat::Terminal);
        }
    } else if *role == lazyllm_core::message::MessageRole::System {
        tui.chat_area.push_formatted(display_type, clean_text.to_string(), ContentFormat::Terminal);
    } else {
        tui.chat_area.push_message(display_type, clean_text.to_string());
    }
}

async fn spawn_llm_request(tui: &mut Tui, clean_text: String, role_label: &str) -> io::Result<bool> {
    let chat_port_clone = Arc::clone(&tui.chat_port);
    let event_sender_clone = tui.event_sender.clone();
    let cancel_token = CancellationToken::new();
    let task_token = cancel_token.clone();
    let agent_mode = tui.input_area.agent_mode();
    tui.active_cancel_token = Some(cancel_token);
    tui.status_bar.is_streaming = true;
    debug!("LINEAR_DEBUG_START | is_streaming=true | context_t={}", tui.status_bar.context_tokens);

    let prompt_to_send = {
        let mut text = clean_text;
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let (within, _oversized) = file_injection::parse_at_refs(&text, &cwd, 1024);
        if !within.is_empty() {
            let blocks = file_injection::build_file_blocks(&within);
            text.push_str("\n\n");
            text.push_str(&blocks);
        }
        text
    };

    info!("STREAM_SPAWN | prompt_chars={} | role={}", prompt_to_send.len(), role_label);

    tokio::spawn(async move {
        tokio::select! {
            _ = task_token.cancelled() => {}
            _ = async {
                let result = if agent_mode.is_chat() {
                    chat_port_clone.run_chat_request(&prompt_to_send, event_sender_clone.clone()).await
                } else {
                    chat_port_clone.run_agent_request(&prompt_to_send, event_sender_clone.clone(), agent_mode, Some(task_token.clone())).await
                };
                match result {
                    Ok(_result) => {}
                    Err(e) => {
                        debug!("AGENT_LOOP_ERR | error={}", e);
                        let _ = event_sender_clone.send(AppEvent::Error(format!("LLM Service Error: {}", e))).await;
                    }
                }
            } => {}
        }
    });
    Ok(false)
}
