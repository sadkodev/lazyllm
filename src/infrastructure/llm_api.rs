use crate::application::ports::llm_provider::LlmProvider;
use crate::domain::config::{ConfigError, GlobalConfig};
use crate::domain::llm::LlmError;
use crate::domain::model::{Model, ModelProvider};
use crate::infrastructure::llm::provider_factory::{DefaultLlmProviderFactory, LlmProviderFactory};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LlmApiError {
    #[error("Configuration error: {0}")]
    Config(#[from] ConfigError),
    #[error("LLM Provider factory error: {0}")]
    ProviderFactory(#[from] crate::infrastructure::llm::provider_factory::LlmProviderFactoryError),
    #[error("LLM error: {0}")]
    Llm(#[from] LlmError),
    #[error("Model error: {0}")]
    Model(#[from] crate::domain::model::ModelError),
    #[error("Unknown provider type in config: {0}")]
    UnknownProviderType(String),
}

/// Initializes the LLM provider and model based on the global configuration.
pub fn initialize_llm_components(
    global_config: &GlobalConfig,
) -> Result<(Box<dyn LlmProvider + Send + Sync>, Model), LlmApiError> {
    let provider_factory = DefaultLlmProviderFactory::new();
    let default_provider_config = global_config.get_default_provider()?;

    let llm_provider = provider_factory.create_provider(default_provider_config)?;

    let current_model = Model::new(
        &default_provider_config.default_model,
        match default_provider_config.provider_type.as_str() {
            "ollama" => ModelProvider::Ollama,
            "gemini" => ModelProvider::Gemini,
            _ => {
                return Err(LlmApiError::UnknownProviderType(
                    default_provider_config.provider_type.clone(),
                ));
            }
        },
    )?;

    Ok((llm_provider, current_model))
}
