use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::domain::model::ModelProvider;

/// Global application configuration.
///
/// Contains all user preferences, model settings, and application behavior
/// configuration. This is the single source of truth for app settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GlobalConfig {
    /// LLM provider configurations
    pub providers: HashMap<String, ProviderConfig>,
    /// Default provider to use when none specified
    pub default_provider: String,
    /// UI and interaction preferences
    pub ui: UiConfig,
    /// Chat behavior settings
    pub chat: ChatConfig,
}

/// Model configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelConfig {
    /// Model name
    pub name: String,
    /// Model provider
    pub provider: ModelProvider,
    /// Model max tokens
    pub max_tokens: u32,
}

/// Shortcut configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ShortcutConfig {
    pub shortcuts: HashMap<String, String>,
}

/// Configuration for an LLM provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderConfig {
    /// Provider type (ollama, openai, etc.)
    pub provider_type: String,
    /// Base URL for API requests
    pub base_url: String,
    /// API key (optional)
    pub api_key: Option<String>,
    /// Default model to use
    pub default_model: String,
    /// Available models for this provider
    pub models: Vec<String>,
    /// Request timeout in seconds
    pub timeout: u64,
}

/// UI and interaction preferences.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiConfig {
    /// Theme preference (dark, light, auto)
    pub theme: String,
    /// Enable Vim-style keybindings
    pub vim_mode: bool,
    /// Show line numbers in chat
    pub show_line_numbers: bool,
    /// Maximum chat history to display
    pub max_history_display: usize,
}

/// Chat behavior configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatConfig {
    /// Maximum tokens per request
    pub max_tokens: u32,
    /// Temperature for response generation
    pub temperature: f32,
    /// System prompt to use by default
    pub system_prompt: Option<String>,
    /// Auto-save chat history
    pub auto_save: bool,
}

/// Configuration-related errors.
#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Configuration file not found")]
    NotFound,

    #[error("Failed to parse configuration: {0}")]
    Parse(String),

    #[error("Failed to serialize configuration: {0}")]
    Serialize(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("Invalid configuration: {0}")]
    Validation(String),

    #[error("Provider '{0}' not found")]
    ProviderNotFound(String),
}
impl Default for GlobalConfig {
    fn default() -> Self {
        let mut providers = HashMap::new();
        providers.insert(
            "ollama".to_string(),
            ProviderConfig {
                provider_type: "ollama".to_string(),
                base_url: "http://localhost:11434".to_string(),
                api_key: None,
                default_model: "qwen3:latest".to_string(),
                models: vec!["qwen3:latest".to_string(), "codellama".to_string()],
                timeout: 30,
            },
        );
        Self {
            providers,
            default_provider: "ollama".to_string(),
            ui: UiConfig {
                theme: "dark".to_string(),
                vim_mode: true,
                show_line_numbers: true,
                max_history_display: 100,
            },
            chat: ChatConfig {
                max_tokens: 2048,
                temperature: 0.7,
                system_prompt: None,
                auto_save: true,
            },
        }
    }
}

impl GlobalConfig {
    /// # Errors
    /// Returns `ConfigError::Validation` if the configuration is invalid.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.providers.contains_key(&self.default_provider) {
            return Err(ConfigError::ProviderNotFound(self.default_provider.clone()));
        }

        if self.chat.temperature < 0.0 || self.chat.temperature > 2.0 {
            return Err(ConfigError::Validation(
                "Temperature must be between 0.0 and 2.0".to_string(),
            ));
        }

        if self.chat.max_tokens == 0 {
            return Err(ConfigError::Validation(
                "Max tokens must be greater than 0".to_string(),
            ));
        }

        Ok(())
    }

    /// Gets the configuration for the specified provider.
    ///
    /// # Errors
    /// Returns `ConfigError::ProviderNotFound` if the provider doesn't exist.
    pub fn get_provider(&self, name: &str) -> Result<&ProviderConfig, ConfigError> {
        self.providers
            .get(name)
            .ok_or_else(|| ConfigError::ProviderNotFound(name.to_string()))
    }

    /// Gets the default provider configuration.
    pub fn get_default_provider(&self) -> Result<&ProviderConfig, ConfigError> {
        self.get_provider(&self.default_provider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_create_valid_default_config() {
        let config = GlobalConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.default_provider, "ollama");
    }

    #[test]
    fn should_reject_invalid_temperature() {
        let mut config = GlobalConfig::default();
        config.chat.temperature = 3.0;
        assert!(config.validate().is_err());
    }

    #[test]
    fn should_find_default_provider() {
        let config = GlobalConfig::default();
        let provider = config.get_default_provider().unwrap();
        assert_eq!(provider.provider_type, "ollama");
    }
}
