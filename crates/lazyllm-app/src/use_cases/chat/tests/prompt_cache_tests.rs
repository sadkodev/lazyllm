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
