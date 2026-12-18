use std::io;
use std::sync::Arc;

use lazyllm_core::config::ShortcutMode;
use lazyllm_core::shortcut::ShortcutAction;
use lazyllm_app::security::system_info::SystemInfo;
use crate::event::AppEvent;
use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::components::{PermissionBar, TuiMode, View};
use crate::icons::{ICON_SUCCESS, ICON_WARNING};
use crate::tui::Tui;
use crate::handle;

pub(crate) async fn handle_ui_event(tui: &mut Tui, event: AppEvent) -> io::Result<bool> {
    match event {
        AppEvent::ParallelActionUpdate(chunk) => {
            tui.explanation_buffer.push_str(&chunk);
            Ok(false)
        }
        AppEvent::ParallelActionEnd => {
            tui.is_waiting_explanation = false;
            Ok(false)
        }
        AppEvent::ParallelActionRequest { command, context } => {
            handle::ui_action_handlers::handle_parallel_action_request(tui, command, context).await
        }
        AppEvent::Paste(text) => {
            tui.input_area.handle_paste(text);
            Ok(false)
        }
        AppEvent::OpenMcpList(items) => {
            handle_mcp_list(tui, items).await
        }
        AppEvent::OpenModelPicker => {
            tui.current_view = View::ModelPicker;
            Ok(false)
        }
        AppEvent::OpenSessions => {
            tui.open_sessions_popup().await;
            Ok(false)
        }
        AppEvent::NewSession => {
            tui.create_new_session().await;
            Ok(false)
        }
        AppEvent::DeleteSession => {
            tui.delete_selected_session().await;
            Ok(false)
        }
        AppEvent::Quit => {
            tui.current_view = View::QuitConfirm;
            Ok(false)
        }
        AppEvent::ShowHelp => {
            tui.current_view = View::Help;
            tui.popup_scroll = 0;
            Ok(false)
        }
        AppEvent::ClearChat => {
            tui.chat_area.clear();
            tui.clear_active_session().await;
            Ok(false)
        }
        AppEvent::LspContext { command: _, args } => {
            handle_lsp_context(tui, &args);
            Ok(false)
        }
        AppEvent::GitContext { command: _, args: _ } => {
            handle_git_context(tui);
            Ok(false)
        }
        AppEvent::DebugContext { command: _, args } => {
            handle_debug_context(tui, &args);
            Ok(false)
        }
        AppEvent::OpenSearch => {
            tui.input_area.set_input_mode(TuiMode::Visual);
            tui.chat_area.enter_buffer(None);
            tui.chat_area.set_search_query(None);
            tui.input_area.search_buffer = Some(String::new());
            tui.current_view = View::Search;
            Ok(false)
        }
        AppEvent::OpenActionMenu => {
            if tui.chat_area.in_buffer() {
                tui.current_view = View::ActionMenu;
            }
            Ok(false)
        }
        AppEvent::OpenShortcutEditor => {
            tui.shortcut_picker.switch_mode(ShortcutMode::Normal);
            tui.current_view = View::ShortcutEditor;
            Ok(false)
        }
        AppEvent::ShortcutRebound { mode, action, binding } => {
            handle_shortcut_rebound(tui, mode, action, binding);
            Ok(false)
        }
        AppEvent::EditorEvent(ref event) => {
            handle_editor_event(tui, event);
            Ok(false)
        }
        AppEvent::StartWatchMode => {
            tui.input_area.set_input_mode(TuiMode::Watch);
            tui.current_view = View::Watch;
            Ok(false)
        }
        AppEvent::StopWatchMode => {
            tui.header.data.nvim_connected = false;
            tui.input_area.set_input_mode(TuiMode::Normal);
            tui.current_view = View::Normal;
            Ok(false)
        }
        AppEvent::SendMessage(text) => {
            handle::ui_send_message::handle_send_message(tui, text).await
        }
        AppEvent::OpenShellPopup(content) => {
            let final_content = content.unwrap_or_else(|| tui.last_tool_output.clone());
            tui.current_view = View::Shell(final_content);
            tui.popup_scroll = 0;
            Ok(false)
        }
        AppEvent::ModelsLoaded(models) => {
            handle_models_loaded(tui, models);
            Ok(false)
        }
        AppEvent::ConfirmToolAction { tool_name, input } => {
            tui.pending_tool_input = Some(input);
            tui.current_view = View::ConfirmAction(tool_name);
            Ok(false)
        }
        AppEvent::ToolActionConfirmed => {
            handle_tool_action_confirmed(tui).await;
            Ok(false)
        }
        AppEvent::RequestToolPermission { tool_name, args_preview, risk_level, response_tx } => {
            tui.permission_bar = Some(PermissionBar::new(tool_name.clone(), args_preview.clone(), risk_level));
            tui.pending_permission_tx = Some(response_tx);
            tui.current_view = View::PermissionPrompt;
            Ok(false)
        }
        AppEvent::AgentChanged(agent_name) => {
            tui.header.data.active_agent = agent_name;
            Ok(false)
        }
        AppEvent::AgentModeChanged(agent_mode) => {
            let prev_mode = tui.input_area.agent_mode();
            let prev_type = prev_mode.session_type();
            let new_type = agent_mode.session_type();
            // CHAT and the coding modes use different sessions: switching
            // mid-run would move the UI away from the running request.
            if prev_type != new_type && tui.refuse_while_running("Switching between CHAT and the coding modes") {
                tui.input_area.set_agent_mode(prev_mode);
                return Ok(false);
            }
            tui.input_area.set_agent_mode(agent_mode);
            tui.header.data.agent_mode = agent_mode;
            tui.agent_status.agent_mode = agent_mode;
            if prev_type != new_type {
                tui.switch_session_for_mode(agent_mode).await;
            }
            Ok(false)
        }
        AppEvent::AgentPipelineStarted { name, steps } => {
            tui.agent_status.set_pipeline(&name, steps.len());
            tui.chat_area.push_message(
                ChatMessageType::System,
                format!("[PIPELINE] Started: {} ({} steps)", name, steps.len()),
            );
            Ok(false)
        }
        AppEvent::AgentPipelineStep { step, name, .. } => {
            tui.agent_status.update_step(step, &name);
            Ok(false)
        }
        AppEvent::AgentPipelineEnded => {
            tui.agent_status.clear();
            tui.chat_area.push_message(
                ChatMessageType::System,
                format!("{} Pipeline completed", ICON_SUCCESS),
            );
            Ok(false)
        }
        AppEvent::SetToolActive(active) => {
            tui.activity.on_tools_running(active);
            if active {
                tui.thinking_bar.start_tool("tool");
            } else {
                tui.thinking_bar.end_tool();
            }
            Ok(false)
        }
        AppEvent::ToolError { tool_name, message, elapsed } => {
            tui.chat_area.push_formatted(
                ChatMessageType::System,
                format!("{} {} [{}s] {}", ICON_WARNING, tool_name, elapsed, message),
                ContentFormat::ToolCall,
            );
            Ok(false)
        }
        AppEvent::AgentLoopToolResult { tool_name, output, is_error, duration_ms, diff } => {
            tui.activity.on_tool_result(&tool_name, is_error, duration_ms, &output);
            handle_tool_result(tui, tool_name, output, is_error, duration_ms, diff);
            Ok(false)
        }
        _ => Ok(false),
    }
}

