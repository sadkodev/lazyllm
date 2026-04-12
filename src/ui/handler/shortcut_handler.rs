use crate::domain::config::ShortcutConfig;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    Quit,
    EnterInsertMode,
    EnterNormalMode,
    SendMessage,
    ClearInput,
    CursorUp,
    CursorDown,
    DeleteChar,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
}

pub struct ShortcutHandler {
    bindings: HashMap<Mode, HashMap<KeyEvent, Action>>,
}

impl ShortcutHandler {
    pub fn new() -> Self {
        let mut handler = Self {
            bindings: HashMap::new(),
        };
        handler.load_default_bindings();
        handler
    }

    pub fn from_config(_config: &ShortcutConfig) -> Self {
        // Now shortcuts are handled dynamically in InputArea
        Self::new()
    }

    pub fn handle_key(&self, mode: &Mode, key: KeyEvent) -> Option<Action> {
        self.bindings.get(mode).and_then(|m| m.get(&key)).cloned()
    }

    pub fn bind_key(&mut self, mode: Mode, key: KeyEvent, action: Action) {
        self.bindings.entry(mode).or_default().insert(key, action);
    }

    fn load_default_bindings(&mut self) {
        self.bind_key(
            Mode::Normal,
            key_event('q', KeyModifiers::NONE),
            Action::Quit,
        );
        self.bind_key(
            Mode::Normal,
            key_event('i', KeyModifiers::NONE),
            Action::EnterInsertMode,
        );
        self.bind_key(Mode::Insert, key_event_esc(), Action::EnterNormalMode);
    }
}

fn key_event(code: char, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(code), modifiers)
}

fn key_event_esc() -> KeyEvent {
    KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
}
