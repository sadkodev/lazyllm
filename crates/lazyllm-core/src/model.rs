use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum ModelError {
    #[error("Model name cannot be empty")]
    EmptyName,
    #[error("Invalid temperature value: {0}. Must be between 0.0 and 2.0")]
    InvalidTemperature(f32),
    #[error("Invalid max tokens value: {0}. Must be greater than 0")]
    InvalidMaxTokens(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum ModelProvider {
    Ollama,
    OpenAI,
    Gemini,
}

impl std::fmt::Display for ModelProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Ollama => "Ollama",
            Self::OpenAI => "OpenAI",
            Self::Gemini => "Gemini",
        };
        write!(f, "{s}")
    }
}

impl std::str::FromStr for ModelProvider {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "ollama" => Ok(Self::Ollama),
            "openai" => Ok(Self::OpenAI),
            "gemini" => Ok(Self::Gemini),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub name: String,
    pub provider: ModelProvider,
    pub temperature: f32,
    pub max_tokens: Option<u32>,
}

impl Model {
    #[must_use]
    pub fn default_model() -> Self {
        Self {
            name: "qwen3:latest".to_string(),
            provider: ModelProvider::Ollama,
            temperature: 0.7,
            max_tokens: None,
        }
    }

    pub fn new(name: impl Into<String>, provider: ModelProvider) -> Result<Self, ModelError> {
        let name: String = name.into();
        if name.trim().is_empty() {
            return Err(ModelError::EmptyName);
        }
        Ok(Self {
            name,
            provider,
            temperature: 0.7,
            max_tokens: None,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
    #[must_use]
    pub fn provider(&self) -> &ModelProvider {
        &self.provider
    }
    #[must_use]
    pub fn temperature(&self) -> f32 {
        self.temperature
    }
    #[must_use]
    pub fn max_tokens(&self) -> Option<u32> {
        self.max_tokens
    }
}
