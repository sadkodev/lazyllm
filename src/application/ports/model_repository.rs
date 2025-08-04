use crate::domain::config::{ConfigError, ModelConfig};

/// Repository trait for model configuration persistence.
///
/// This port allows the application layer to interact with model configuration
/// storage without depending on specific implementation details.
pub trait ModelConfigRepository {
    /// Loads the model configuration from the storage medium.
    ///
    /// # Errors
    /// Returns `ConfigError::NotFound` if no configuration exists.
    /// Returns `ConfigError::Parse` if the configuration format is invalid.
    /// Returns `ConfigError::Io` for storage access issues.
    fn load(&self) -> Result<ModelConfig, ConfigError>;

    /// Persists the model configuration to the storage medium.
    ///
    /// # Arguments
    /// * `config` - The model configuration to save
    ///
    /// # Errors
    /// Returns `ConfigError::Serialize` if the configuration cannot be serialized.
    /// Returns `ConfigError::Io` for storage write issues.
    fn save(&self, config: &ModelConfig) -> Result<(), ConfigError>;
}
