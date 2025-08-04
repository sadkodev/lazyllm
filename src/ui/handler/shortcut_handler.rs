use crate::domain::config::ShortcutConfig;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

/// Represents an application action that can be triggered by shortcuts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    /// Exit the application
    Quit,
    /// Switch to Insert mode
    EnterInsertMode,
    /// Switch to Normal mode
    EnterNormalMode,
    /// Send the current message
    SendMessage,
    /// Clear the input buffer
    ClearInput,
    /// Move cursor up
    CursorUp,
    /// Move cursor down
    CursorDown,
    /// Delete character
    DeleteChar,
    /// Insert character
    InsertChar(char),
    /// Custom action with string identifier
    Custom(String),
}

/// Current input mode for modal editing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
}

/// Handles keyboard shortcuts and mode-specific keybindings.
pub struct ShortcutHandler {
    /// Keybindings for each mode
    bindings: HashMap<Mode, HashMap<KeyEvent, Action>>,
}

impl ShortcutHandler {
    /// Creates a new shortcut handler with default Vim-style bindings.
    pub fn new() -> Self {
        let mut handler = Self {
            bindings: HashMap::new(),
        };
        handler.load_default_bindings();
        handler
    }

    /// Creates a shortcut handler from configuration.
    pub fn from_config(config: &ShortcutConfig) -> Self {
        let mut handler = Self::new();
        handler.load_from_config(config);
        handler
    }

    /// Maps a key event to an action for the given mode.
    pub fn handle_key(&self, mode: &Mode, key: KeyEvent) -> Option<Action> {
        self.bindings
            .get(mode)
            .and_then(|mode_bindings| mode_bindings.get(&key))
            .cloned()
    }

    /// Adds or updates a keybinding for a specific mode.
    pub fn bind_key(&mut self, mode: Mode, key: KeyEvent, action: Action) {
        self.bindings.entry(mode).or_default().insert(key, action);
    }

    /// Loads default Vim-style keybindings.
    fn load_default_bindings(&mut self) {
        // Normal mode bindings
        let normal_bindings = vec![
            (key_event('q', KeyModifiers::NONE), Action::Quit),
            (key_event('i', KeyModifiers::NONE), Action::EnterInsertMode),
            (key_event('j', KeyModifiers::NONE), Action::CursorDown),
            (key_event('k', KeyModifiers::NONE), Action::CursorUp),
            (key_event('x', KeyModifiers::NONE), Action::DeleteChar),
            (key_event_ctrl('c'), Action::ClearInput),
        ];

        for (key, action) in normal_bindings {
            self.bind_key(Mode::Normal, key, action);
        }

        // Insert mode bindings
        let insert_bindings = vec![
            (key_event_esc(), Action::EnterNormalMode),
            (key_event_ctrl('c'), Action::EnterNormalMode),
            (key_event_enter(), Action::SendMessage),
        ];

        for (key, action) in insert_bindings {
            self.bind_key(Mode::Insert, key, action);
        }
    }

    /// Loads keybindings from configuration.
    fn load_from_config(&mut self, config: &ShortcutConfig) {
        // Parse config.shortcuts HashMap and update bindings
        // Implementation depends on your config format
        for (action_name, key_sequence) in &config.shortcuts {
            if let (Some(action), Some(key)) = (
                self.parse_action(action_name),
                self.parse_key_sequence(key_sequence),
            ) {
                // Default to Normal mode, extend for mode-specific config
                self.bind_key(Mode::Normal, key, action);
            }
        }
    }

    /// Parses an action name into an Action enum.
    fn parse_action(&self, action_name: &str) -> Option<Action> {
        match action_name {
            "quit" => Some(Action::Quit),
            "enter_insert_mode" => Some(Action::EnterInsertMode),
            "enter_normal_mode" => Some(Action::EnterNormalMode),
            "send_message" => Some(Action::SendMessage),
            "clear_input" => Some(Action::ClearInput),
            "cursor_up" => Some(Action::CursorUp),
            "cursor_down" => Some(Action::CursorDown),
            "delete_char" => Some(Action::DeleteChar),
            _ => Some(Action::Custom(action_name.to_string())),
        }
    }

    /// Parses a key sequence string into a KeyEvent.
    fn parse_key_sequence(&self, key_sequence: &str) -> Option<KeyEvent> {
        // Simple parser for common key sequences
        match key_sequence {
            "Escape" | "Esc" => Some(key_event_esc()),
            "Enter" => Some(key_event_enter()),
            "Ctrl+c" => Some(key_event_ctrl('c')),
            s if s.len() == 1 => {
                let ch = s.chars().next()?;
                Some(key_event(ch, KeyModifiers::NONE))
            }
            _ => None, // Extend for more complex sequences
        }
    }
}

impl Default for ShortcutHandler {
    fn default() -> Self {
        Self::new()
    }
}

/// Helper function to create a KeyEvent.
fn key_event(code: char, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(code), modifiers)
}

/// Helper function to create a Ctrl+key KeyEvent.
fn key_event_ctrl(code: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(code), KeyModifiers::CONTROL)
}

/// Helper function to create an Escape KeyEvent.
fn key_event_esc() -> KeyEvent {
    KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
}

/// Helper function to create an Enter KeyEvent.
fn key_event_enter() -> KeyEvent {
    KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_handle_normal_mode_quit() {
        let handler = ShortcutHandler::new();
        let key = key_event('q', KeyModifiers::NONE);
        let action = handler.handle_key(&Mode::Normal, key);
        assert_eq!(action, Some(Action::Quit));
    }

    #[test]
    fn should_handle_insert_mode_escape() {
        let handler = ShortcutHandler::new();
        let key = key_event_esc();
        let action = handler.handle_key(&Mode::Insert, key);
        assert_eq!(action, Some(Action::EnterNormalMode));
    }

    #[test]
    fn should_return_none_for_unmapped_key() {
        let handler = ShortcutHandler::new();
        let key = key_event('z', KeyModifiers::NONE);
        let action = handler.handle_key(&Mode::Normal, key);
        assert_eq!(action, None);
    }
}
