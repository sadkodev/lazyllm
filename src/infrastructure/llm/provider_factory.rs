use crate::application::ports::llm_provider::LlmProvider;
use crate::domain::config::{ConfigError, ProviderConfig};
use crate::infrastructure::llm::gemini::GeminiProvider;
use crate::infrastructure::llm::ollama::OllamaProvider;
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

impl DefaultLlmProviderFactory {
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
            "ollama" => Ok(Box::new(OllamaProvider::new(
                config.base_url.clone(),
                config.default_model.clone(),
                config.timeout,
            ))),
            "gemini" => {
                let api_key = config
                    .api_key
                    .as_ref()
                    .ok_or_else(|| ConfigError::Validation("Gemini API key is required".to_string()))?;
                Ok(Box::new(GeminiProvider::new(
                    api_key.clone(),
                    config.default_model.clone(),
                    config.timeout,
                )))
            }
            _ => Err(LlmProviderFactoryError::UnknownProviderType(
                config.provider_type.clone(),
            )),
        }
    }
}
