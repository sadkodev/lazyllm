//! Unit tests for the new chat submodules. These verify behaviour that
//! previously lived implicitly inside `ChatService`'s monolith but is now
//! encapsulated in dedicated modules.

use crate::use_cases::chat::agent_manager::AgentManager;
use crate::use_cases::chat::background::BackgroundTaskQueue;
use crate::use_cases::chat::permissions::PermissionsHolder;
use crate::use_cases::chat::plan_manager::PlanManager;
use crate::use_cases::chat::rag_service::RagService;

#[test]
fn agent_manager_should_start_empty_when_constructed() {
    let m = AgentManager::new();
    assert_eq!(m.list_agents().len(), 0);
    assert!(m.active_agent().is_none());
}

#[test]
fn agent_manager_should_return_error_when_activating_unknown_agent() {
    let mut m = AgentManager::new();
    let res = m.set_active_agent("nonexistent");
    assert!(res.is_err(), "set_active_agent with unknown id should fail");
}

#[test]
fn background_queue_should_silently_drop_task_when_no_tx_attached() {
    let q = BackgroundTaskQueue::new();
    // Should not panic — just silently drops the task.
    use crate::background::task::BgTask;
    let task = BgTask::IndexMessage {
        session_id: "x".to_string(),
        workspace: String::new(),
        role: lazyllm_core::message::MessageRole::User,
        content: "hello".to_string(),
        message_index: 0,
    };
    q.enqueue(task);
    assert!(q.tx().is_none(), "no tx attached");
}

#[test]
fn background_queue_should_roundtrip_user_profile_ctx() {
    let mut q = BackgroundTaskQueue::new();
    assert!(q.user_profile_ctx().is_none());
    q.set_user_profile_ctx("test context".to_string());
    assert_eq!(q.user_profile_ctx(), Some("test context"));
}

#[test]
fn permissions_holder_should_return_clones_of_same_arc() {
    let p = PermissionsHolder::new();
    let h1 = p.handle();
    let h2 = p.handle();
    // Both handles point at the same inner state.
    assert!(std::sync::Arc::ptr_eq(&h1, &h2));
}

#[test]
fn plan_manager_should_have_no_plan_when_constructed() {
    let mut m = PlanManager::new();
    assert!(m.get().is_none());
    m.clear(); // should be no-op
    assert!(m.get().is_none());
}

#[test]
fn rag_service_should_be_disabled_when_constructed() {
    let r = RagService::new();
    assert!(!r.is_enabled());
}

#[test]
fn mode_label_should_return_canonical_strings_when_queried() {
    use crate::use_cases::chat::prompt_builder::mode_label;
    use lazyllm_core::mode::AgentMode;
    assert_eq!(mode_label(AgentMode::None), "CHAT");
    assert_eq!(mode_label(AgentMode::Plan), "PLAN");
    assert_eq!(mode_label(AgentMode::Build), "BUILD");
    assert_eq!(mode_label(AgentMode::Explore), "EXPLORE");
}
