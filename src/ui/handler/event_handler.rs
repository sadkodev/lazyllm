use crate::ui::components::{InputArea, Mode, View};
use crossterm::event::{KeyCode, KeyEvent};

pub struct EventHandler;

impl EventHandler {
    pub fn handle_key_event(
        key: KeyEvent,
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
                    KeyCode::Esc => {
                        *current_view = View::Normal;
                        return false;
                    }
                    KeyCode::Enter => {
                        // We return true to signal the TUI to process the shell content
                        return false; 
                    }
                    _ => {}
                }
                false
            }
        }
    }

    fn handle_normal_view(
        key: KeyEvent,
        input_area: &mut InputArea,
        current_view: &mut View,
    ) -> bool {
        if input_area.mode() == Mode::Normal {
            match key.code {
                KeyCode::Char('q') => return true,
                KeyCode::Char('h') => {
                    *current_view = View::Help;
                    return false;
                }
                KeyCode::Char('v') => {
                    *current_view = View::WithPopup("Info".to_string());
                    return false;
                }
                _ => {}
            }
        }

        false
    }

    fn handle_visual_view(key: KeyEvent, current_view: &mut View) -> bool {
        if key.code == KeyCode::Esc {
            *current_view = View::Normal
        }
        false
    }

    fn handle_help_view(key: KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    fn handle_settings_view(key: KeyEvent, current_view: &mut View) -> bool {
        if key.code == KeyCode::Esc {
            *current_view = View::Normal
        }
        false
    }

    fn handle_popup_view(key: KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    fn handle_session_list_view(key: KeyEvent, current_view: &mut View) -> bool {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => *current_view = View::Normal,
            _ => {}
        }
        false
    }

    /// Actualiza el status bar según el estado actual
    pub fn update_status_hints(input_area: &InputArea, current_view: &View) -> (String, String) {
        let mode_text = match input_area.mode() {
            Mode::Normal => "-- NORMAL --".to_string(),
            Mode::Insert => "-- INSERT --".to_string(),
            Mode::Visual => "-- VISUAL --".to_string(),
            Mode::Command => "-- COMMAND --".to_string(),
            Mode::Watch => "-- WATCH --".to_string(),
        };

        let hint_text = match (current_view, input_area.mode()) {
            (View::Normal, Mode::Normal) => "i: Insert | h: Help | F1: Info | q: Quit".to_string(),
            (View::Normal, Mode::Insert) => "Enter: Send | Esc: Normal".to_string(),
            (View::Normal, Mode::Visual) => "y: Copy | p: Paste | Esc: Normal".to_string(),
            (View::Normal, Mode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Help, _) => "Esc: Back to Normal".to_string(),
            (View::WithPopup(_), _) => "Enter/Esc: Close".to_string(),
            (View::SessionList, _) => {
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string()
            }
            _ => "".to_string(),
        };

        (mode_text, hint_text)
    }
}
