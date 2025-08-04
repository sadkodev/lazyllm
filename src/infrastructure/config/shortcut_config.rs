//! Infrastructure adapter for shortcut configuration persistence and loading.
//!
//! This module provides file-based access to shortcut configuration,
//! implementing the `ShortcutConfigRepository` trait defined in the application layer.

use crate::application::ports::shortcut_repository::ShortcutConfigRepository;
use crate::domain::config::{ConfigError, ShortcutConfig};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// File-based implementation of the `ShortcutConfigRepository` trait.
pub struct FileShortcutConfigRepository {
    path: PathBuf,
}

impl FileShortcutConfigRepository {
    /// Creates a new repository with the given shortcut config file path.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl ShortcutConfigRepository for FileShortcutConfigRepository {
    /// Loads the shortcut configuration from disk.
    fn load(&self) -> Result<ShortcutConfig, ConfigError> {
        let content = fs::read_to_string(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        toml::from_str(&content).map_err(|e| ConfigError::Parse(e.to_string()))
    }

    /// Persists the shortcut configuration to disk.
    fn save(&self, config: &ShortcutConfig) -> Result<(), ConfigError> {
        let toml =
            toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
        let mut file = fs::File::create(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        file.write_all(toml.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))
    }
}
