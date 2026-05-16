use crate::domain::llm::{LlmError, LlmRequest, StreamChunk};
use async_trait::async_trait;
use std::pin::Pin;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    pub context_length: Option<usize>,
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError>;

    async fn generate_status(&self) -> Result<StatusLLM, LlmError>;

    async fn list_models(&self) -> Result<Vec<String>, LlmError>;

    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError>;

    fn get_context_limit(&self) -> usize {
        4096
    }

    async fn warm_cache(&self) {}
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub enum StatusLLM {
    Ready,
    Running,
    Stopped,
}
