//! `ChatService` facade.
//!
//! In Phase 1 of the split plan, this module re-exports the `ChatService`
//! from `chat_management.rs` so that consumers (including tests) can refer
//! to `crate::use_cases::chat::service::ChatService` while the body of the
//! service is progressively moved into sibling modules.
//!
//! Later phases will introduce a `ServiceContext` that composes all the
//! focused submodules (chat session, LLM coordinator, agent manager, etc.).
//! At that point `ChatService` will become a thin facade holding only the
//! context plus prompt-builder state.

pub use crate::use_cases::chat_management::ChatService;
