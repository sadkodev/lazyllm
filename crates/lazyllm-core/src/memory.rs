use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::llm::LlmMessage;
use crate::message::MessageRole;

/// Error type for conversation memory operations.
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("Conversation not found: {0}")]
    NotFound(String),
    #[error("Memory store error: {0}")]
    StoreError(String),
    #[error("Lock poisoned")]
    LockPoisoned,
}

/// Trait for persisting and loading agent conversation history.
/// Inspired by Rig's `ConversationMemory` trait.
#[async_trait::async_trait]
pub trait ConversationMemory: Send + Sync {
    /// Load all messages for a conversation ID.
    async fn load(&self, conversation_id: &str) -> Result<Vec<LlmMessage>, MemoryError>;

    /// Append messages to a conversation.
    async fn append(
        &self,
        conversation_id: &str,
        messages: Vec<LlmMessage>,
    ) -> Result<(), MemoryError>;

    /// Clear all messages for a conversation.
    async fn clear(&self, conversation_id: &str) -> Result<(), MemoryError>;
}

/// In-memory implementation of `ConversationMemory`.
/// Uses Arc<`RwLock`<`HashMap`<String, Vec<LlmMessage>>>> for thread-safe access.
pub struct InMemoryConversationMemory {
    conversations: Arc<RwLock<HashMap<String, Vec<LlmMessage>>>>,
}

impl InMemoryConversationMemory {
    #[must_use]
    pub fn new() -> Self {
        Self {
            conversations: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

impl Default for InMemoryConversationMemory {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl ConversationMemory for InMemoryConversationMemory {
    async fn load(&self, conversation_id: &str) -> Result<Vec<LlmMessage>, MemoryError> {
        let guard = self.conversations.read().await;
        Ok(guard.get(conversation_id).cloned().unwrap_or_default())
    }

    async fn append(
        &self,
        conversation_id: &str,
        messages: Vec<LlmMessage>,
    ) -> Result<(), MemoryError> {
        let mut guard = self.conversations.write().await;
        guard
            .entry(conversation_id.to_string())
            .or_default()
            .extend(messages);
        Ok(())
    }

    async fn clear(&self, conversation_id: &str) -> Result<(), MemoryError> {
        let mut guard = self.conversations.write().await;
        guard.remove(conversation_id);
        Ok(())
    }
}

/// Helper: filter messages to only user and assistant roles (strip tool/system messages).
#[must_use]
pub fn filter_user_assistant(messages: Vec<LlmMessage>) -> Vec<LlmMessage> {
    messages
        .into_iter()
        .filter(|m| m.role == MessageRole::User || m.role == MessageRole::Assistant)
        .collect()
}

/// Helper: estimate total token count from messages.
#[must_use]
pub fn estimate_tokens(messages: &[LlmMessage]) -> usize {
    messages.iter().map(|m| m.content.len() / 4).sum()
}
