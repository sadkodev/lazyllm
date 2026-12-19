use std::io;

use crossterm::event;
use crate::components::chat_vim::{Outcome, VisualKind};
use crate::clipboard::clipboard_copy;
use crate::components::chat::ChatMessageType;
use crate::components::header::CallStatus;
use crate::components::{TuiMode, View};
use crate::tui::Tui;
use crate::window::PaneKind;
use crate::window::panes::{ActionsPane, ActivityPane, ChangesPane, TextPane};

/// Visual mode = the chat as a read-only, vim-navigable buffer. Every key
/// goes to the chat's navigation engine; none leaks into the prompt.
pub(crate) fn handle_visual_mode_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.input_area.input_mode() != TuiMode::Visual || tui.current_view != View::Normal {
        return None;
    }
    tui.sync_chat_buffer();
    tui.notice = None;

    match tui.chat_area.buffer_key(key) {
        Outcome::Handled | Outcome::NextMatch | Outcome::PrevMatch | Outcome::SearchWord(_) => {}
        Outcome::Yank { text, lines } => {
            let chars = text.chars().count();
            let copied = clipboard_copy(&text).is_ok();
            tui.yank_register = text;
            let what = if lines > 1 { format!("{lines} lines") } else { format!("{chars} chars") };
            tui.notice = Some(if copied {
                format!("{what} yanked to clipboard")
            } else {
                format!("{what} yanked (clipboard unavailable)")
            });
        }
        Outcome::Put => {
            if tui.yank_register.is_empty() {
                tui.notice = Some("nothing yanked yet".to_string());
            } else {
                let text = tui.yank_register.clone();
                tui.input_area.buffer.insert_str(&text);
                tui.notice = Some("pasted into prompt".to_string());
            }
        }
        Outcome::Exit => leave_chat_buffer(tui, TuiMode::Normal),
        Outcome::Insert => leave_chat_buffer(tui, TuiMode::Insert),
        Outcome::Command => leave_chat_buffer(tui, TuiMode::Command),
        Outcome::Search => {
            tui.input_area.search_buffer = Some(String::new());
            tui.current_view = View::Search;
        }
        Outcome::ActionMenu => {
            tui.current_view = View::ActionMenu;
        }
    }
    Some(Ok(false))
}

fn leave_chat_buffer(tui: &mut Tui, mode: TuiMode) {
    tui.chat_area.exit_buffer();
    tui.input_area.set_input_mode(mode);
}

/// `Ctrl-v` from Normal mode opens the chat directly in block selection.
pub(crate) fn handle_block_visual_entry(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if tui.input_area.input_mode() != TuiMode::Normal
        || tui.current_view != View::Normal
        || key.modifiers != event::KeyModifiers::CONTROL
        || key.code != event::KeyCode::Char('v')
    {
        return None;
    }
    tui.input_area.set_input_mode(TuiMode::Visual);
    tui.chat_area.enter_buffer(Some(VisualKind::Block));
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
            tui.toggle_window(PaneKind::Actions, ActionsPane::default);
        }
        _ => return None,
    }
    Some(Ok(false))
}

pub(crate) fn handle_error_state_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    // While navigating the chat, `d`/`Esc` belong to the navigation engine.
    if !matches!(tui.header.data.status, CallStatus::Error(_))
        || tui.input_area.input_mode() == TuiMode::Visual
    {
        return None;
    }
    match key.code {
        event::KeyCode::Char('d') => {
            if let CallStatus::Error(ref err_msg) = tui.header.data.status {
                let text = err_msg.clone();
                tui.open_window(TextPane::text("Debugging Failed Call", &text));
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

/// Normal mode, no popup: `T` opens the activity window, `C` the changes
/// window (inside them the same key closes them). Uppercase letters may
/// arrive with SHIFT set, so only Ctrl/Alt disqualify the key.
pub(crate) fn handle_activity_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    if key.modifiers.intersects(event::KeyModifiers::CONTROL | event::KeyModifiers::ALT)
        || tui.current_view != View::Normal
        || tui.input_area.input_mode() != TuiMode::Normal
    {
        return None;
    }
    match key.code {
        event::KeyCode::Char('T') => tui.open_window(ActivityPane::default()),
        event::KeyCode::Char('C') => tui.toggle_window(PaneKind::Changes, ChangesPane::default),
        _ => return None,
    }
    Some(Ok(false))
}
