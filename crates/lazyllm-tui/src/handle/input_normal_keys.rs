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
    // First key after entering visual mode: initialise the cursor and anchor
    // the selection immediately (vim-style single-keypress feel).
    if tui.chat_area.cursor_y.is_none() {
        let linewise = tui.input_area.visual_linewise_pending;
        tui.input_area.visual_linewise_pending = false;
        if linewise {
            tui.chat_area.enter_visual_mode_linewise();
        } else {
            tui.chat_area.enter_visual_mode();
            tui.chat_area.start_selection();
        }
    }
    let smode = ShortcutMode::Visual;
    let action = tui.input_area.shortcut_engine.resolve(&key, smode)?;
    match action {
        ShortcutAction::EnterNormal => {
            tui.chat_area.exit_visual_mode();
            tui.input_area.set_input_mode(TuiMode::Normal);
        }
        ShortcutAction::OpenSearch => {
            tui.chat_area.set_search_query(None);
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
        ShortcutAction::CursorLeft => {
            tui.chat_area.move_cursor_left();
        }
        ShortcutAction::CursorRight => {
            tui.chat_area.move_cursor_right();
        }
        ShortcutAction::WordForward => {
            tui.chat_area.move_word_forward();
        }
        ShortcutAction::WordBackward => {
            tui.chat_area.move_word_backward();
        }
        ShortcutAction::LineStart => {
            tui.chat_area.move_to_line_start();
        }
        ShortcutAction::LineEnd => {
            tui.chat_area.move_to_line_end();
        }
        ShortcutAction::ToggleLinewise => {
            tui.chat_area.toggle_linewise();
        }
        ShortcutAction::StartSelection => {
            tui.chat_area.start_selection();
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

/// Handle scroll keys (j/k/↑/↓/PgUp/PgDn/g/G) and Esc for scrollable popup
/// views (Help, Secondary, Shell). Returns Some if the key was consumed.
pub(crate) fn handle_popup_scroll_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    let is_scrollable = matches!(
        tui.current_view,
        View::Help | View::Secondary(_, _) | View::Shell(_)
    );
    if !is_scrollable { return None; }

    // Esc closes any scrollable popup
    if key.code == event::KeyCode::Esc {
        tui.current_view = View::Normal;
        tui.popup_scroll = 0;
        return Some(Ok(false));
    }

    // Estimate visible lines (rough — popup is ~60% of terminal height minus borders/hint)
    let term_height = tui.terminal_manager.terminal_mut().size().map(|s| s.height).unwrap_or(40);
    let visible = (term_height as usize)
        .saturating_sub(8) // header(3) + thinking(1) + input(3) + status(1) approx
        .max(1);

    // Estimate total lines from the content (best effort)
    let total = match &tui.current_view {
        View::Help => Tui::get_help_text().lines().count(),
        View::Secondary(_, content) | View::Shell(content) => content.lines().count(),
        _ => 0,
    };

    let consumed = crate::components::popup::ScrollableContent::handle_key(
        &mut tui.popup_scroll,
        key.code,
        visible,
        total,
    );

    if consumed {
        Some(Ok(false))
    } else {
        None
    }
}
