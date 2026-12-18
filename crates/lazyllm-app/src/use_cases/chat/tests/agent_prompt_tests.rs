//! Tests for the dual agent prompt (small vs large model).

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures::Stream;

use crate::use_cases::chat::service::ChatService;
use lazyllm_core::chat::Chat;
use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::model::Model;
use lazyllm_llm::provider::{LlmProvider, StatusLLM};
use lazyllm_storage::in_memory::InMemoryChatRepository;
use lazyllm_storage::types::ChatRepository;

struct StubProvider {
    model: String,
}

#[async_trait]
impl LlmProvider for StubProvider {
    async fn model_profile(&self) -> lazyllm_core::model_profile::ModelProfile {
        lazyllm_core::model_profile::ModelProfile::from_name(&self.model)
    }
    fn get_context_limit(&self) -> usize {
        // Return a large value to test the !is_small branch
        32768
    }
    async fn generate_response_stream(
        &self,
        _request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        unimplemented!()
    }
    async fn generate_status(&self) -> Result<StatusLLM, LlmError> {
        unimplemented!()
    }
    async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        unimplemented!()
    }
    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        unimplemented!()
    }
}

fn build_test_service(model_name: &str) -> (ChatService, Chat) {
    let provider: Box<dyn LlmProvider + Send + Sync> = Box::new(StubProvider { model: model_name.to_string() });
    let repo: Box<dyn ChatRepository + Send + Sync> = Box::new(InMemoryChatRepository::new());
    let model = Model::new(model_name, lazyllm_core::model::ModelProvider::Ollama).unwrap();
    let svc = ChatService::new(provider, repo, model, PathBuf::from("."));
    let chat = Chat::new("test-agent-prompt");
    (svc, chat)
}

#[tokio::test]
async fn prompt_should_be_compact_when_model_is_small() {
    let (svc, chat) = build_test_service("qwen3.5:0.8b");
    let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
    let system = &messages[0].content;
    assert!(system.contains("lazyllm-cli"), "Small model prompt should mention 'lazyllm-cli'");
    assert!(system.contains("## MODE: BUILD"), "Small prompt must still state the mode");
    assert!(system.contains("autonomous coding agent"), "Should have agent identity");
    // Small prompt should be more compact than the full one
    assert!(system.len() < 1500, "Small prompt should be < 1500 chars, got {}", system.len());
}

#[tokio::test]
async fn prompt_should_have_task_contract_when_model_is_large() {
    let (svc, chat) = build_test_service("llama-70b-cloud");
    let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
    let system = &messages[0].content;
    assert!(system.contains("Task contract"), "Large prompt should have task contract section");
    assert!(system.to_lowercase().contains("verify your work"), "Should mention verification");
    assert!(system.to_lowercase().contains("report what changed"), "Should mention reporting");
    // Full prompt should be larger
    assert!(system.len() > 700, "Large prompt should be > 700 chars, got {}", system.len());
}

#[tokio::test]
async fn prompt_should_forbid_simulation_for_small_and_large_models() {
    for model in &["qwen3:4b", "kimi-k2-thinking:cloud"] {
        let (svc, chat) = build_test_service(model);
        let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
        let system = &messages[0].content;
        assert!(
            system.contains("shell_command") || system.contains("never simulate") || system.contains("real tool"),
            "Model {model} prompt should discourage simulation"
        );
    }
}

#[tokio::test]
async fn prompt_should_mention_tasks_tool_for_small_and_large_models() {
    for model in &["qwen3:4b", "kimi-k2-thinking:cloud"] {
        let (svc, chat) = build_test_service(model);
        let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
        let system = &messages[0].content;
        // The system prompt should mention the tasks tool for tracking
        assert!(
            system.contains("tasks") || system.contains("sub-task") || system.contains("subtask"),
            "Model {model} prompt should reference tasks tracking"
        );
    }
}

// Silence unused-import warning when the `Arc` and `MessageRole` imports are
// not directly referenced (they are reached through trait method bodies).
#[allow(dead_code)]
fn _silence_unused(_a: Arc<()>, _r: MessageRole) {}

#[tokio::test]
async fn small_model_is_told_plan_mode_is_read_only() {
    let (svc, chat) = build_test_service("qwen3.5:0.8b");
    let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    let system = &messages[0].content;
    assert!(system.contains("PLAN (READ-ONLY)"), "{system}");
    assert!(system.contains("CANNOT change"), "{system}");
}

#[tokio::test]
async fn medium_model_gets_full_prompt() {
    let (svc, chat) = build_test_service("qwen3:4b");
    let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    assert!(messages[0].content.contains("Task contract"));
}

/// CHAT has no tools, so its system prompt carries none of the agent
/// contract: shorter, and nothing that invites tool calls.
#[tokio::test]
async fn chat_mode_gets_a_short_tool_free_system_prompt() {
    let svc = crate::use_cases::chat::tests::build_test_service();
    let mut chat = Chat::new("modes");
    chat.add_message(MessageRole::User, "hola").unwrap();
    let (chat_msgs, _) = svc.build_conversation_messages(&chat, AgentMode::None).await.unwrap();
    let (plan_msgs, _) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    let chat_sys = &chat_msgs[0].content;
    let plan_sys = &plan_msgs[0].content;
    assert!(chat_sys.contains("MODE: CHAT"), "{chat_sys}");
    assert!(!chat_sys.contains("autonomous coding agent"), "{chat_sys}");
    assert!(!chat_sys.contains("shell_command"), "{chat_sys}");
    assert!(plan_sys.contains("PLAN"), "{plan_sys}");
    assert!(chat_sys.len() * 2 < plan_sys.len(), "chat {} vs plan {}", chat_sys.len(), plan_sys.len());
}

/// Larger models get the repo map in the coding modes, identical on every
/// turn (it is part of the cached system prompt); CHAT does not.
#[tokio::test]
async fn coding_modes_carry_a_stable_repo_map() {
    let (svc, mut chat) = build_test_service("llama-70b-cloud");
    let (first, _) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    assert!(first[0].content.contains("## REPO MAP"), "{}", &first[0].content[..300]);
    assert!(first[0].content.contains("src/repo_map.rs"));
    chat.add_message(MessageRole::User, "next turn").unwrap();
    let (second, _) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    assert_eq!(first[0].content, second[0].content, "system prompt must not change between turns");
    let (chat_msgs, _) = svc.build_conversation_messages(&chat, AgentMode::None).await.unwrap();
    assert!(!chat_msgs[0].content.contains("REPO MAP"));
}
