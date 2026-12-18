//! The conversation prompt must grow by appending between turns, so the
//! runtime serves the earlier turns from its KV cache (see `prompt_reuse`).

use crate::use_cases::chat::prompt_builder::window_start;
use crate::use_cases::chat::tests::build_test_service;
use lazyllm_core::chat::Chat;
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::prompt_reuse::PrefixMeter;

fn add_turn(chat: &mut Chat, i: usize) {
    chat.add_message(MessageRole::User, &format!("question {i}")).unwrap();
    chat.add_message(MessageRole::Tool, &format!("output {i}\n{}", "a long tool result line\n".repeat(200))).unwrap();
    // Same output twice in a turn: deduplicated without touching the first.
    chat.add_message(MessageRole::Tool, &format!("output {i}\n{}", "a long tool result line\n".repeat(200))).unwrap();
    chat.add_message(MessageRole::Assistant, &format!("answer {i}")).unwrap();
}

#[tokio::test]
async fn new_turns_only_append_until_the_window_steps() {
    let svc = build_test_service();
    let mut chat = Chat::new("cache");
    chat.set_last_mode(AgentMode::Plan);
    let mut meter = PrefixMeter::default();
    let mut prev_start = None;
    for i in 0..12 {
        add_turn(&mut chat, i);
        let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
        let reuse = meter.measure("m", &messages);
        // Both window sizes (small and large tiers) step in blocks; whichever
        // the stub model gets, a turn that did not move the window appends.
        let len = chat.messages().len();
        let start = (window_start(len, 6), window_start(len, 16));
        if let Some(r) = reuse
            && prev_start == Some(start)
        {
            assert_eq!(r.changed_at, None, "turn {i} rewrote message {:?} ({}% reused)", r.changed_at, r.percent());
        }
        prev_start = Some(start);
    }
}

#[tokio::test]
async fn duplicate_tool_results_keep_the_first_copy() {
    let svc = build_test_service();
    let mut chat = Chat::new("dedup");
    add_turn(&mut chat, 0);
    let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Plan).await.unwrap();
    let tools: Vec<&str> = messages.iter().filter(|m| m.role == MessageRole::Tool).map(|m| m.content.as_str()).collect();
    assert_eq!(tools.len(), 2);
    assert!(tools[0].starts_with("output 0"), "{}", &tools[0][..40]);
    assert!(tools[1].contains("Same result"), "{}", tools[1]);
}

/// Replays scripted responses: a tool call, then a text answer.
struct ScriptedProvider {
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl lazyllm_llm::provider::LlmProvider for ScriptedProvider {
    async fn generate_response_stream(
        &self,
        _request: &lazyllm_core::llm::LlmRequest,
    ) -> Result<
        std::pin::Pin<Box<dyn futures::Stream<Item = Result<lazyllm_core::llm::StreamChunk, lazyllm_core::llm::LlmError>> + Send>>,
        lazyllm_core::llm::LlmError,
    > {
        use lazyllm_core::llm::{NativeToolCall, StreamChunk};
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let chunks = if n == 0 {
            vec![StreamChunk {
                tool_calls: vec![NativeToolCall {
                    id: Some("c1".into()),
                    name: "read_file".into(),
                    arguments: serde_json::json!({"file": "Cargo.toml"}),
                }],
                is_final: true,
                ..Default::default()
            }]
        } else {
            vec![StreamChunk { content: "The crate is lazyllm-app.".into(), is_final: true, ..Default::default() }]
        };
        Ok(Box::pin(futures::stream::iter(chunks.into_iter().map(Ok))))
    }
    async fn generate_status(&self) -> Result<lazyllm_llm::provider::StatusLLM, lazyllm_core::llm::LlmError> {
        Ok(lazyllm_llm::provider::StatusLLM::Ready)
    }
    async fn list_models(&self) -> Result<Vec<String>, lazyllm_core::llm::LlmError> {
        Ok(vec![])
    }
    async fn list_models_detailed(&self) -> Result<Vec<lazyllm_core::events::ModelInfo>, lazyllm_core::llm::LlmError> {
        Ok(vec![])
    }
}

/// A turn is stored as the user message, a digest of its tool calls and the
/// final answer: no raw tool output, no intermediate assistant messages.
#[tokio::test]
async fn an_agent_turn_is_stored_as_digest_and_answer() {
    use crate::use_cases::chat::service::ChatService;
    use lazyllm_storage::in_memory::InMemoryChatRepository;

    let provider = Box::new(ScriptedProvider { calls: std::sync::atomic::AtomicUsize::new(0) });
    let model = lazyllm_core::model::Model::new("test", lazyllm_core::model::ModelProvider::Ollama).unwrap();
    let mut svc = ChatService::new(provider, Box::new(InMemoryChatRepository::new()), model, std::path::PathBuf::from("."));
    svc.create_new_chat_session("turn".into()).await.unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });

    let result = svc.run_agent_loop("what crate is this?", tx, AgentMode::Plan, None).await.unwrap();
    assert!(result.content.contains("lazyllm-app"));

    let chat = svc.sessions.chats().get("turn").unwrap();
    let stored: Vec<(MessageRole, &str)> = chat.messages().iter().map(|m| (m.role().clone(), m.content())).collect();
    assert_eq!(stored.len(), 3, "{stored:#?}");
    assert_eq!(stored[0].0, MessageRole::User);
    assert_eq!(stored[1].0, MessageRole::System);
    assert!(crate::turn_digest::is_digest(stored[1].1), "{}", stored[1].1);
    assert!(stored[1].1.contains("read `Cargo.toml`"), "{}", stored[1].1);
    assert_eq!(stored[2], (MessageRole::Assistant, "The crate is lazyllm-app."));
}
