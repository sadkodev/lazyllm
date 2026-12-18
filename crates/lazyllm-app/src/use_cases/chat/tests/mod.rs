//! Tests for the chat service. These were previously embedded in
//! `chat_management.rs` and are kept here so the service facade stays minimal.

pub mod mode_change_tests;
pub mod agent_prompt_tests;
pub mod chat_submodule_tests;
pub mod prompt_cache_tests;

use async_trait::async_trait;
use std::path::PathBuf;

use lazyllm_llm::provider::LlmProvider;
use lazyllm_storage::in_memory::InMemoryChatRepository;
use lazyllm_storage::types::ChatRepository;
use lazyllm_core::model::Model;

use crate::use_cases::chat::service::ChatService;

/// Stub LLM provider used only in unit tests. Its methods return
/// `unimplemented!()` because the tests in this module only exercise the
/// in-process prompt assembly path, which never hits the network.
pub struct StubProvider;

#[async_trait]
impl LlmProvider for StubProvider {
    async fn generate_response_stream(
        &self,
        _request: &lazyllm_core::llm::LlmRequest,
    ) -> Result<
        std::pin::Pin<Box<dyn futures::Stream<Item = Result<lazyllm_core::llm::StreamChunk, lazyllm_core::llm::LlmError>> + Send>>,
        lazyllm_core::llm::LlmError,
    > {
        unimplemented!()
    }
    async fn generate_status(&self) -> Result<lazyllm_llm::provider::StatusLLM, lazyllm_core::llm::LlmError> {
        unimplemented!()
    }
    async fn list_models(&self) -> Result<Vec<String>, lazyllm_core::llm::LlmError> {
        unimplemented!()
    }
    async fn list_models_detailed(&self) -> Result<Vec<lazyllm_core::events::ModelInfo>, lazyllm_core::llm::LlmError> {
        unimplemented!()
    }
}

pub fn build_test_service() -> ChatService {
    let provider: Box<dyn LlmProvider + Send + Sync> = Box::new(StubProvider);
    let repo: Box<dyn ChatRepository + Send + Sync> = Box::new(InMemoryChatRepository::new());
    let model = Model::new("test", lazyllm_core::model::ModelProvider::Ollama).unwrap();
    ChatService::new(provider, repo, model, PathBuf::from("."))
}
