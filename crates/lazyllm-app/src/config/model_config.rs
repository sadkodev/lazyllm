//! Infrastructure adapter for model configuration persistence and loading.
//!
//! This module provides file-based access to model-specific configuration,
//! implementing the `ModelConfigRepository` trait defined in the application layer.

use crate::ports::model_repository::ModelConfigRepository;
use lazyllm_core::config::{ConfigError, ModelConfig};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// File-based implementation of the `ModelConfigRepository` trait.
pub struct FileModelConfigRepository {
    path: PathBuf,
}

impl FileModelConfigRepository {
    /// Creates a new repository with the given model config file path.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl ModelConfigRepository for FileModelConfigRepository {
    /// Loads the model configuration from disk.
    fn load(&self) -> Result<ModelConfig, ConfigError> {
        let content = fs::read_to_string(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        toml::from_str(&content).map_err(|e| ConfigError::Parse(e.to_string()))
    }

    /// Persists the model configuration to disk.
    fn save(&self, config: &ModelConfig) -> Result<(), ConfigError> {
        let toml =
            toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
        let mut file = fs::File::create(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        file.write_all(toml.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))
    }
}
