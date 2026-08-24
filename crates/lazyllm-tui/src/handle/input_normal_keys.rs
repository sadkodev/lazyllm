use std::io;

use crossterm::event;
use lazyllm_core::config::ShortcutMode;
use lazyllm_core::shortcut::ShortcutAction;
use crate::clipboard::clipboard_copy;
use crate::components::chat::ChatMessageType;
use crate::components::header::CallStatus;
use crate::components::{TuiMode, View};
use crate::tui::Tui;

pub(crate) fn handle_visual_mode_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.input_area.input_mode() != TuiMode::Visual { return None; }
    if tui.chat_area.cursor_y.is_none() {
        tui.chat_area.enter_visual_mode();
    }
    let smode = ShortcutMode::Visual;
    let action = tui.input_area.shortcut_engine.resolve(&key, smode)?;
    match action {
        ShortcutAction::EnterNormal => {
            tui.chat_area.exit_visual_mode();
            tui.input_area.set_input_mode(TuiMode::Normal);
        }
        ShortcutAction::OpenSearch => {
            tui.chat_area.search_query = None;
            tui.input_area.search_buffer = Some(String::new());
            tui.current_view = View::WithPopup("search".to_string());
        }
        ShortcutAction::OpenActionMenu => {
            if tui.chat_area.cursor_y.is_some() {
                tui.current_view = View::WithPopup("action_menu".to_string());
            }
        }
        ShortcutAction::CursorUp => {
            tui.chat_area.move_cursor_up();
        }
        ShortcutAction::CursorDown => {
            tui.chat_area.move_cursor_down(tui.chat_area.total_items);
        }
        ShortcutAction::StartSelection => {
            tui.chat_area.selection_start = tui.chat_area.cursor_y;
        }
        ShortcutAction::CopySelection => {
            let text = tui.chat_area.get_selected_text();
            let _ = clipboard_copy(&text);
            tui.chat_area.exit_visual_mode();
            tui.input_area.set_input_mode(TuiMode::Normal);
        }
        ShortcutAction::JumpNextMatch => {
            tui.chat_area.jump_to_next_match();
        }
        ShortcutAction::JumpPrevMatch => {
            tui.chat_area.jump_to_prev_match();
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_normal_scroll_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.input_area.input_mode() != TuiMode::Normal
        || key.modifiers != event::KeyModifiers::NONE
        || tui.current_view != View::Normal
    {
        return None;
    }
    match key.code {
        event::KeyCode::Char('j') | event::KeyCode::Down => {
            tui.chat_area.scroll_down();
        }
        event::KeyCode::Char('k') | event::KeyCode::Up => {
            tui.chat_area.scroll_up();
        }
        event::KeyCode::Char('G') => {
            tui.chat_area.scroll_to_bottom();
        }
        event::KeyCode::Char('g') => {
            tui.chat_area.scroll_to_top();
        }
        event::KeyCode::PageUp => {
            tui.chat_area.half_page_up();
        }
        event::KeyCode::PageDown => {
            tui.chat_area.half_page_down();
        }
        event::KeyCode::Char('a') => {
            if tui.current_view == View::AgentActionPopup {
                tui.current_view = View::Normal;
            } else if !tui.agent_action_buffer.is_empty() {
                tui.current_view = View::AgentActionPopup;
            }
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_error_state_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if !matches!(tui.header.data.status, CallStatus::Error(_)) { return None; }
    match key.code {
        event::KeyCode::Char('d') => {
            if let CallStatus::Error(ref err_msg) = tui.header.data.status {
                tui.current_view = View::Secondary(
                    "Debugging Failed Call".to_string(),
                    err_msg.clone(),
                );
            }
        }
        event::KeyCode::Esc => {
            tui.header.data.status = CallStatus::Idle;
            tui.thinking_bar.end_request();
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_secondary_view_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if !matches!(tui.current_view, View::Secondary(_, _)) { return None; }
    match key.code {
        event::KeyCode::Esc | event::KeyCode::Enter => {
            tui.current_view = View::Normal;
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_quit_confirm_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.current_view != View::QuitConfirm { return None; }
    match key.code {
        event::KeyCode::Char('y') | event::KeyCode::Char('Y') => {
            return Some(Ok(true));
        }
        event::KeyCode::Char('n') | event::KeyCode::Char('N') | event::KeyCode::Esc => {
            tui.current_view = View::Normal;
        }
        _ => {}
    }
    Some(Ok(false))
}

pub(crate) fn handle_agent_popup_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.current_view != View::AgentActionPopup { return None; }
    if key.code == event::KeyCode::Esc {
        tui.current_view = View::Normal;
    }
    Some(Ok(false))
}