async fn handle_mcp_list(tui: &mut Tui, items: Vec<lazyllm_core::events::McpServerItem>) -> io::Result<bool> {
    let servers = if items.is_empty() {
        let port = Arc::clone(&tui.chat_port);
        port.mcp_servers_info().await
    } else {
        items
    };
    tui.mcp_picker.set_servers(servers);
    tui.current_view = View::McpList;
    Ok(false)
}

fn handle_lsp_context(tui: &mut Tui, args: &str) {
    if !args.is_empty() {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("[LSP Context {}]: {}", args, "Feature in development - LSP integration coming soon"),
        );
    } else {
        tui.chat_area.push_message(
            ChatMessageType::System,
            "[LSP Context] Feature in development - will show diagnostics, references, and completions from your LSP server".to_string(),
        );
    }
}

fn handle_git_context(tui: &mut Tui) {
    let git_branch = SystemInfo::get_git_branch().unwrap_or_else(|| "no-repo".to_string());
    let git_status = SystemInfo::get_git_status().unwrap_or_else(|_| "unknown".to_string());
    tui.chat_area.push_message(
        ChatMessageType::System,
        format!("[Git Context]\nBranch: {}\nStatus: {}", git_branch, git_status),
    );
}

fn handle_debug_context(tui: &mut Tui, args: &str) {
    if let Some(ref tool_output) = tui.pending_tool_input {
        tui.popup_scroll = 0;
        tui.current_view = View::Secondary(
            "Debugging Context".to_string(),
            format!("Last Tool Output: {}\n\nDebug Args: {}", tool_output, args),
        );
    } else {
        tui.chat_area.push_message(
            ChatMessageType::System,
            format!("[Debug Context]: {} - No recent tool output to inspect", args),
        );
    }
}

