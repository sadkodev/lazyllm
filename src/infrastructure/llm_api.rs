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

/// Initializes a SECONDARY LLM provider for background tasks (RAG, checkpoints, profile updates).
/// Uses the background provider config if available, otherwise falls back to the default provider.
pub fn initialize_background_llm(
    global_config: &GlobalConfig,
) -> Result<(Box<dyn LlmProvider + Send + Sync>, Model), LlmApiError> {
    let provider_factory = DefaultLlmProviderFactory::new();
    
    let bg = &global_config.background;
    let provider_name = if bg.provider.is_empty() {
        &global_config.default_provider
    } else {
        &bg.provider
    };
    
    let provider_config = global_config.get_provider(provider_name)?;
    let llm_provider = provider_factory.create_provider(provider_config)?;
    
    let model_name = if bg.model.is_empty() {
        &provider_config.default_model
    } else {
        &bg.model
    };
    
    let current_model = Model::new(
        model_name,
        match provider_config.provider_type.as_str() {
            "ollama" => ModelProvider::Ollama,
            "gemini" => ModelProvider::Gemini,
            _ => {
                return Err(LlmApiError::UnknownProviderType(
                    provider_config.provider_type.clone(),
                ));
            }
        },
    )?;
    
    Ok((llm_provider, current_model))
}
