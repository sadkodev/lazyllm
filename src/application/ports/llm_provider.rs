use crate::domain::llm::{LlmError, LlmRequest};
use async_trait::async_trait;
use std::pin::Pin;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    pub context_length: Option<usize>,
}

/// Implement this trait for each supported provider (Ollama, OpenAI, etc.).
#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<String, LlmError>> + Send>>, LlmError>;

    async fn generate_status(&self) -> Result<StatusLLM, LlmError>;

    /// Lists available models for this provider.
    async fn list_models(&self) -> Result<Vec<String>, LlmError>;

    /// Lists available models with detailed info.
    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError>;

    /// Returns the context window limit for the current model.
    fn get_context_limit(&self) -> usize {
        4096 // Default fallback
    }
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub enum StatusLLM {
    Ready,
    Running,
    Stopped,
}
