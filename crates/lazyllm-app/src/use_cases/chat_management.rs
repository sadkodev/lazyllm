//! Compatibility shim — the real `ChatService` lives in `chat::service`.
//!
//! This shim is kept so existing call sites that import
//! `lazyllm_app::use_cases::chat_management::ChatService` continue to work.
//! New code should import from `chat::service::ChatService` directly.

pub use crate::use_cases::chat::error::ChatServiceError;
pub use crate::use_cases::chat::service::ChatService;
