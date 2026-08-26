//! Helpers for building the conversation prompt.
//!
//! The full prompt-assembly logic is still in `chat_management.rs` under
//! `ChatService::build_conversation_messages`. It will be moved here in
//! Phase 7 of the split plan (`docs/plans/chat-management-split.md`).
//!
//! Only `mode_label` is exported here so that tests can verify the
//! `[MODE CHANGED]` notification strings without depending on the giant
//! facade.

use lazyllm_core::mode::AgentMode;

/// Human-readable label for an AgentMode, used in [MODE CHANGED] notifications.
pub fn mode_label(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::None => "CHAT",
        AgentMode::Plan => "PLAN",
        AgentMode::Build => "BUILD",
        AgentMode::Explore => "EXPLORE",
    }
}
