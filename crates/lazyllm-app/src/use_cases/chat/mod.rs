//! Chat service — split into focused submodules.
//!
//! See `docs/plans/chat-management-split.md` for the phased refactor plan.
//! During the refactor, `chat_management.rs` remains the home of the
//! service body; this module tree is gradually populated and `chat_management.rs`
//! is collapsed to a re-export shim in Phase 9.

pub mod agent_manager;
pub mod background;
pub mod background_adapter;
pub mod chat_session;
pub mod error;
pub mod llm_coordinator;
pub mod mcp_coordinator;
pub mod multi_agent;
pub mod permissions;
pub mod plan_manager;
pub mod prompt_builder;
pub mod rag_service;
pub mod service;
pub mod skill_registry;
pub mod tool_registry;

pub use error::ChatServiceError;
pub use service::ChatService;

#[cfg(test)]
pub(crate) mod tests;
