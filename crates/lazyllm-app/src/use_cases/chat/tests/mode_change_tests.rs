//! Tests for the [MODE CHANGED] notification injected into conversation
//! history when the user switches between Plan/Build/Explore.

use crate::use_cases::chat::tests::build_test_service;
use lazyllm_core::chat::Chat;
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;

#[tokio::test]
async fn mode_change_should_inject_system_notification_when_mode_switches() {
    let svc = build_test_service();
    let mut chat = Chat::new("test-1");

    // Simulate: previous run was in PLAN mode
    chat.add_message(MessageRole::User, "Find auth function").unwrap();
    chat.add_message(MessageRole::Assistant, "Searching...").unwrap();
    chat.set_last_mode(AgentMode::Plan);

    // Now user switches to BUILD mode
    chat.add_message(MessageRole::User, "Add /logout").unwrap();

    let (messages, _tokens) = svc
        .build_conversation_messages(&chat, AgentMode::Build)
        .await
        .unwrap();

    // Find [MODE CHANGED] message
    let mode_change = messages.iter().find(|m| {
        m.role == MessageRole::System
            && m.content.contains("[MODE CHANGED]")
            && m.content.contains("PLAN")
            && m.content.contains("BUILD")
    });

    assert!(
        mode_change.is_some(),
        "Expected [MODE CHANGED] system message after Plan -> Build switch. \
         Got {} system messages: {:?}",
        messages.iter().filter(|m| m.role == MessageRole::System).count(),
        messages
            .iter()
            .filter(|m| m.role == MessageRole::System)
            .map(|m| &m.content[..m.content.len().min(100)])
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn mode_change_should_not_inject_when_mode_is_unchanged() {
    let svc = build_test_service();
    let mut chat = Chat::new("test-2");

    // All CHAT mode
    chat.add_message(MessageRole::User, "Hi").unwrap();
    chat.add_message(MessageRole::Assistant, "Hello!").unwrap();
    chat.set_last_mode(AgentMode::None);
    chat.add_message(MessageRole::User, "How are you?").unwrap();

    let (messages, _tokens) = svc
        .build_conversation_messages(&chat, AgentMode::None)
        .await
        .unwrap();

    let has_mode_change = messages
        .iter()
        .any(|m| m.role == MessageRole::System && m.content.contains("[MODE CHANGED]"));
    assert!(!has_mode_change, "Same mode should NOT inject [MODE CHANGED]");
}

#[tokio::test]
async fn mode_change_should_not_inject_on_first_run_when_last_mode_is_none() {
    let svc = build_test_service();
    let mut chat = Chat::new("test-3");
    // last_mode is None
    chat.add_message(MessageRole::User, "Hello").unwrap();

    let (messages, _tokens) = svc
        .build_conversation_messages(&chat, AgentMode::Plan)
        .await
        .unwrap();

    let has_mode_change = messages
        .iter()
        .any(|m| m.role == MessageRole::System && m.content.contains("[MODE CHANGED]"));
    assert!(!has_mode_change, "First run (last_mode=None) should NOT inject [MODE CHANGED]");
}

/// Reproduces the exact bug scenario: Plan -> Build -> Explore transitions.
/// Before the fix, the model would continue in the old mode's voice because
/// the chat history was not modified when switching between coding modes
/// (all share `session_type() == "coding"`).
#[tokio::test]
async fn mode_change_should_inject_on_every_transition_in_plan_build_explore_cycle() {
    let svc = build_test_service();
    let mut chat = Chat::new("scenario");

    // 1. First message in PLAN mode
    chat.add_message(MessageRole::User, "Search for auth code").unwrap();
    chat.add_message(MessageRole::Assistant, "Searching the codebase...").unwrap();
    chat.set_last_mode(AgentMode::Plan);

    // 2. Switch to BUILD mode
    let (messages, _) = svc
        .build_conversation_messages(&chat, AgentMode::Build)
        .await
        .unwrap();
    let has_plan_to_build = messages.iter().any(|m| {
        m.role == MessageRole::System
            && m.content.contains("[MODE CHANGED]")
            && m.content.contains("PLAN")
            && m.content.contains("BUILD")
    });
    assert!(has_plan_to_build, "Plan -> Build should inject [MODE CHANGED]");

    // Simulate that the build turn completed
    chat.add_message(MessageRole::User, "Now add the /logout endpoint").unwrap();
    chat.add_message(MessageRole::Assistant, "Adding the endpoint...").unwrap();
    chat.set_last_mode(AgentMode::Build);

    // 3. Switch to EXPLORE mode (this is the bug case from the screenshot)
    let (messages, _) = svc
        .build_conversation_messages(&chat, AgentMode::Explore)
        .await
        .unwrap();
    let has_build_to_explore = messages.iter().any(|m| {
        m.role == MessageRole::System
            && m.content.contains("[MODE CHANGED]")
            && m.content.contains("BUILD")
            && m.content.contains("EXPLORE")
    });
    assert!(has_build_to_explore, "Build -> Explore should inject [MODE CHANGED]");

    // Simulate explore turn
    chat.add_message(MessageRole::User, "Find usages of logout").unwrap();
    chat.add_message(MessageRole::Assistant, "Searching...").unwrap();
    chat.set_last_mode(AgentMode::Explore);

    // 4. Switch back to CHAT (None)
    let (messages, _) = svc
        .build_conversation_messages(&chat, AgentMode::None)
        .await
        .unwrap();
    let has_explore_to_chat = messages.iter().any(|m| {
        m.role == MessageRole::System
            && m.content.contains("[MODE CHANGED]")
            && m.content.contains("EXPLORE")
            && m.content.contains("CHAT")
    });
    assert!(has_explore_to_chat, "Explore -> Chat should inject [MODE CHANGED]");
}

#[test]
fn mode_label_should_return_canonical_string_for_each_agent_mode() {
    use crate::use_cases::chat::prompt_builder::mode_label;
    assert_eq!(mode_label(AgentMode::None), "CHAT");
    assert_eq!(mode_label(AgentMode::Plan), "PLAN");
    assert_eq!(mode_label(AgentMode::Build), "BUILD");
    assert_eq!(mode_label(AgentMode::Explore), "EXPLORE");
}
