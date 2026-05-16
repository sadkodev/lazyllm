use crate::domain::config::ShortcutMode;
use crate::domain::shortcut::ShortcutAction;
use crate::ui::components::{InputArea, TuiMode, View};
use crate::ui::event::PermissionResponse;

pub struct EventHandler;

pub struct KeyResult {
    pub should_quit: bool,
    pub permission: Option<PermissionResponse>,
}

impl EventHandler {
    pub fn handle_key_event(
        key: crossterm::event::KeyEvent,
        input_area: &mut InputArea,
        current_view: &mut View,
    ) -> KeyResult {
        match current_view {
            View::Normal => Self::handle_normal_view(key, input_area, current_view),
            View::Help => Self::handle_help_view(key, current_view),
            View::Settings => Self::handle_settings_view(key, current_view),
            View::WithPopup(_) => Self::handle_popup_view(key, current_view),
            View::Secondary(_, _) => Self::handle_popup_view(key, current_view),
            View::SessionList => Self::handle_session_list_view(key, current_view),
            View::Watch => Self::handle_session_list_view(key, current_view),
            View::Shell(_) => {
                match key.code {
                    crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                    }
                    crossterm::event::KeyCode::Enter => {}
                    _ => {}
                }
                KeyResult { should_quit: false, permission: None }
            }
            View::ConfirmAction(_) => {
                match key.code {
                    crossterm::event::KeyCode::Char('y') => {
                        *current_view = View::Normal;
                    }
                    crossterm::event::KeyCode::Char('n') | crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                    }
                    _ => {}
                }
                KeyResult { should_quit: false, permission: None }
            }
            View::PermissionPrompt => {
                let response = match key.code {
                    crossterm::event::KeyCode::Char('y') => {
                        *current_view = View::Normal;
                        Some(PermissionResponse { allowed: true, remember: false })
                    }
                    crossterm::event::KeyCode::Char('a') => {
                        *current_view = View::Normal;
                        Some(PermissionResponse { allowed: true, remember: true })
                    }
                    crossterm::event::KeyCode::Char('n') => {
                        *current_view = View::Normal;
                        Some(PermissionResponse { allowed: false, remember: true })
                    }
                    crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                        Some(PermissionResponse { allowed: false, remember: false })
                    }
                    _ => None,
                };
                KeyResult { should_quit: false, permission: response }
            }
            View::ShortcutEditor => {
                match key.code {
                    crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                    }
                    _ => {}
                }
                KeyResult { should_quit: false, permission: None }
            }
        }
    }

    fn handle_normal_view(
        key: crossterm::event::KeyEvent,
        input_area: &mut InputArea,
        current_view: &mut View,
    ) -> KeyResult {
        if input_area.input_mode() == TuiMode::Normal {
            let smode = ShortcutMode::Normal;
            if let Some(action) = input_area.shortcut_engine.resolve(&key, smode) {
                if action == ShortcutAction::Quit {
                    return KeyResult { should_quit: true, permission: None };
                }
            }
        }
        KeyResult { should_quit: false, permission: None }
    }

    fn handle_help_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> KeyResult {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        KeyResult { should_quit: false, permission: None }
    }

    fn handle_settings_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> KeyResult {
        if key.code == crossterm::event::KeyCode::Esc {
            *current_view = View::Normal
        }
        KeyResult { should_quit: false, permission: None }
    }

    fn handle_popup_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> KeyResult {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Enter => *current_view = View::Normal,
            _ => {}
        }
        KeyResult { should_quit: false, permission: None }
    }

    fn handle_session_list_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> KeyResult {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        KeyResult { should_quit: false, permission: None }
    }

    pub fn update_status_hints(input_area: &InputArea, current_view: &View) -> (String, String) {
        let mode_text = match input_area.input_mode() {
            TuiMode::Normal => "-- NORMAL --".to_string(),
            TuiMode::Insert => "-- INSERT --".to_string(),
            TuiMode::Visual => "-- VISUAL --".to_string(),
            TuiMode::Command => "-- COMMAND --".to_string(),
            TuiMode::Watch => "-- WATCH --".to_string(),
        };

        let hint_text = match (current_view, input_area.input_mode()) {
            (View::Normal, TuiMode::Normal) => {
                let cfg = &input_area.shortcut_engine.config();
                format!(
                    "{}: Insert | {}: Help | {}: Quit | {}: Models | {}+k: Shortcuts",
                    cfg.normal.enter_insert,
                    cfg.normal.show_help,
                    cfg.normal.quit,
                    cfg.normal.open_model_picker,
                    if cfg.normal.open_shortcut_editor.starts_with("Ctrl+") { "Ctrl" } else { "" }
                )
            }
            (View::Normal, TuiMode::Insert) => {
                let cfg = &input_area.shortcut_engine.config();
                format!(
                    "{}: Send | {}: NewLine | {}: Normal",
                    cfg.insert.send_message,
                    cfg.insert.new_line,
                    cfg.insert.enter_normal
                )
            }
            (View::Normal, TuiMode::Visual) => {
                let cfg = &input_area.shortcut_engine.config();
                format!(
                    "y: Copy | {}: Normal | {}: Search",
                    cfg.visual.enter_normal,
                    cfg.visual.open_search
                )
            }
            (View::Normal, TuiMode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Help, _) => "Esc: Back to Normal".to_string(),
            (View::WithPopup(_), _) => "Enter/Esc: Close".to_string(),
            (View::PermissionPrompt, _) => "[y] Allow once | [a] Always allow | [n] Never | [Esc] Deny once".to_string(),
            (View::SessionList, _) => {
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string()
            }
            (View::ShortcutEditor, _) => "Tab: Switch Mode | Enter: Rebind | Esc: Close".to_string(),
            _ => "".to_string(),
        };

        (mode_text, hint_text)
    }
}
