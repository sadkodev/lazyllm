//! Error types for the chat service.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ChatServiceError {
    #[error("Chat not found: {0}")]
    ChatNotFound(String),
    #[error("LLM provider error: {0}")]
    ProviderError(String),
    #[error("Domain error: {0}")]
    DomainError(String),
    #[error("Repository error: {0}")]
    RepositoryError(String),
}
