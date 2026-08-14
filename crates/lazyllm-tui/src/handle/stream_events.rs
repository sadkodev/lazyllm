use std::io;

use crossterm::event;
use tracing::{debug, info};
use lazyllm_core::model::ModelProvider;
use lazyllm_app::security::system_info::SystemInfo;
use crate::components::chat::ChatMessageType;
use crate::event::AppEvent;
use crate::components::thinking_bar::ModelState;
use crate::components::header::CallStatus;
use crate::icons::{ICON_INFO, ICON_SUCCESS, ICON_WARNING};
use crate::tui::Tui;

pub(crate) fn handle_stop_signal(tui: &mut Tui) -> io::Result<bool> {
    if let Some(token) = tui.active_cancel_token.take() {
        token.cancel();
        tui.header.data.status = CallStatus::Idle;
        tui.thinking_bar.end_request();
        tui.thinking_bar.end_tool();
        tui.chat_area.push_message(
            ChatMessageType::System,
            "Request cancelled by user".to_string(),
        );
    }
    Ok(false)
}

pub(crate) fn handle_llm_chunk(tui: &mut Tui, chunk: String) -> io::Result<bool> {
    if chunk.starts_with("LOADED_MODELS:") {
        let models_str = chunk.replace("LOADED_MODELS:", "");
        let models: Vec<lazyllm_core::events::ModelInfo> =
            models_str.split(',')
                .map(|s| lazyllm_core::events::ModelInfo {
                    name: s.to_string(),
                    context_length: Some(8192),
                })
                .collect();                        
        tui.input_area.available_models = models.iter().map(|m| m.name.clone()).collect();
        tui.model_picker.set_models(ModelProvider::Ollama, models);
        tui.model_picker.set_models(
            ModelProvider::Gemini,
            vec![
                lazyllm_core::events::ModelInfo {
                    name: "gemini-1.5-flash".to_string(),
                    context_length: Some(1048576),
                },
                lazyllm_core::events::ModelInfo {
                    name: "gemini-1.5-pro".to_string(),
                    context_length: Some(1048576),
                },
            ],
        );
        tui.model_picker.set_models(
            ModelProvider::OpenAI,
            vec![
                lazyllm_core::events::ModelInfo {
                    name: "gpt-4o".to_string(),
                    context_length: Some(128000),
                },
                lazyllm_core::events::ModelInfo {
                    name: "gpt-4-turbo".to_string(),
                    context_length: Some(128000),
                },
            ],
        );
    } else if tui.is_waiting_explanation {
        tui.explanation_buffer.push_str(&chunk);
        let cleaned_len: usize = chunk.len();
        tui.thinking_bar.record_chunk(chunk.len(), cleaned_len);
        tui.status_bar.streaming_chars += cleaned_len as u32;
    } else {
        let (chunk_input, chunk_output) = tui.chat_area.append_to_ai_buffer(&chunk);
        // Accumulate streaming chars for live context estimation
        let cleaned_len: usize = chunk.len();
        tui.thinking_bar.record_chunk(chunk.len(), cleaned_len);
        // Accumulate partial metrics from streaming chunks
        if chunk_input > 0 || chunk_output > 0 {
            tui.status_bar.input_tokens += chunk_input as u32;
            tui.status_bar.output_tokens += chunk_output as u32;
            debug!("LINEAR_DEBUG_CHUNK_METRICS | input+={} output+={} | total_in={} total_out={}", chunk_input, chunk_output, tui.status_bar.input_tokens, tui.status_bar.output_tokens);
        }
        tui.status_bar.streaming_chars += cleaned_len as u32;
        debug!("LINEAR_DEBUG_CHUNK | chunk_chars={} stream_chars={} context={}", cleaned_len, tui.status_bar.streaming_chars, tui.status_bar.context_tokens);
    }
    Ok(false)
}

