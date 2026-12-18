use std::io;

use crossterm::event;
use crate::components::chat_vim::{Outcome, VisualKind};
use crate::clipboard::clipboard_copy;
use crate::components::chat::ChatMessageType;
use crate::components::header::CallStatus;
use crate::components::{TuiMode, View};
use crate::tui::Tui;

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
    // While navigating the chat, `d`/`Esc` belong to the navigation engine.
    if !matches!(tui.header.data.status, CallStatus::Error(_))
        || tui.input_area.input_mode() == TuiMode::Visual
    {
        return None;
    }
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
    if matches!(key.code, event::KeyCode::Esc | event::KeyCode::Char('q') | event::KeyCode::Char('a')) {
        tui.current_view = View::Normal;
    }
    Some(Ok(false))
}

/// `T` (Normal mode) toggles the activity panel; inside it j/k scroll the
/// timeline and Esc / q / T close it.
pub(crate) fn handle_activity_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    let is_t = key.code == event::KeyCode::Char('T')
        && !key.modifiers.intersects(event::KeyModifiers::CONTROL | event::KeyModifiers::ALT);
    if tui.current_view == View::Activity {
        match key.code {
            event::KeyCode::Esc | event::KeyCode::Char('q') => tui.current_view = View::Normal,
            _ if is_t => tui.current_view = View::Normal,
            event::KeyCode::Char('k') | event::KeyCode::Up => tui.activity.scroll_by(1),
            event::KeyCode::Char('j') | event::KeyCode::Down => tui.activity.scroll_by(-1),
            event::KeyCode::PageUp => tui.activity.scroll_by(10),
            event::KeyCode::PageDown => tui.activity.scroll_by(-10),
            event::KeyCode::Char('G') | event::KeyCode::End => tui.activity.scroll = 0,
            _ => {}
        }
        return Some(Ok(false));
    }
    if is_t && tui.current_view == View::Normal && tui.input_area.input_mode() == TuiMode::Normal {
        tui.activity.scroll = 0;
        tui.current_view = View::Activity;
        return Some(Ok(false));
    }
    None
}

/// Handle scroll keys (j/k/↑/↓/PgUp/PgDn/g/G) and Esc for scrollable popup
/// views (Help, Secondary, Shell). Returns Some if the key was consumed.
pub(crate) fn handle_popup_scroll_keys(tui: &mut Tui, key: event::KeyEvent) -> Option<io::Result<bool>> {
    let is_scrollable = matches!(
        tui.current_view,
        View::Help | View::Secondary(_, _) | View::Shell(_) | View::Explanation
    );
    if !is_scrollable { return None; }

    // Esc closes any scrollable popup
    if key.code == event::KeyCode::Esc {
        tui.current_view = View::Normal;
        tui.popup_scroll = 0;
        return Some(Ok(false));
    }

    // Visible rows as measured by the last render of the popup.
    let visible = (tui.popup_rows as usize).max(1);

    // Estimate total lines from the content (best effort)
    let total = match &tui.current_view {
        View::Help => Tui::get_help_text().lines().count(),
        View::Secondary(_, content) | View::Shell(content) => content.lines().count(),
        View::Explanation => tui.explanation_buffer.lines().count(),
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
