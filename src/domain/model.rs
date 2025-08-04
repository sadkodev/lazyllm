use thiserror::Error;

/// Errors related to model operations.
#[derive(Debug, Error, PartialEq)]
pub enum ModelError {
    #[error("Model name cannot be empty")]
    EmptyName,
    #[error("Invalid temperature value: {0}. Must be between 0.0 and 2.0")]
    InvalidTemperature(f32),
    #[error("Invalid max tokens value: {0}. Must be greater than 0")]
    InvalidMaxTokens(u32),
}

/// Represents the provider/backend for the LLM.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModelProvider {
    Ollama,
    OpenAI,
    Gemini,
}

/// Represents an LLM model configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    name: String,
    provider: ModelProvider,
    temperature: f32,
    max_tokens: Option<u32>,
}

impl Model {
    pub fn default_model() -> Self {
        Self {
            name: "qwen3:latest".to_string(),
            provider: ModelProvider::Ollama,
            temperature: 0.7,
            max_tokens: None,
        }
    }
    /// Creates a new model with default parameters.
    ///
    /// # Errors
    /// Returns `ModelError::EmptyName` if the name is empty.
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

    /// Returns the model name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the model provider.
    pub fn provider(&self) -> &ModelProvider {
        &self.provider
    }

    /// Returns the temperature setting.
    pub fn temperature(&self) -> f32 {
        self.temperature
    }

    /// Sets the temperature for response randomness.
    ///
    /// # Errors
    /// Returns `ModelError::InvalidTemperature` if temperature is not between 0.0 and 2.0.
    pub fn with_temperature(mut self, temperature: f32) -> Result<Self, ModelError> {
        if !(0.0..=2.0).contains(&temperature) {
            return Err(ModelError::InvalidTemperature(temperature));
        }
        self.temperature = temperature;
        Ok(self)
    }

    /// Returns the max tokens setting.
    pub fn max_tokens(&self) -> Option<u32> {
        self.max_tokens
    }

    /// Sets the maximum number of tokens for responses.
    ///
    /// # Errors
    /// Returns `ModelError::InvalidMaxTokens` if max_tokens is 0.
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Result<Self, ModelError> {
        if max_tokens == 0 {
            return Err(ModelError::InvalidMaxTokens(max_tokens));
        }
        self.max_tokens = Some(max_tokens);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_create_model_with_defaults() {
        let model = Model::new("llama3", ModelProvider::Ollama).unwrap();
        assert_eq!(model.name(), "llama3");
        assert_eq!(model.provider(), &ModelProvider::Ollama);
        assert_eq!(model.temperature(), 0.7);
        assert_eq!(model.max_tokens(), None);
    }

    #[test]
    fn should_not_create_model_with_empty_name() {
        let result = Model::new("", ModelProvider::Ollama);
        assert_eq!(result, Err(ModelError::EmptyName));
    }

    #[test]
    fn should_set_valid_temperature() {
        let model = Model::new("gpt-4", ModelProvider::OpenAI)
            .unwrap()
            .with_temperature(1.2)
            .unwrap();
        assert_eq!(model.temperature(), 1.2);
    }

    #[test]
    fn should_reject_invalid_temperature() {
        let model = Model::new("gpt-4", ModelProvider::OpenAI).unwrap();
        let result = model.with_temperature(3.0);
        assert_eq!(result, Err(ModelError::InvalidTemperature(3.0)));
    }

    #[test]
    fn should_set_valid_max_tokens() {
        let model = Model::new("gemini-pro", ModelProvider::Gemini)
            .unwrap()
            .with_max_tokens(1000)
            .unwrap();
        assert_eq!(model.max_tokens(), Some(1000));
    }

    #[test]
    fn should_reject_zero_max_tokens() {
        let model = Model::new("gemini-pro", ModelProvider::Gemini).unwrap();
        let result = model.with_max_tokens(0);
        assert_eq!(result, Err(ModelError::InvalidMaxTokens(0)));
    }
}
