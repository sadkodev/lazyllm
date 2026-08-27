use lazyllm_core::config::{ShortcutConfig, ShortcutMode};
use lazyllm_core::shortcut::{ShortcutAction, key_event_matches_shortcut, key_event_to_string, parse_shortcut};
use crossterm::event::{KeyCode, KeyEvent};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ShortcutError {
    #[error("Invalid shortcut binding: {0}")]
    InvalidBinding(String),
    #[error("Action '{0:?}' is not available in mode {1:?}")]
    ActionNotAvailable(ShortcutAction, ShortcutMode),
    #[error("Conflict: binding '{0}' is already used for '{1:?}'")]
    Conflict(String, ShortcutAction),
}

pub struct ShortcutEngine {
    config: ShortcutConfig,
}

impl ShortcutEngine {
    #[must_use]
    pub fn new(config: ShortcutConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn config(&self) -> &ShortcutConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut ShortcutConfig {
        &mut self.config
    }

    pub fn update_config(&mut self, config: ShortcutConfig) {
        self.config = config;
    }

    #[must_use]
    pub fn resolve(&self, key: &KeyEvent, mode: ShortcutMode) -> Option<ShortcutAction> {
        let actions = ShortcutAction::all_for_mode(mode);
        for action in actions {
            if let Some(binding) = self.config.get_binding(mode, &action)
                && key_event_matches_shortcut(key, &binding) {
                    return Some(action);
                }
        }
        None
    }

    pub fn rebind(
        &mut self,
        mode: ShortcutMode,
        action: ShortcutAction,
        new_binding: String,
    ) -> Result<(), ShortcutError> {
        parse_shortcut(&new_binding)
            .map_err(ShortcutError::InvalidBinding)?;

        if !action.available_in_mode(mode) {
            return Err(ShortcutError::ActionNotAvailable(action, mode));
        }

        if let Some(conflict) = self.find_conflict(mode, &new_binding)
            && conflict != action {
                return Err(ShortcutError::Conflict(new_binding, conflict));
            }

        self.config.set_binding(mode, &action, new_binding);
        Ok(())
    }

    fn find_conflict(&self, mode: ShortcutMode, binding: &str) -> Option<ShortcutAction> {
        let actions = ShortcutAction::all_for_mode(mode);
        for action in actions {
            if let Some(existing) = self.config.get_binding(mode, &action)
                && existing == binding {
                    return Some(action);
                }
        }
        None
    }

    #[must_use]
    pub fn get_binding(&self, mode: ShortcutMode, action: &ShortcutAction) -> Option<String> {
        self.config.get_binding(mode, action)
    }

    #[must_use]
    pub fn all_bindings_for_mode(&self, mode: ShortcutMode) -> Vec<(ShortcutAction, String)> {
        ShortcutAction::all_for_mode(mode)
            .iter()
            .filter_map(|action| {
                self.config
                    .get_binding(mode, action)
                    .map(|b| (*action, b))
            })
            .collect()
    }

    #[must_use]
    pub fn format_binding(&self, mode: ShortcutMode, action: &ShortcutAction) -> String {
        self.config
            .get_binding(mode, action)
            .unwrap_or_else(|| "—".to_string())
    }
}

#[must_use]
pub fn try_capture_shortcut(key: &KeyEvent) -> Option<String> {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.is_empty() || c.is_alphabetic() => {
            Some(key_event_to_string(key))
        }
        KeyCode::Enter
        | KeyCode::Esc
        | KeyCode::Tab
        | KeyCode::Backspace
        | KeyCode::Up
        | KeyCode::Down
        | KeyCode::Left
        | KeyCode::Right
        | KeyCode::PageUp
        | KeyCode::PageDown
        | KeyCode::Home
        | KeyCode::End => Some(key_event_to_string(key)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn default_engine() -> ShortcutEngine {
        ShortcutEngine::new(ShortcutConfig::default())
    }

    #[test]
    fn resolve_quit_in_normal() {
        let engine = default_engine();
        let key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let result = engine.resolve(&key, ShortcutMode::Normal);
        assert_eq!(result, Some(ShortcutAction::Quit));
    }

    #[test]
    fn resolve_insert_mode_key() {
        let engine = default_engine();
        let key = KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE);
        let result = engine.resolve(&key, ShortcutMode::Normal);
        assert_eq!(result, Some(ShortcutAction::EnterInsert));
    }

    #[test]
    fn resolve_esc_in_insert() {
        let engine = default_engine();
        let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let result = engine.resolve(&key, ShortcutMode::Insert);
        assert_eq!(result, Some(ShortcutAction::EnterNormal));
    }

    #[test]
    fn no_action_for_unbound_key() {
        let engine = default_engine();
        let key = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
        let result = engine.resolve(&key, ShortcutMode::Normal);
        assert_eq!(result, None);
    }

    #[test]
    fn rebind_changes_action() {
        let mut engine = default_engine();
        engine.rebind(ShortcutMode::Normal, ShortcutAction::Quit, "x".to_string()).unwrap();
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(engine.resolve(&key, ShortcutMode::Normal), Some(ShortcutAction::Quit));
    }

    #[test]
    fn rebind_conflict_detected() {
        let mut engine = default_engine();
        let result = engine.rebind(ShortcutMode::Normal, ShortcutAction::Quit, "i".to_string());
        assert!(matches!(result, Err(ShortcutError::Conflict(_, _))));
    }

    #[test]
    fn rebind_invalid_binding() {
        let mut engine = default_engine();
        let result = engine.rebind(ShortcutMode::Normal, ShortcutAction::Quit, "BadKey".to_string());
        assert!(matches!(result, Err(ShortcutError::InvalidBinding(_))));
    }
}
