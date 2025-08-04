/// Represents a keyboard shortcut (combination of keys).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub keys: Vec<Key>,
    pub action: ShortcutAction,
}

/// Represents a single key (can be extended for modifiers).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Alt(char),
    Esc,
    Enter,
    Tab,
    // Add more keys as needed
}

/// Represents the semantic action triggered by a shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    EnterInsertMode,
    EnterNormalMode,
    EnterCommandMode,
    Quit,
    ShowHelp,
    ClearChat,
    // Add more actions as needed
}

impl Shortcut {
    /// Creates a new shortcut.
    pub fn new(keys: Vec<Key>, action: ShortcutAction) -> Self {
        Self { keys, action }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_create_shortcut() {
        let shortcut = Shortcut::new(vec![Key::Ctrl('k')], ShortcutAction::ClearChat);
        assert_eq!(shortcut.keys, vec![Key::Ctrl('k')]);
        assert_eq!(shortcut.action, ShortcutAction::ClearChat);
    }
}
