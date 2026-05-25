use std::io;

use crossterm::event;
use lazyllm_core::config::ShortcutMode;
use crate::clipboard::clipboard_copy;
use crate::event::{AppEvent, PermissionResponse};
use crate::components::chat::ChatMessageType;
use crate::components::thinking_bar::ModelState;
use crate::components::header::CallStatus;
use crate::components::{PermissionBar, TuiMode, View};
use crate::components::shortcut_picker::PickerState;
use crate::tui::Tui;
use crate::handle;

pub(crate) async fn handle_key(tui: &mut Tui, key: event::KeyEvent) -> io::Result<bool> {
    if tui.header.data.status == CallStatus::Active
        && key.code == event::KeyCode::Esc
    {
        handle::stream_events::handle_stop_signal(tui)?;
    return Ok(false);
    }

    if matches!(tui.current_view, View::SessionList) {
        match key.code {
            event::KeyCode::Down | event::KeyCode::Char('j') => {
                tui.session_picker.next();
                return Ok(false);
            }
            event::KeyCode::Up | event::KeyCode::Char('k') => {
                tui.session_picker.prev();
                return Ok(false);
            }
            event::KeyCode::Enter => {
                tui.switch_to_selected_session().await;
                return Ok(false);
            }
            event::KeyCode::Char('n') => {
                tui.create_new_session().await;
                return Ok(false);
            }
            event::KeyCode::Char('d') => {
                tui.delete_selected_session().await;
                return Ok(false);
            }
            event::KeyCode::Esc => {
                tui.current_view = View::Normal;
                return Ok(false);
            }
            _ => {}
        }
    }

    if let View::WithPopup(ref popup) = tui.current_view {
        if popup == "sessions" && key.modifiers == event::KeyModifiers::NONE {
            match key.code {
                event::KeyCode::Down | event::KeyCode::Char('j') => {
                    tui.session_picker.next();
                    return Ok(false);
                }
                event::KeyCode::Up | event::KeyCode::Char('k') => {
                    tui.session_picker.prev();
                    return Ok(false);
                }
                event::KeyCode::Enter => {
                    tui.switch_to_selected_session().await;
                    return Ok(false);
                }
                event::KeyCode::Char('n') => {
                    tui.create_new_session().await;
                    return Ok(false);
                }
                event::KeyCode::Char('d') => {
                tui.delete_selected_session().await;
                    return Ok(false);
                }
                event::KeyCode::Esc => {
                    tui.current_view = View::Normal;
                    return Ok(false);
                }
                _ => {}
            }
            return Ok(false);
        }
    }

    if let View::WithPopup(ref popup) = tui.current_view {
        if popup == "search" {
            match key.code {
                event::KeyCode::Enter | event::KeyCode::Esc => {
                    tui.current_view = View::Normal;
                    tui.input_area.search_buffer = None;
                    return Ok(false);
                }
                event::KeyCode::Char(c) => {
                    let mut query =
                        tui.chat_area.search_query.clone().unwrap_or_default();
                    query.push(c);
                    tui.chat_area.set_search_query(Some(query.clone()));
                    tui.input_area.search_buffer = Some(query);
                    return Ok(false);
                }
                event::KeyCode::Backspace => {
                    if let Some(mut query) = tui.chat_area.search_query.clone() {
                        query.pop();
                        let new_q =
                            if query.is_empty() { None } else { Some(query) };
                        tui.chat_area.set_search_query(new_q.clone());
                        tui.input_area.search_buffer = new_q;
                    }
                    return Ok(false);
                }
                _ => {}
            }
        }
    }

    if let View::WithPopup(ref popup) = tui.current_view {
        if popup == "action_menu" && key.modifiers == event::KeyModifiers::NONE {
            match key.code {
                event::KeyCode::Enter => {
                    if let Some(item) = tui.action_menu.get_selected() {
                        let cmd = item.command.clone();
                        let context = tui.chat_area.get_selected_text();
                        tui.current_view = View::Normal;
                        if cmd == "/copy" {
                            let _ = clipboard_copy(&context);
                            tui.chat_area.exit_visual_mode();
                            tui.input_area.set_input_mode(TuiMode::Normal);
                        } else {
                            return handle::ui_events::handle_parallel_action_request(tui, cmd, context).await;
                        }
                    }
                    return Ok(false);
                }
                event::KeyCode::Esc => {
                    tui.current_view = View::Normal;
                    return Ok(false);
                }
                event::KeyCode::Char('j') | event::KeyCode::Down => {
                    tui.action_menu.next();
                    return Ok(false);
                }
                event::KeyCode::Char('k') | event::KeyCode::Up => {
                    tui.action_menu.prev();
                    return Ok(false);
                }
                _ => {}
            }
        }
    }

    if tui.input_area.input_mode() == TuiMode::Visual {
        if tui.chat_area.cursor_y.is_none() {
            tui.chat_area.enter_visual_mode();
        }
        let smode = ShortcutMode::Visual;
        if let Some(action) = tui.input_area.shortcut_engine.resolve(&key, smode) {
            use lazyllm_core::shortcut::ShortcutAction;
            match action {
                ShortcutAction::EnterNormal => {
                    tui.chat_area.exit_visual_mode();
                    tui.input_area.set_input_mode(TuiMode::Normal);
                    return Ok(false);
                }
                ShortcutAction::OpenSearch => {
                    tui.chat_area.search_query = None;
                    tui.input_area.search_buffer = Some(String::new());
                    tui.current_view = View::WithPopup("search".to_string());
                    return Ok(false);
                }
                ShortcutAction::OpenActionMenu => {
                    if tui.chat_area.cursor_y.is_some() {
                        tui.current_view = View::WithPopup("action_menu".to_string());
                    }
                    return Ok(false);
                }
                ShortcutAction::CursorUp => {
                    tui.chat_area.move_cursor_up();
                    return Ok(false);
                }
                ShortcutAction::CursorDown => {
                    tui.chat_area.move_cursor_down(tui.chat_area.total_items);
                    return Ok(false);
                }
                ShortcutAction::StartSelection => {
                    tui.chat_area.selection_start = tui.chat_area.cursor_y;
                    return Ok(false);
                }
                ShortcutAction::CopySelection => {
                    let text = tui.chat_area.get_selected_text();
                    let _ = clipboard_copy(&text);
                    tui.chat_area.exit_visual_mode();
                    tui.input_area.set_input_mode(TuiMode::Normal);
                    return Ok(false);
                }
                ShortcutAction::JumpNextMatch => {
                    tui.chat_area.jump_to_next_match();
                    return Ok(false);
                }
                ShortcutAction::JumpPrevMatch => {
                    tui.chat_area.jump_to_prev_match();
                    return Ok(false);
                }
                _ => {}
            }
        }
    }

    if tui.input_area.input_mode() == TuiMode::Normal && key.modifiers == event::KeyModifiers::NONE && tui.current_view == View::Normal {
        match key.code {
            event::KeyCode::Char('j') | event::KeyCode::Down => {
                tui.chat_area.scroll_down();
                return Ok(false);
            }
            event::KeyCode::Char('k') | event::KeyCode::Up => {
                tui.chat_area.scroll_up();
                return Ok(false);
            }
            event::KeyCode::Char('G') => {
                tui.chat_area.scroll_to_bottom();
                return Ok(false);
            }
            event::KeyCode::Char('g') => {
                tui.chat_area.scroll_to_top();
                return Ok(false);
            }
            event::KeyCode::PageUp => {
                tui.chat_area.half_page_up();
                return Ok(false);
            }
            event::KeyCode::PageDown => {
                tui.chat_area.half_page_down();
                return Ok(false);
            }
            _ => {}
        }
    }

    if tui.current_view == View::WithPopup("model_picker".to_string()) && key.modifiers == event::KeyModifiers::NONE {
        match key.code {
            event::KeyCode::Tab
            | event::KeyCode::Char('l')
            | event::KeyCode::Right
            | event::KeyCode::Char('h')
            | event::KeyCode::Left => {
                tui.model_picker.is_selecting_model =
                    !tui.model_picker.is_selecting_model;
                return Ok(false);
            }
            event::KeyCode::Down | event::KeyCode::Char('j') => {
                if tui.model_picker.is_selecting_model {
                    tui.model_picker.next_model();
                } else {
                    tui.model_picker.next_provider();
                }
                return Ok(false);
            }
            event::KeyCode::Up | event::KeyCode::Char('k') => {
                if tui.model_picker.is_selecting_model {
                    tui.model_picker.prev_model();
                } else {
                    tui.model_picker.prev_provider();
                }
                return Ok(false);
            }
            event::KeyCode::Enter => {
                if let Some((provider, model_name)) =
                    tui.model_picker.get_selected()
                {
                    tui.apply_model_change(provider, model_name).await;
                    tui.current_view = View::Normal;
                }
                return Ok(false);
            }
            event::KeyCode::Esc => {
                tui.current_view = View::Normal;
                return Ok(false);
            }
            _ => {}
        }
    }

    if let View::Shell(ref content) = tui.current_view {
        if key.code == event::KeyCode::Enter {
            let content_to_send = content.clone();
            tui.current_view = View::Normal;
            return handle::ui_events::handle_send_message(tui, format!("[USER_APPROVED_STDOUT] {}", content_to_send)).await;
        }
    }

    if tui.current_view == View::ShortcutEditor {
        use crate::components::shortcut_picker::PickerState;
        match tui.shortcut_picker.state {
            PickerState::Browsing => {
                match key.code {
                    event::KeyCode::Char('j') | event::KeyCode::Down => {
                        tui.shortcut_picker.next_item();
                        return Ok(false);
                    }
                    event::KeyCode::Char('k') | event::KeyCode::Up => {
                        tui.shortcut_picker.prev_item();
                        return Ok(false);
                    }
                    event::KeyCode::Tab => {
                        tui.shortcut_picker.next_mode();
                        return Ok(false);
                    }
                    event::KeyCode::Enter => {
                        tui.shortcut_picker.start_capture();
                        return Ok(false);
                    }
                    event::KeyCode::Esc => {
                        tui.current_view = View::Normal;
                        return Ok(false);
                    }
                    _ => {}
                }
                return Ok(false);
            }
            PickerState::Capturing { mode, action_idx } => {
                use crate::components::shortcut_picker::CaptureResult;
                match tui.shortcut_picker.handle_key_in_capture(key) {
                    CaptureResult::Captured => {
                        if let Some((mode, action, binding)) = tui.shortcut_picker.capture_result.take() {
                            if let Err(e) = tui.input_area.shortcut_engine.rebind(mode, action, binding.clone()) {
                                tui.shortcut_picker.error_message = Some(e.to_string());
                            } else {
                                tui.global_config.shortcuts = tui.input_area.shortcut_engine.config().clone();
                                let _ = tui.config_repo.save(&tui.global_config);
                                tui.shortcut_picker.error_message = None;
                            }
                        }
                    }
                    CaptureResult::Cancelled => {}
                }
                return Ok(false);
            }
        }
    }

    if let CallStatus::Error(ref err_msg) = tui.header.data.status {
        if key.code == event::KeyCode::Char('d') {
            tui.current_view = View::Secondary(
                "Debugging Failed Call".to_string(),
                err_msg.clone(),
            );
            return Ok(false);
        }
        if key.code == event::KeyCode::Esc {
            tui.header.data.status = CallStatus::Idle;
            tui.thinking_bar.end_request();
            return Ok(false);
        }
    }

    if let View::Secondary(_, _) = tui.current_view {
        if key.code == event::KeyCode::Esc || key.code == event::KeyCode::Enter {
            tui.current_view = View::Normal;
            return Ok(false);
        }
    }

    if tui.current_view == View::QuitConfirm {
        match key.code {
            event::KeyCode::Char('y') | event::KeyCode::Char('Y') => {
                return Ok(true);
            }
            event::KeyCode::Char('n') | event::KeyCode::Char('N') | event::KeyCode::Esc => {
                tui.current_view = View::Normal;
                return Ok(false);
            }
            _ => { return Ok(false); }
        }
    }

    if tui.current_view == View::AgentActionPopup {
        match key.code {
            event::KeyCode::Esc | event::KeyCode::Enter => {
                tui.current_view = View::Normal;
                return Ok(false);
            }
            event::KeyCode::Up | event::KeyCode::Char('k') => {
                tui.agent_action_scroll = tui.agent_action_scroll.saturating_sub(1);
                return Ok(false);
            }
            event::KeyCode::Down | event::KeyCode::Char('j') => {
                tui.agent_action_scroll = tui.agent_action_scroll.saturating_add(1);
                return Ok(false);
            }
            event::KeyCode::PageUp => {
                tui.agent_action_scroll = tui.agent_action_scroll.saturating_sub(10);
                return Ok(false);
            }
            event::KeyCode::PageDown => {
                tui.agent_action_scroll = tui.agent_action_scroll.saturating_add(10);
                return Ok(false);
            }
            _ => { return Ok(false); }
        }
    }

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
    }
    Ok(false)
}
