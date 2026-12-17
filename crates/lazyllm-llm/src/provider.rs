use async_trait::async_trait;
use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};
use lazyllm_core::model_profile::ModelProfile;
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
    /// What the harness knows about the active model (size tier and
    /// capabilities). Drives thinking, parallelism and delegation policy.
    /// Providers should cache this; the default knows nothing.
    async fn model_profile(&self) -> ModelProfile {
        ModelProfile::from_name("unknown")
    }
}
