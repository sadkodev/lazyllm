use crate::domain::config::ShortcutMode;
use crate::domain::shortcut::ShortcutAction;
use crate::ui::components::{InputArea, Mode, View};

pub struct EventHandler;

impl EventHandler {
    pub fn handle_key_event(
        key: crossterm::event::KeyEvent,
        input_area: &mut InputArea,
        current_view: &mut View,
    ) -> bool {
        match current_view {
            View::Normal => Self::handle_normal_view(key, input_area, current_view),
            View::Help => Self::handle_help_view(key, current_view),
            View::Settings => Self::handle_settings_view(key, current_view),
            View::WithPopup(_) => Self::handle_popup_view(key, current_view),
            View::Visual => Self::handle_visual_view(key, current_view),
            View::Secondary(_, _) => Self::handle_popup_view(key, current_view),
            View::SessionList => Self::handle_session_list_view(key, current_view),
            View::Watch => Self::handle_session_list_view(key, current_view),
            View::Shell(_) => {
                match key.code {
                    crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                        return false;
                    }
                    crossterm::event::KeyCode::Enter => {
                        return false;
                    }
                    _ => {}
                }
                false
            }
            View::ConfirmAction(_) => {
                match key.code {
                    crossterm::event::KeyCode::Char('y') => {
                        *current_view = View::Normal;
                        return true;
                    }
                    crossterm::event::KeyCode::Char('n') | crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                        return false;
                    }
                    _ => false,
                }
            }
            View::ShortcutEditor => {
                match key.code {
                    crossterm::event::KeyCode::Esc => {
                        *current_view = View::Normal;
                    }
                    _ => {}
                }
                false
            }
        }
    }

    fn handle_normal_view(
        key: crossterm::event::KeyEvent,
        input_area: &mut InputArea,
        current_view: &mut View,
    ) -> bool {
        if input_area.mode() == Mode::Normal {
            let smode = ShortcutMode::Normal;
            if let Some(action) = input_area.shortcut_engine.resolve(&key, smode) {
                match action {
                    ShortcutAction::Quit => return true,
                    _ => {}
                }
            }
        }
        false
    }

    fn handle_visual_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> bool {
        if key.code == crossterm::event::KeyCode::Esc {
            *current_view = View::Normal
        }
        false
    }

    fn handle_help_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    fn handle_settings_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> bool {
        if key.code == crossterm::event::KeyCode::Esc {
            *current_view = View::Normal
        }
        false
    }

    fn handle_popup_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Enter => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    fn handle_session_list_view(key: crossterm::event::KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    pub fn update_status_hints(input_area: &InputArea, current_view: &View) -> (String, String) {
        let mode_text = match input_area.mode() {
            Mode::Normal => "-- NORMAL --".to_string(),
            Mode::Insert => "-- INSERT --".to_string(),
            Mode::Visual => "-- VISUAL --".to_string(),
            Mode::Command => "-- COMMAND --".to_string(),
            Mode::Watch => "-- WATCH --".to_string(),
        };

        let hint_text = match (current_view, input_area.mode()) {
            (View::Normal, Mode::Normal) => {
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
            (View::Normal, Mode::Insert) => {
                let cfg = &input_area.shortcut_engine.config();
                format!(
                    "{}: Send | {}: NewLine | {}: Normal",
                    cfg.insert.send_message,
                    cfg.insert.new_line,
                    cfg.insert.enter_normal
                )
            }
            (View::Normal, Mode::Visual) => {
                let cfg = &input_area.shortcut_engine.config();
                format!(
                    "y: Copy | {}: Normal | {}: Search",
                    cfg.visual.enter_normal,
                    cfg.visual.open_search
                )
            }
            (View::Normal, Mode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Help, _) => "Esc: Back to Normal".to_string(),
            (View::WithPopup(_), _) => "Enter/Esc: Close".to_string(),
            (View::SessionList, _) => {
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string()
            }
            (View::ShortcutEditor, _) => "Tab: Switch Mode | Enter: Rebind | Esc: Close".to_string(),
            _ => "".to_string(),
        };

        (mode_text, hint_text)
    }
}
