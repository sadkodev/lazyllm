//! Chat service — split into focused submodules.
//!
//! See `docs/plans/chat-management-split.md` for the phased refactor plan.
//! During the refactor, `chat_management.rs` remains the home of the
//! service body; this module tree is gradually populated and `chat_management.rs`
//! is collapsed to a re-export shim in Phase 9.

pub mod background_adapter;
pub mod error;
pub mod prompt_builder;
pub mod service;

pub use error::ChatServiceError;
pub use service::ChatService;

#[cfg(test)]
mod tests;
