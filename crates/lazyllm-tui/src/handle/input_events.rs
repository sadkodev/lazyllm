use std::io;

use crossterm::event;
use crate::components::chat::ChatMessageType;
use crate::components::header::CallStatus;
use crate::components::{TuiMode, View};
use crate::event::AppEvent;
use crate::tui::Tui;
use crate::handle;
use crate::handle::input_popup_keys;
use crate::handle::input_normal_keys;

/// Time within which the second Esc cancels a running request.
pub(crate) const CANCEL_ARM_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

pub(crate) async fn handle_key(tui: &mut Tui, key: event::KeyEvent) -> io::Result<bool> {
    // Esc cancels a running request — except while navigating the chat,
    // where Esc drops the selection / leaves navigation instead.
    // Cancelling a running request takes Esc twice, in Normal mode with no
    // popup open. Esc in Insert mode only leaves Insert, Esc in a popup only
    // closes it, so moving around never stops the model by accident.
    let request_running = tui.header.data.status == CallStatus::Active;
    if request_running
        && key.code == event::KeyCode::Esc
        && tui.input_area.input_mode() == TuiMode::Normal
        && tui.current_view == View::Normal
    {
        if tui.cancel_armed() {
            tui.cancel_armed_at = None;
            handle::stream_events::handle_stop_signal(tui)?;
        } else {
            tui.cancel_armed_at = Some(std::time::Instant::now());
        }
        return Ok(false);
    }
    // Any other key disarms the pending cancel.
    tui.cancel_armed_at = None;

    if let Some(result) = input_normal_keys::handle_quit_confirm_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_activity_keys(tui, key) {
        return result;
    }

    // Scrollable popup views (Help, Secondary, Shell) — scroll + Esc
    if let Some(result) = input_normal_keys::handle_popup_scroll_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_mcp_popup_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_secondary_view_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_agent_popup_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_error_state_keys(tui, key) {
        return result;
    }

    if let Some(result) = handle_session_list_or_popup(tui, key).await {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_search_popup_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_action_menu_keys(tui, key).await {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_visual_mode_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_block_visual_entry(tui, key) {
        return result;
    }

    if let Some(result) = input_normal_keys::handle_normal_scroll_keys(tui, key) {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_model_picker_keys(tui, key).await {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_shell_popup_keys(tui, key).await {
        return result;
    }

    if let Some(result) = input_popup_keys::handle_shortcut_editor_keys(tui, key).await {
        return result;
    }

    handle_input_or_permission(tui, key).await
}

async fn handle_session_list_or_popup(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let Some(result) = input_popup_keys::handle_session_list_keys(tui, key).await {
        return Some(result);
    }
    None
}

async fn handle_input_or_permission(tui: &mut Tui, key: event::KeyEvent) -> io::Result<bool> {
    if tui.thinking_bar.is_active {
        if let Some(app_event) = tui.input_area.on_key(key) {
            if matches!(app_event, AppEvent::SendMessage(_)) {
                let text = tui.input_area.get_full_text().trim().to_string();
                if !text.is_empty() {
                    tui.pending_messages.push_back(text);
                    tui.input_area.clear_text();
                    tui.chat_area.push_message(
                        ChatMessageType::System,
                        "{} Mensaje encolado — se enviara cuando termine el agente".to_string(),
                    );
                }
                return Ok(false);
            }
        }
    }

    if tui.current_view != View::PermissionPrompt {
        if let Some(app_event) = tui.input_area.on_key(key) {
            return handle::ui_events::handle_ui_event(tui, app_event).await;
        }
    } else {
        return handle_permission_response(tui, key).await;
    }
    Ok(false)
}

async fn handle_permission_response(tui: &mut Tui, key: event::KeyEvent) -> io::Result<bool> {
    use crate::event::PermissionResponse;
    let response = match key.code {
        crossterm::event::KeyCode::Char('y') => {
            tui.current_view = View::Normal;
            Some(PermissionResponse { allowed: true, remember: false })
        }
        crossterm::event::KeyCode::Char('a') => {
            tui.current_view = View::Normal;
            Some(PermissionResponse { allowed: true, remember: true })
        }
        crossterm::event::KeyCode::Char('n') => {
            tui.current_view = View::Normal;
            Some(PermissionResponse { allowed: false, remember: true })
        }
        crossterm::event::KeyCode::Esc => {
            tui.current_view = View::Normal;
            Some(PermissionResponse { allowed: false, remember: false })
        }
        _ => None,
    };
    if let Some(response) = response {
        if let Some(tx) = tui.pending_permission_tx.take() {
            if response.remember && response.allowed {
                if let Some(ref bar) = tui.permission_bar {
                    let mut perms = tui.tool_permissions.lock().await;
                    perms.allow_always(&bar.tool_name);
                }
            }
            if response.remember && !response.allowed {
                if let Some(ref bar) = tui.permission_bar {
                    let mut perms = tui.tool_permissions.lock().await;
                    perms.deny_always(&bar.tool_name);
                }
            }
            tui.permission_bar = None;
            let _ = tx.send(response);
        }
    }
    Ok(false)
}
