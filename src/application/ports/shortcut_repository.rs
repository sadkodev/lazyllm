use crate::domain::config::{ConfigError, ShortcutConfig};

/// Repository trait for shortcut configuration persistence.
pub trait ShortcutConfigRepository {
    /// Loads the shortcut configuration from the storage medium.
    fn load(&self) -> Result<ShortcutConfig, ConfigError>;

    /// Persists the shortcut configuration to the storage medium.
    fn save(&self, config: &ShortcutConfig) -> Result<(), ConfigError>;
}
