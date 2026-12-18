use std::io;

use tracing::{debug, info};
use lazyllm_core::model::ModelProvider;
use crate::components::chat::ChatMessageType;
use crate::components::thinking_bar::ModelState;
use crate::components::header::CallStatus;
use crate::icons::{ICON_INFO, ICON_WARNING};
use crate::tui::Tui;
use crate::event::AppEvent;

pub(crate) fn handle_llm_chunk(tui: &mut Tui, chunk: String) -> io::Result<bool> {
    if chunk.starts_with("LOADED_MODELS:") {
        handle_models_loaded(tui, &chunk);
    } else if tui.discard_stream {
        // Tail of a cancelled request: not shown, not persisted.
    } else if tui.is_waiting_explanation {
        tui.explanation_buffer.push_str(&chunk);
        let cleaned_len: usize = chunk.len();
        tui.thinking_bar.record_chunk(chunk.len(), cleaned_len);
        tui.status_bar.streaming_chars += cleaned_len as u32;
    } else {
        tui.activity.on_answer(&chunk);
        if std::mem::take(&mut tui.answer_break_pending) {
            tui.chat_area.ai_paragraph_break();
        }
        let (chunk_input, chunk_output) = tui.chat_area.append_to_ai_buffer(&chunk);
        let cleaned_len: usize = chunk.len();
        tui.thinking_bar.record_chunk(chunk.len(), cleaned_len);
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

fn handle_models_loaded(tui: &mut Tui, chunk: &str) {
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
}

pub(crate) async fn handle_llm_end(tui: &mut Tui, input_tokens: u32, output_tokens: u32) -> io::Result<bool> {
    if std::mem::take(&mut tui.discard_stream) {
        // End of a request the user already cancelled.
        tui.chat_area.clear_ai_buffer();
        return Ok(false);
    }
    tui.activity.on_end(input_tokens, output_tokens);
    if tui.is_waiting_explanation {
        tui.is_waiting_explanation = false;
        tui.thinking_bar.end_request();
        tui.status_bar.is_streaming = false;
        tui.status_bar.streaming_chars = 0;
        tui.header.data.status = CallStatus::Idle;
        tui.active_cancel_token = None;
        return Ok(false);
    }

    tui.thinking_bar.end_request();
    tui.status_bar.is_streaming = false;
    tui.status_bar.streaming_chars = 0;
    let ai_content = tui.chat_area.ai_buffer_content();

    let before_len = ai_content.len();
    let clean_content = lazyllm_core::text_utils::preprocess_llm_output(&ai_content);
    let after_len = clean_content.len();
    debug!("THINK_STRIP | before={}chars | after={}chars", before_len, after_len);
    info!("EVENT ResponseEnd | clean_chars={}", after_len);

    persist_assistant_message(tui, &clean_content).await;
    display_assistant_message(tui, &clean_content);
    finalize_token_counts(tui, input_tokens, output_tokens);
    check_context_limit(tui).await;
    drain_pending_messages(tui).await;

    tui.header.data.status = CallStatus::Idle;
    tui.active_cancel_token = None;
    Ok(false)
}

async fn persist_assistant_message(tui: &mut Tui, clean_content: &str) {
    let (tokens, max) = tui.session_ctrl.add_message(
        lazyllm_core::message::MessageRole::Assistant,
        clean_content.to_string()
    ).await.unwrap_or((0, 0));
    tui.status_bar.context_tokens = tokens;
    tui.status_bar.max_context_tokens = max;
    tui.session_ctrl.flush().await.ok();
    tui.session_ctrl.maybe_checkpoint().await;
    tracing::debug!("CHECKPOINT | assistant response persisted | chars={}", clean_content.len());
}

fn display_assistant_message(tui: &mut Tui, clean_content: &str) {
    let display_content = clean_content.to_string();
    tui.chat_area
        .push_message(ChatMessageType::AI, if display_content.is_empty() {
            "".to_string()
        } else {
            display_content
        });
    if clean_content.is_empty() {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("{} The model returned an empty response. Try rephrasing, or switch to a larger model.", ICON_INFO)
        );
    }
    tui.chat_area.clear_ai_buffer();
}

fn finalize_token_counts(tui: &mut Tui, input_tokens: u32, output_tokens: u32) {
    let (chat_input, chat_output) = tui.chat_area.last_token_counts();
    let effective_input = if chat_input > 0 { chat_input as u32 } else { input_tokens };
    let effective_output = if chat_output > 0 { chat_output as u32 } else { output_tokens };
    tui.status_bar.input_tokens += effective_input;
    tui.status_bar.output_tokens += effective_output;
    debug!("LINEAR_DEBUG_END_FINAL | effective_in={} effective_out={} total_in={} total_out={} context={} max={}", effective_input, effective_output, tui.status_bar.input_tokens, tui.status_bar.output_tokens, tui.status_bar.context_tokens, tui.status_bar.max_context_tokens);
}

async fn check_context_limit(tui: &mut Tui) {
    let (tokens, max) = tui.session_ctrl.get_context_state().await;
    tui.status_bar.context_tokens = tokens;
    tui.status_bar.max_context_tokens = max;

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
}

async fn drain_pending_messages(tui: &mut Tui) {
    if !tui.pending_messages.is_empty() {
        if let Some(msg) = tui.pending_messages.pop_front() {
            let _ = tui.event_sender.send(AppEvent::SendMessage(msg)).await;
        }
    }
}
