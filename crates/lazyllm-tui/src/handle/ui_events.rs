use std::io;
use std::sync::Arc;

use crossterm::event;
use tracing::{debug, info};
use lazyllm_core::config::ShortcutMode;
use lazyllm_core::model::ModelProvider;
use lazyllm_app::security::system_info::SystemInfo;
use lazyllm_core::ports::ChatPort;
use tokio_util::sync::CancellationToken;
use crate::event::AppEvent;
use crate::clipboard::clipboard_copy;
use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::components::thinking_bar::ModelState;
use crate::components::header::CallStatus;
use crate::components::{PermissionBar, TuiMode, AgentMode, View};
use crate::controllers::MessageProcessor;
use crate::components::file_injection;
use crate::tui::Tui;
use crate::icons::{ICON_SUCCESS, ICON_WARNING, ICON_INFO, TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES, TOOL_PREVIEW_BOTTOM_LINES};
use lazyllm_core::message::PrefixedMessage;

pub(crate) async fn handle_ui_event(tui: &mut Tui, event: AppEvent) -> io::Result<bool> {
    match event {
AppEvent::ParallelActionUpdate(chunk) => {
    tui.explanation_buffer.push_str(&chunk);
    return Ok(false);
}
AppEvent::ParallelActionEnd => {
    tui.is_waiting_explanation = false;
    return Ok(false);
}
        AppEvent::ParallelActionRequest { command, context } => {
            return handle_parallel_action_request(tui, command, context).await;
        }
AppEvent::Paste(text) => {
    tui.input_area.handle_paste(text);
    return Ok(false);
}
AppEvent::OpenMcpList(items) => {
    let servers = if items.is_empty() {
        // Fetch real data from chat_port (e.g. from /mcp in input handler)
        let port = Arc::clone(&tui.chat_port);
        let svc = port.mcp_servers_info().await;
        svc
    } else {
        items
    };
    tui.mcp_picker.set_servers(servers);
    tui.current_view = View::WithPopup("mcp_list".to_string());
    return Ok(false);
}
AppEvent::OpenModelPicker => {
    let sender = tui.event_sender.clone();
    tokio::spawn(async move {
        // Models will be loaded via fetch_models called at init
    });
    let _ = sender;

    tui.current_view = View::WithPopup("model_picker".to_string());
    return Ok(false);
}
AppEvent::OpenSessions => {
    tui.open_sessions_popup().await;
    return Ok(false);
}
AppEvent::NewSession => {
    tui.create_new_session().await;
    return Ok(false);
}
AppEvent::DeleteSession => {
                tui.delete_selected_session().await;
    return Ok(false);
}
AppEvent::Quit => {
    tui.current_view = View::QuitConfirm;
    return Ok(false);
}
AppEvent::ShowHelp => {
    tui.current_view = View::Help;
    return Ok(false);
}
AppEvent::ClearChat => {
    tui.chat_area.clear();
    tui.clear_active_session().await;
    return Ok(false);
}
AppEvent::LspContext { command: _, args } => {
    let arg_str = args.clone();
    if !arg_str.is_empty() {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("[LSP Context {}]: {}", arg_str, "Feature in development - LSP integration coming soon"),
        );
    } else {
        tui.chat_area.push_message(
            ChatMessageType::System,
            "[LSP Context] Feature in development - will show diagnostics, references, and completions from your LSP server".to_string(),
        );
    }
    return Ok(false);
}
AppEvent::GitContext { command: _, args: _ } => {
    let git_branch = SystemInfo::get_git_branch().unwrap_or_else(|| "no-repo".to_string());
    let git_status = SystemInfo::get_git_status().unwrap_or_else(|_| "unknown".to_string());
    tui.chat_area.push_message(
        ChatMessageType::System,
        format!("[Git Context]
Branch: {}
Status: {}", git_branch, git_status),
    );
    return Ok(false);
}
AppEvent::DebugContext { command: _, args } => {
    let arg_str = args;
    if let Some(ref tool_output) = tui.pending_tool_input {
        tui.current_view = View::Secondary(
            "Debugging Context".to_string(),
            format!("Last Tool Output: {}

Debug Args: {}", tool_output, arg_str),
        );
    } else {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("[Debug Context]: {} - No recent tool output to inspect", arg_str),
        );
    }
    return Ok(false);
}
AppEvent::OpenSearch => {
    tui.chat_area.search_query = None;
    tui.input_area.search_buffer = Some(String::new());
    tui.current_view = View::WithPopup("search".to_string());
    return Ok(false);
}
AppEvent::OpenActionMenu => {
    if tui.chat_area.cursor_y.is_some() {
        tui.current_view = View::WithPopup("action_menu".to_string());
    }
    return Ok(false);
}
AppEvent::OpenShortcutEditor => {
    tui.shortcut_picker.switch_mode(ShortcutMode::Normal);
    tui.current_view = View::ShortcutEditor;
    return Ok(false);
}
AppEvent::ShortcutRebound { mode, action, binding } => {
    if let Err(e) = tui.input_area.shortcut_engine.rebind(mode, action, binding.clone()) {
        tui.shortcut_picker.error_message = Some(e.to_string());
    } else {
        tui.global_config.shortcuts = tui.input_area.shortcut_engine.config().clone();
        let _ = tui.config_repo.save(&tui.global_config);
        tui.shortcut_picker.error_message = None;
    }
    return Ok(false);
}
AppEvent::EditorEvent(ref event) => {
    // Auto-enter Watch mode on successful handshake
    if matches!(event, lazyllm_core::editor::EditorEvent::Handshake { .. }) {
        if tui.current_view != View::Watch {
            tracing::info!("Auto-entering Watch mode from handshake");
            tui.input_area.set_input_mode(TuiMode::Watch);
            tui.current_view = View::Watch;
            tui.header.data.nvim_connected = true;
            return Ok(false);
        }
    }
    tui.header.data.nvim_connected = true;
    return Ok(false);
}
AppEvent::StartWatchMode => {
    tracing::info!("Entering Watch mode");
    tui.input_area.set_input_mode(TuiMode::Watch);
    tui.current_view = View::Watch;
    return Ok(false);
}
AppEvent::StopWatchMode => {
    tui.header.data.nvim_connected = false;
    tui.input_area.set_input_mode(TuiMode::Normal);
    tui.current_view = View::Normal;
    return Ok(false);
}
        AppEvent::SendMessage(text) => {
            return handle_send_message(tui, text).await;
        }
AppEvent::OpenShellPopup(content) => {
    let final_content = content.unwrap_or_else(|| tui.last_tool_output.clone());
    tui.current_view = View::Shell(final_content);
    return Ok(false);
}
AppEvent::ModelsLoaded(models) => {
    // 1. Update the picker with real info
    let provider = match tui.model_picker.provider_order[tui.model_picker.selected_provider_idx] {
        lazyllm_core::model::ModelProvider::Ollama => lazyllm_core::model::ModelProvider::Ollama,
        lazyllm_core::model::ModelProvider::Gemini => lazyllm_core::model::ModelProvider::Gemini,
        lazyllm_core::model::ModelProvider::OpenAI => lazyllm_core::model::ModelProvider::OpenAI,
    };
    tui.model_picker.set_models(provider, models.clone());

    // 2. CRITICAL: Sync current model's REAL context limit to UI and Session Manager
    // SINGLE SOURCE OF TRUTH: use min(provider_claim, user_config) so we never
    // exceed what the user configured nor blindly trust provider heuristics.
    let current_model_name = tui.header.data.model.clone();
    let current_base_name = current_model_name.split(':').next().unwrap_or(&current_model_name);
    let user_limit = &tui.global_config.session.max_context_tokens;

    let found = models.iter().find(|m| {
        let m_base = m.name.split(':').next().unwrap_or(&m.name);
        m.name == current_model_name || m_base == current_base_name
    });

    match found {
        Some(info) if info.context_length.is_some() => {
            let provider_claim = info.context_length.unwrap();
            let effective_limit = user_limit.resolve(provider_claim);
            tracing::info!(
                "CONTEXT_SYNC | model={} | provider_claim={} | user_limit={:?} | effective={}",
                current_model_name, provider_claim, user_limit, effective_limit
            );
            tui.status_bar.max_context_tokens = effective_limit as u32;
            if let Some(ref port) = tui.session_port {
                // Context limit synced via update_model
            }
        }
        _ => {
            // Model not in provider list — use config default (or heuristic)
            let fallback_claim = 32768usize; // safe default
            let effective = user_limit.resolve(fallback_claim);
            tracing::info!(
                "CONTEXT_SYNC_FALLBACK | model={} | user_limit={:?} | fallback_claim={} | effective={}",
                current_model_name, user_limit, fallback_claim, effective
            );
            tui.status_bar.max_context_tokens = effective as u32;
            if let Some(ref port) = tui.session_port {
                // Context limit synced via update_model
            }
        }
    }
    return Ok(false);
}
AppEvent::ConfirmToolAction { tool_name, input } => {
    tui.pending_tool_input = Some(input);
    tui.current_view = View::ConfirmAction(tool_name);
    return Ok(false);
}
AppEvent::ToolActionConfirmed => {
    if let Some(tool_input) = tui.pending_tool_input.take() {
        let event_sender_clone = tui.event_sender.clone();
        let tool_name = tool_input.split(':').next().unwrap_or("shell_command").to_string();

        tokio::spawn(async move {
            let message = format!("[TOOL_OUTPUT] {} execution requested", tool_name);
            let _ = event_sender_clone.send(AppEvent::SendMessage(message)).await;
        });
    }
    tui.current_view = View::Normal;
    return Ok(false);
}
AppEvent::RequestToolPermission { tool_name, args_preview, risk_level, response_tx } => {
    tui.permission_bar = Some(PermissionBar::new(tool_name.clone(), args_preview.clone(), risk_level));
    tui.pending_permission_tx = Some(response_tx);
    tui.current_view = View::PermissionPrompt;
    return Ok(false);
}
AppEvent::AgentChanged(agent_name) => {
    tui.header.data.active_agent = agent_name;
    return Ok(false);
}
AppEvent::AgentModeChanged(agent_mode) => {
    let prev_mode = tui.input_area.agent_mode();
    let prev_type = prev_mode.session_type();
    let new_type = agent_mode.session_type();
    tui.input_area.set_agent_mode(agent_mode);
    tui.header.data.agent_mode = agent_mode;
    tui.agent_status.agent_mode = agent_mode;

    // Switch sessions when crossing chat/coding boundary
    if prev_type != new_type {
        tui.switch_session_for_mode(agent_mode).await;
    }
    return Ok(false);
}
AppEvent::AgentPipelineStarted { name, steps } => {
    tui.agent_status.set_pipeline(&name, steps.len());
    tui.chat_area.push_message(
        ChatMessageType::System,
        format!("[PIPELINE] Started: {} ({} steps)", name, steps.len()),
    );
    return Ok(false);
}
AppEvent::AgentPipelineStep { step, total, name } => {
    tui.agent_status.update_step(step, &name);
    return Ok(false);
}
AppEvent::AgentPipelineEnded => {
    tui.agent_status.clear();
    tui.chat_area.push_message(
        ChatMessageType::System,
        format!("{} Pipeline completed", ICON_SUCCESS),
    );
    return Ok(false);
}
AppEvent::SetToolActive(active) => {
    if active {
        tui.thinking_bar.start_tool("tool");
    } else {
        tui.thinking_bar.end_tool();
    }
    return Ok(false);
}
AppEvent::ToolError { tool_name, message, elapsed } => {
    tui.chat_area.push_formatted(
        ChatMessageType::System,
        format!("{} {} [{}s] {}", ICON_WARNING, tool_name, elapsed, message),
        ContentFormat::ToolCall,
    );
    return Ok(false);
}
AppEvent::AgentLoopToolResult { tool_name, output, is_error, duration_ms, diff } => {
    let icon = if is_error { ICON_WARNING } else { ICON_SUCCESS };
    let dur = if duration_ms > 0 { format!("{}ms", duration_ms) } else { String::new() };
    let header = format!("{} {} {}", icon, tool_name, dur);
    
    let mut entry = format!("\n---  {}  ({}) ---\n{}\n", header, dur, output);
    
    if let Some(ref d) = diff {
        if !d.trim().is_empty() {
            entry.push_str("\n--- diff ---\n");
            entry.push_str(&d.lines().take(30).collect::<Vec<_>>().join("\n"));
            if d.lines().count() > 30 {
                entry.push_str("\n ... [more diff lines] ...");
            }
            entry.push_str("\n");
        }
    }
    
    // Accumulate in buffer — user opens popup manually with 'a'
    // Cap buffer at 50K chars to prevent OOM on long agent loops
    const MAX_BUFFER: usize = 50_000;
    if tui.agent_action_buffer.len() > MAX_BUFFER {
        let keep = tui.agent_action_buffer.len() - MAX_BUFFER / 2;
        tui.agent_action_buffer = tui.agent_action_buffer[keep..].to_string();
    }
    let is_first = tui.agent_action_buffer.is_empty();
    tui.agent_action_buffer.push_str(&entry);
    if is_first {
        tui.chat_area.push_message(
            ChatMessageType::System,
            "\u{1f527} Agent is working — press 'a' to view actions".to_string(),
        );
    }
    return Ok(false);
}
        _ => Ok(false),
    }
}

