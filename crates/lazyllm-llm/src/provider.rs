use async_trait::async_trait;
use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};
use std::pin::Pin;

#[derive(Debug, Clone, PartialEq)]
pub enum StatusLLM { Ready, Running, Stopped }

#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError>;
    async fn generate_status(&self) -> Result<StatusLLM, LlmError>;
    async fn list_models(&self) -> Result<Vec<String>, LlmError>;
    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError>;
    fn get_context_limit(&self) -> usize { 4096 }
    async fn warm_cache(&self) {}
}
