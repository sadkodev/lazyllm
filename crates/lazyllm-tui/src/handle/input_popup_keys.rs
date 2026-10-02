use std::io;

use crossterm::event;
use lazyllm_core::config::ShortcutMode;
use crate::clipboard::clipboard_copy;
use crate::components::{TuiMode, View};
use crate::components::shortcut_picker::PickerState;
use crate::tui::Tui;
use crate::handle;

pub(crate) async fn handle_session_list_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if !matches!(tui.current_view, View::SessionList) { return None; }
    match key.code {
        event::KeyCode::Down | event::KeyCode::Char('j') => {
            tui.session_picker.next();
        }
        event::KeyCode::Up | event::KeyCode::Char('k') => {
            tui.session_picker.prev();
        }
        event::KeyCode::Enter => {
            tui.switch_to_selected_session().await;
        }
        event::KeyCode::Char('n') => {
            tui.create_new_session().await;
        }
        event::KeyCode::Char('d') => {
            tui.delete_selected_session().await;
        }
        event::KeyCode::Esc => {
            tui.current_view = View::Normal;
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) async fn handle_sessions_popup_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let View::WithPopup(ref popup) = tui.current_view {
        if popup != "sessions" || key.modifiers != event::KeyModifiers::NONE { return None; }
    } else {
        return None;
    }
    match key.code {
        event::KeyCode::Down | event::KeyCode::Char('j') => {
            tui.session_picker.next();
        }
        event::KeyCode::Up | event::KeyCode::Char('k') => {
            tui.session_picker.prev();
        }
        event::KeyCode::Enter => {
            tui.switch_to_selected_session().await;
        }
        event::KeyCode::Char('n') => {
            tui.create_new_session().await;
        }
        event::KeyCode::Char('d') => {
            tui.delete_selected_session().await;
        }
        event::KeyCode::Esc => {
            tui.current_view = View::Normal;
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_mcp_popup_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let View::WithPopup(ref popup) = tui.current_view {
        if popup == "mcp_list" {
            if key.code == event::KeyCode::Esc {
                tui.current_view = View::Normal;
            }
            return Some(Ok(false));
        }
    }
    None
}

pub(crate) fn handle_search_popup_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let View::WithPopup(ref popup) = tui.current_view {
        if popup != "search" { return None; }
    } else {
        return None;
    }
    match key.code {
        event::KeyCode::Enter | event::KeyCode::Esc => {
            tui.current_view = View::Normal;
            tui.input_area.search_buffer = None;
        }
        event::KeyCode::Char(c) => {
            let mut query = tui.chat_area.search_query.clone().unwrap_or_default();
            query.push(c);
            tui.chat_area.set_search_query(Some(query.clone()));
            tui.input_area.search_buffer = Some(query);
        }
        event::KeyCode::Backspace => {
            if let Some(mut query) = tui.chat_area.search_query.clone() {
                query.pop();
                let new_q = if query.is_empty() { None } else { Some(query) };
                tui.chat_area.set_search_query(new_q.clone());
                tui.input_area.search_buffer = new_q;
            }
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) async fn handle_action_menu_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let View::WithPopup(ref popup) = tui.current_view {
        if popup != "action_menu" || key.modifiers != event::KeyModifiers::NONE { return None; }
    } else {
        return None;
    }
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
                    return Some(handle::ui_action_handlers::handle_parallel_action_request(tui, cmd, context).await);
                }
            }
            return Some(Ok(false));
        }
        event::KeyCode::Esc => {
            tui.current_view = View::Normal;
        }
        event::KeyCode::Char('j') | event::KeyCode::Down => {
            tui.action_menu.next();
        }
        event::KeyCode::Char('k') | event::KeyCode::Up => {
            tui.action_menu.prev();
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) async fn handle_model_picker_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.current_view != View::WithPopup("model_picker".to_string()) || key.modifiers != event::KeyModifiers::NONE {
        return None;
    }
    match key.code {
        event::KeyCode::Tab | event::KeyCode::Char('l') | event::KeyCode::Right
        | event::KeyCode::Char('h') | event::KeyCode::Left => {
            tui.model_picker.is_selecting_model = !tui.model_picker.is_selecting_model;
        }
        event::KeyCode::Down | event::KeyCode::Char('j') => {
            if tui.model_picker.is_selecting_model {
                tui.model_picker.next_model();
            } else {
                tui.model_picker.next_provider();
            }
        }
        event::KeyCode::Up | event::KeyCode::Char('k') => {
            if tui.model_picker.is_selecting_model {
                tui.model_picker.prev_model();
            } else {
                tui.model_picker.prev_provider();
            }
        }
        event::KeyCode::Enter => {
            if let Some((provider, model_name)) = tui.model_picker.get_selected() {
                tui.apply_model_change(provider, model_name).await;
                tui.current_view = View::Normal;
            }
        }
        event::KeyCode::Esc => {
            tui.current_view = View::Normal;
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) async fn handle_shell_popup_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if let View::Shell(ref content) = tui.current_view {
        match key.code {
            event::KeyCode::Enter => {
                let content_to_send = content.clone();
                tui.current_view = View::Normal;
                return Some(handle::ui_send_message::handle_send_message(tui, format!("[USER_APPROVED_STDOUT] {}", content_to_send)).await);
            }
            event::KeyCode::Esc => {
                tui.current_view = View::Normal;
                return Some(Ok(false));
            }
            _ => {}
        }
    }
    None
}

pub(crate) async fn handle_shortcut_editor_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.current_view != View::ShortcutEditor { return None; }
    match tui.shortcut_picker.state {
        PickerState::Browsing => {
            match key.code {
                event::KeyCode::Char('j') | event::KeyCode::Down => {
                    tui.shortcut_picker.next_item();
                }
                event::KeyCode::Char('k') | event::KeyCode::Up => {
                    tui.shortcut_picker.prev_item();
                }
                event::KeyCode::Tab => {
                    tui.shortcut_picker.next_mode();
                }
                event::KeyCode::Enter => {
                    tui.shortcut_picker.start_capture();
                }
                event::KeyCode::Esc => {
                    tui.current_view = View::Normal;
                }
                _ => return None,
            }
            Some(Ok(false))
        }
        PickerState::Capturing { .. } => {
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
            Some(Ok(false))
        }
    }
}