pub(crate) async fn handle_llm_end(tui: &mut Tui, input_tokens: u32, output_tokens: u32) -> io::Result<bool> {
    // For explanation requests, skip session persistence — only update buffer
    if tui.is_waiting_explanation {
        tui.is_waiting_explanation = false;
        tui.thinking_bar.end_request();
        tui.status_bar.is_streaming = false;
        tui.status_bar.streaming_chars = 0;
        tui.header.data.status = CallStatus::Idle;
        tui.active_cancel_token = None;
        return Ok(false);
    }

    // Stop the thinking bar IMMEDIATELY — before any async session persistence
    tui.thinking_bar.end_request();
    tui.status_bar.is_streaming = false;
    tui.status_bar.streaming_chars = 0;
    let ai_content = tui.chat_area.ai_buffer_content();

    let before_len = ai_content.len();
    let clean_content = lazyllm_core::text_utils::preprocess_llm_output(&ai_content);
    let after_len = clean_content.len();
    debug!(
        "THINK_STRIP | before={}chars | after={}chars",
        before_len, after_len
    );

    info!(
        "EVENT ResponseEnd | clean_chars={}",
        after_len
    );

    // Add AI message to session manager for persistence
    {
        let (tokens, max) = tui.session_ctrl.add_message(
            lazyllm_core::message::MessageRole::Assistant,
            clean_content.clone()
        ).await.unwrap_or((0, 0));
        tui.status_bar.context_tokens = tokens;
        tui.status_bar.max_context_tokens = max;
        tui.session_ctrl.flush().await.ok();
        tui.session_ctrl.maybe_checkpoint().await;
        tracing::debug!("CHECKPOINT | assistant response persisted | chars={}", clean_content.len());
    }

    let display_content = clean_content.clone();

    tui.chat_area
        .push_message(ChatMessageType::AI, if display_content.is_empty() {
            "".to_string()
        } else {
            display_content
        });
    if clean_content.is_empty() {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("{} The model returned an empty response (all tokens consumed by thinking). Try a more specific question.", ICON_INFO)
        );
    }
    tui.chat_area.clear_ai_buffer();
    // Use Ollama metrics if available, fall back to event-provided counts
    let (chat_input, chat_output) = tui.chat_area.last_token_counts();
    let effective_input = if chat_input > 0 { chat_input as u32 } else { input_tokens };
    let effective_output = if chat_output > 0 { chat_output as u32 } else { output_tokens };
    tui.status_bar.input_tokens += effective_input;
    tui.status_bar.output_tokens += effective_output;
    debug!("LINEAR_DEBUG_END_FINAL | effective_in={} effective_out={} total_in={} total_out={} context={} max={}", effective_input, effective_output, tui.status_bar.input_tokens, tui.status_bar.output_tokens, tui.status_bar.context_tokens, tui.status_bar.max_context_tokens);

    // Update cumulative context tokens
    {
        let (tokens, max) = tui.session_ctrl.get_context_state().await;
        tui.status_bar.context_tokens = tokens;
        tui.status_bar.max_context_tokens = max;
    }

    // Check if context is near exhaustion
    if tui.status_bar.context_tokens > 0 && tui.status_bar.max_context_tokens > 0 {
        let used = tui.status_bar.context_tokens;
        let max = tui.status_bar.max_context_tokens;
        if used >= max.saturating_sub(500) {
            tui.thinking_bar.model_state = ModelState::TokenLimit { used: used as u64, max: max as u64 };
            tui.chat_area.push_message(
                ChatMessageType::System,
                format!("{} Context limit reached ({}/{})", ICON_WARNING, used, max),
            );
        }
    }

    tui.header.data.status = CallStatus::Idle;
    tui.active_cancel_token = None;

    // Drain pending messages queued while agent loop was running
    if !tui.pending_messages.is_empty() {
        if let Some(msg) = tui.pending_messages.pop_front() {
            let _ = tui.event_sender.send(AppEvent::SendMessage(msg)).await;
        }
    }

    // Tool calls are now handled by AgentLoop - no TUI-level execution
    Ok(false)
}

pub(crate) fn handle_tick(tui: &mut Tui) -> io::Result<bool> {
    let tool_timed_out = tui.thinking_bar.tick();
    if tool_timed_out {
        // Tool timeout: cancel the active LLM request
        if let Some(token) = tui.active_cancel_token.take() {
            token.cancel();
            tui.header.data.status = CallStatus::Idle;
            tui.chat_area.push_message(
                ChatMessageType::System,
                "Tool execution timed out (120s) — request cancelled".to_string(),
            );
        }
    }
    tui.status_bar.pwd = SystemInfo::get_pwd();
    tui.status_bar.git_branch = SystemInfo::get_git_branch().unwrap_or_default();
    if let Some(ref mcp_names) = tui.mcp_names {
        if let Ok(names) = mcp_names.try_read() {
            tui.header.data.mcp_count = names.len();
        }
    }
    if let Some(ref agent_handle) = tui.agent_handle {
        if let Ok(count) = agent_handle.try_read() {
            tui.header.data.agents_count = *count;
        }
    }
    if let Some(ref skill_handle) = tui.skill_handle {
        if let Ok(count) = skill_handle.try_read() {
            tui.header.data.skills_count = *count;
        }
    }
    if tui.header.data.status == CallStatus::Active {
        tui.header.data.spinner_frame = (tui.header.data.spinner_frame + 1) % 10;
        tui.chat_area
            .set_spinner_frame(tui.header.data.spinner_frame);
    }
    Ok(false)
}

pub(crate) fn handle_error(tui: &mut Tui, e: String) -> io::Result<bool> {
    tui.status_bar.hint = format!("Error: {}", e);
    tui.header.data.status = CallStatus::Error(e.clone());
    // Set error state and stop animation — do NOT call end_request()
    // (end_request would overwrite the error state back to Idle)
    let elapsed = tui.thinking_bar.request_start.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0);
    tui.thinking_bar.is_active = false;
    tui.thinking_bar.model_state = ModelState::StreamError { message: e, elapsed };
    tui.thinking_bar.end_tool();
    tui.active_cancel_token = None;
    Ok(false)
}

pub(crate) fn handle_mouse(tui: &mut Tui, mouse: event::MouseEvent) -> io::Result<bool> {
    match mouse.kind {
    event::MouseEventKind::ScrollUp => tui.chat_area.scroll_up_lines(3),
    event::MouseEventKind::ScrollDown => tui.chat_area.scroll_down_lines(3),
    _ => {}
}
    Ok(false)
}