fn handle_shortcut_rebound(tui: &mut Tui, mode: ShortcutMode, action: ShortcutAction, binding: String) {
    if let Err(e) = tui.input_area.shortcut_engine.rebind(mode, action, binding.clone()) {
        tui.shortcut_picker.error_message = Some(e.to_string());
    } else {
        tui.global_config.shortcuts = tui.input_area.shortcut_engine.config().clone();
        let _ = tui.config_repo.save(&tui.global_config);
        tui.shortcut_picker.error_message = None;
    }
}

fn handle_editor_event(tui: &mut Tui, event: &lazyllm_core::editor::EditorEvent) {
    if matches!(event, lazyllm_core::editor::EditorEvent::Handshake { .. }) {
        if tui.current_view != View::Watch {
            tracing::info!("Auto-entering Watch mode from handshake");
            tui.input_area.set_input_mode(TuiMode::Watch);
            tui.current_view = View::Watch;
            tui.header.data.nvim_connected = true;
            return;
        }
    }
    tui.header.data.nvim_connected = true;
}

fn handle_models_loaded(tui: &mut Tui, models: Vec<lazyllm_core::events::ModelInfo>) {
    let provider = match tui.model_picker.provider_order[tui.model_picker.selected_provider_idx] {
        lazyllm_core::model::ModelProvider::Ollama => lazyllm_core::model::ModelProvider::Ollama,
        lazyllm_core::model::ModelProvider::Gemini => lazyllm_core::model::ModelProvider::Gemini,
        lazyllm_core::model::ModelProvider::OpenAI => lazyllm_core::model::ModelProvider::OpenAI,
    };
    tui.model_picker.set_models(provider, models.clone());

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
        }
        _ => {
            let fallback_claim = 32768usize;
            let effective = user_limit.resolve(fallback_claim);
            tracing::info!(
                "CONTEXT_SYNC_FALLBACK | model={} | user_limit={:?} | fallback_claim={} | effective={}",
                current_model_name, user_limit, fallback_claim, effective
            );
            tui.status_bar.max_context_tokens = effective as u32;
        }
    }
}

async fn handle_tool_action_confirmed(tui: &mut Tui) {
    if let Some(tool_input) = tui.pending_tool_input.take() {
        let event_sender_clone = tui.event_sender.clone();
        let tool_name = tool_input.split(':').next().unwrap_or("shell_command").to_string();
        tokio::spawn(async move {
            let message = format!("[TOOL_OUTPUT] {} execution requested", tool_name);
            let _ = event_sender_clone.send(AppEvent::SendMessage(message)).await;
        });
    }
    tui.current_view = View::Normal;
}

fn handle_tool_result(
    tui: &mut Tui,
    tool_name: String,
    output: String,
    is_error: bool,
    duration_ms: u64,
    diff: Option<String>,
) {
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
}
