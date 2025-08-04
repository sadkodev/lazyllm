use crate::domain::shortcut::{Key, Shortcut, ShortcutAction};
use std::collections::HashMap;
use thiserror::Error;

/// Errors related to shortcut operations.
#[derive(Debug, Error)]
pub enum ShortcutError {
    #[error("Shortcut already exists: {0:?}")]
    AlreadyExists(Vec<Key>),
    #[error("Shortcut not found: {0:?}")]
    NotFound(Vec<Key>),
}

/// Service for managing keyboard shortcuts.
pub struct ShortcutService {
    shortcuts: HashMap<Vec<Key>, ShortcutAction>,
}

impl ShortcutService {
    /// Creates a new shortcut service with a set of default shortcuts.
    pub fn new(defaults: Vec<Shortcut>) -> Self {
        let mut shortcuts = HashMap::new();
        for shortcut in defaults {
            shortcuts.insert(shortcut.keys.clone(), shortcut.action.clone());
        }
        Self { shortcuts }
    }

    /// Registers a new shortcut.
    ///
    /// # Errors
    /// Returns `ShortcutError::AlreadyExists` if the shortcut is already registered.
    pub fn register_shortcut(&mut self, shortcut: Shortcut) -> Result<(), ShortcutError> {
        if self.shortcuts.contains_key(&shortcut.keys) {
            return Err(ShortcutError::AlreadyExists(shortcut.keys));
        }
        self.shortcuts.insert(shortcut.keys, shortcut.action);
        Ok(())
    }

    /// Removes a shortcut by key sequence.
    ///
    /// # Errors
    /// Returns `ShortcutError::NotFound` if the shortcut does not exist.
    pub fn remove_shortcut(&mut self, keys: &[Key]) -> Result<(), ShortcutError> {
        if self.shortcuts.remove(keys).is_none() {
            return Err(ShortcutError::NotFound(keys.to_vec()));
        }
        Ok(())
    }

    /// Gets the action associated with a key sequence, if any.
    pub fn get_action(&self, keys: &[Key]) -> Option<&ShortcutAction> {
        self.shortcuts.get(keys)
    }

    /// Returns all registered shortcuts.
    pub fn all_shortcuts(&self) -> Vec<Shortcut> {
        self.shortcuts
            .iter()
            .map(|(keys, action)| Shortcut {
                keys: keys.clone(),
                action: action.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::shortcut::Key;

    #[test]
    fn should_register_and_get_shortcut() {
        let mut service = ShortcutService::new(vec![]);
        let shortcut = Shortcut::new(vec![Key::Char('i')], ShortcutAction::EnterInsertMode);
        service.register_shortcut(shortcut.clone()).unwrap();
        assert_eq!(
            service.get_action(&[Key::Char('i')]),
            Some(&ShortcutAction::EnterInsertMode)
        );
    }

    #[test]
    fn should_not_register_duplicate_shortcut() {
        let mut service = ShortcutService::new(vec![]);
        let shortcut = Shortcut::new(vec![Key::Char('q')], ShortcutAction::Quit);
        service.register_shortcut(shortcut.clone()).unwrap();
        let result = service.register_shortcut(shortcut);
        assert!(matches!(result, Err(ShortcutError::AlreadyExists(_))));
    }

    #[test]
    fn should_remove_shortcut() {
        let mut service = ShortcutService::new(vec![]);
        let shortcut = Shortcut::new(vec![Key::Char('h')], ShortcutAction::ShowHelp);
        service.register_shortcut(shortcut.clone()).unwrap();
        service.remove_shortcut(&[Key::Char('h')]).unwrap();
        assert!(service.get_action(&[Key::Char('h')]).is_none());
    }
}