pub(crate) async fn handle_parallel_action_request(tui: &mut Tui, command: String, context: String) -> io::Result<bool> {
    if command == "/explain" || command == "/review" {
        tui.explanation_buffer.clear();
        tui.current_view = View::WithPopup("explanation".to_string());
        tui.is_waiting_explanation = true;

        let port = Arc::clone(&tui.chat_port);
        let event_sender_clone = tui.event_sender.clone();
        // Resolve @file references in the context
        let resolved_context = {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
            let (within, _oversized) = file_injection::parse_at_refs(&context, &cwd, 1024);
            if within.is_empty() {
                context.clone()
            } else {
                let blocks = file_injection::build_file_blocks(&within);
                format!("{}\n\n{}", context, blocks)
            }
        };
        let prompt = if command == "/explain" {
            format!(
                "Explain the following code or text concisely:\n\n```\n{}\n```",
                resolved_context
            )
        } else {
            format!(
                "Review this code for bugs, performance issues or improvements:\n\n```\n{}\n```",
                resolved_context
            )
        };

        tokio::spawn(async move {
            let _ = port.run_chat_request(&prompt, event_sender_clone.clone()).await;
        });
    }
    Ok(false)
}

pub(crate) async fn handle_send_message(tui: &mut Tui, text: String) -> io::Result<bool> {
    tui.thinking_bar.end_tool();

    // Delegate slash commands to CommandsController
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

    // /model command — handled directly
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
        if let Some(ref port) = tui.session_port {
            let _ = port.add_message(role, clean_text.clone()).await;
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
        return Ok(false);
    }

    if tui.session_ctrl.has_port().await {
        let raw_content = if let Some(stripped) = clean_text.strip_prefix("Tool Result") {
            stripped.splitn(2, ':').nth(1).unwrap_or(stripped).trim().to_string()
        } else {
            clean_text.clone()
        };
        let (tokens, max) = tui.session_ctrl.add_message(role.clone(), raw_content.clone()).await.unwrap_or((0, 0));
        tui.status_bar.context_tokens = tokens;
        tui.status_bar.max_context_tokens = max;
        debug!("LINEAR_DEBUG_SEND | add_message | ctx={} max={}", tokens, max);
        tracing::debug!("CHECKPOINT | user message persisted | chars={}", raw_content.len());

        // Auto-compact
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

    // For visual display: Filter out pure tool calls/JSON
    let is_pure_json = clean_text.trim().starts_with("{") || 
                     (clean_text.contains("\"name\":") && clean_text.contains("\"input\":"));

    if is_pure_json && role == lazyllm_core::message::MessageRole::Assistant {
         // Hide redundant JSON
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
            tui.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
        }
    } else if role == lazyllm_core::message::MessageRole::System {
        tui.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
    } else {
        tui.chat_area.push_message(display_type, clean_text.clone());
    }
    tui.chat_area.clear_ai_buffer();
    tui.chat_area.enable_auto_scroll();
    tui.header.data.status = CallStatus::Active;
    tui.input_area.set_input_mode(TuiMode::Normal);
    tui.thinking_bar.start_request();


    let chat_port_clone = Arc::clone(&tui.chat_port);
    let event_sender_clone = tui.event_sender.clone();
    let cancel_token = CancellationToken::new();
    let task_token = cancel_token.clone();
    let agent_mode = tui.input_area.agent_mode();
    tui.active_cancel_token = Some(cancel_token);
    tui.status_bar.is_streaming = true;
    debug!("LINEAR_DEBUG_START | is_streaming=true | context_t={}", tui.status_bar.context_tokens);

    // Resolve @file references and inject file contents as XML blocks
    let prompt_to_send = {
        let mut text = clean_text;
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let (within, _oversized) = file_injection::parse_at_refs(&text, &cwd, 1024);
        if !within.is_empty() {
            let blocks = file_injection::build_file_blocks(&within);
            text.push_str("

");
            text.push_str(&blocks);
        }
        text
    };
    let role_to_send = role;

    info!(
        "STREAM_SPAWN | prompt_chars={} | role={}",
        prompt_to_send.len(), role_label
    );

    tokio::spawn(async move {
        tokio::select! {
            _ = task_token.cancelled() => {}
            _ = async {
                let result = if agent_mode.is_chat() {
                    chat_port_clone.run_chat_request(&prompt_to_send, event_sender_clone.clone()).await
                } else {
                    chat_port_clone.run_agent_request(&prompt_to_send, event_sender_clone.clone(), agent_mode).await
                };
                match result {
                    Ok(_result) => {
                        // Completed — events already sent via event_sender
                    }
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
