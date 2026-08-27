use crate::provider::LlmProvider;
use lazyllm_core::config::{ConfigError, ProviderConfig};
use crate::gemini::GeminiProvider;
use crate::ollama::OllamaProvider;
use async_trait::async_trait;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LlmProviderFactoryError {
    #[error("Unknown LLM provider type: {0}")]
    UnknownProviderType(String),
    #[error("Configuration error: {0}")]
    Config(#[from] ConfigError),
}

/// A trait for creating LLM providers based on configuration.
#[async_trait]
pub trait LlmProviderFactory: Send + Sync {
    /// Creates an LLM provider instance based on the given provider configuration.
    ///
    /// # Arguments
    /// * `config` - The configuration for the LLM provider to create.
    ///
    /// # Returns
    /// A boxed trait object for the created `LlmProvider`.
    ///
    /// # Errors
    /// Returns `LlmProviderFactoryError` if the provider type is unknown or configuration is invalid.
    fn create_provider(
        &self,
        config: &ProviderConfig,
    ) -> Result<Box<dyn LlmProvider + Send + Sync>, LlmProviderFactoryError>;
}

/// Concrete implementation of `LlmProviderFactory`.
pub struct DefaultLlmProviderFactory;

impl Default for DefaultLlmProviderFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultLlmProviderFactory {
    #[must_use]
    pub fn new() -> Self {
        DefaultLlmProviderFactory {}
    }
}

impl LlmProviderFactory for DefaultLlmProviderFactory {
    fn create_provider(
        &self,
        config: &ProviderConfig,
    ) -> Result<Box<dyn LlmProvider + Send + Sync>, LlmProviderFactoryError> {
        match config.provider_type.as_str() {
            "ollama" => Ok(Box::new(OllamaProvider::new_with_timeout(
                config.base_url.clone(),
                config.default_model.clone(),
                config.timeout,
            ))),
            "gemini" => {
                let api_key = config.api_key.as_ref().ok_or_else(|| {
                    ConfigError::Validation("Gemini API key is required".to_string())
                })?;
                Ok(Box::new(GeminiProvider::new(
                    api_key.clone(),
                    config.default_model.clone(),
                )))
            }
            _ => Err(LlmProviderFactoryError::UnknownProviderType(
                config.provider_type.clone(),
            )),
        }
    }
}
