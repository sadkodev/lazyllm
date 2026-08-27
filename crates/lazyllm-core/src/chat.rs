use super::message::{Message, MessageRole};
use super::model::Model; // Added
use super::mode::AgentMode;
use thiserror::Error;

/// Errors related to chat operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChatError {
    #[error("Message cannot be empty")]
    EmptyMessage,
    #[error("Cannot remove message at invalid index")]
    InvalidMessageIndex,
}

/// Represents a chat session, containing the conversation history.
#[derive(Debug, Clone)]
pub struct Chat {
    id: String,
    messages: Vec<Message>,
    model: Model, // Added
    /// Tracks the last `AgentMode` used to generate the most recent assistant message.
    /// Used to detect mode changes and inject a [MODE CHANGED] notification into
    /// the conversation history so the model knows the context has changed.
    last_mode: Option<AgentMode>,
}

impl Chat {
    /// Creates a new chat with a unique identifier.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            messages: Vec::new(),
            // TODO: Provide a default model here or ensure ChatService always sets it
            model: Model::new(
                "default".to_string(),
                crate::model::ModelProvider::Ollama,
            )
            .unwrap(),
            last_mode: None,
        }
    }

    /// Returns the chat ID.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Adds a message to the chat history.
    ///
    /// # Errors
    /// Returns `ChatError::EmptyMessage` if the message content is empty.
    pub fn add_message(
        &mut self,
        role: MessageRole,
        content: impl Into<String>,
    ) -> Result<(), ChatError> {
        let content: String = content.into();
        // NOTE: Whitespace-only messages are accepted to prevent silent desync
        // between SessionContext and Chat. If truly empty, skip.
        if content.is_empty() {
            return Err(ChatError::EmptyMessage);
        }
        self.messages.push(Message::new(role, content));
        Ok(())
    }

    /// Removes a message at the specified index.
    ///
    /// # Errors
    /// Returns `ChatError::InvalidMessageIndex` if the index is out of bounds.
    pub fn remove_message(&mut self, index: usize) -> Result<(), ChatError> {
        if index >= self.messages.len() {
            return Err(ChatError::InvalidMessageIndex);
        }
        self.messages.remove(index);
        Ok(())
    }

    /// Returns a reference to the chat history.
    #[must_use]
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Clears the chat history.
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    /// Returns the last message, if any.
    #[must_use]
    pub fn last_message(&self) -> Option<&Message> {
        self.messages.last()
    }

    /// Returns the number of messages in the chat.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Returns true if the chat has no messages.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    // New methods for model management
    pub fn set_model(&mut self, model: Model) {
        self.model = model;
    }

    #[must_use]
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Returns the last `AgentMode` used for the most recent assistant message.
    #[must_use]
    pub fn last_mode(&self) -> Option<AgentMode> {
        self.last_mode
    }

    /// Records the `AgentMode` used for the most recent assistant message.
    /// Called after `run_chat` / `run_agent_loop` persist an assistant response.
    pub fn set_last_mode(&mut self, mode: AgentMode) {
        self.last_mode = Some(mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::MessageRole;
    use crate::model::ModelProvider;

    #[test]
    fn should_add_and_retrieve_messages() {
        let mut chat = Chat::new("test");
        assert!(chat.add_message(MessageRole::User, "Hello!").is_ok());
        assert_eq!(chat.messages().len(), 1);
        assert_eq!(chat.messages()[0].content(), "Hello!");
    }

    #[test]
    fn should_not_add_empty_message() {
        let mut chat = Chat::new("test");
        let result = chat.add_message(MessageRole::User, "");
        assert_eq!(result, Err(ChatError::EmptyMessage));
    }

    #[test]
    fn should_remove_message() {
        let mut chat = Chat::new("test");
        chat.add_message(MessageRole::User, "Hello!").unwrap();
        assert!(chat.remove_message(0).is_ok());
        assert!(chat.is_empty());
    }

    #[test]
    fn should_return_error_on_invalid_remove() {
        let mut chat = Chat::new("test");
        let result = chat.remove_message(0);
        assert_eq!(result, Err(ChatError::InvalidMessageIndex));
    }

    #[test]
    fn should_set_and_get_model() {
        let mut chat = Chat::new("test");
        let model = Model::new("gpt-4", ModelProvider::Gemini).unwrap();
        chat.set_model(model);
        assert_eq!(chat.model().name(), "gpt-4");
    }

    #[test]
    fn last_mode_defaults_to_none() {
        let chat = Chat::new("test");
        assert_eq!(chat.last_mode(), None);
    }

    #[test]
    fn should_set_and_get_last_mode() {
        let mut chat = Chat::new("test");
        assert_eq!(chat.last_mode(), None);
        chat.set_last_mode(AgentMode::Plan);
        assert_eq!(chat.last_mode(), Some(AgentMode::Plan));
        chat.set_last_mode(AgentMode::Build);
        assert_eq!(chat.last_mode(), Some(AgentMode::Build));
    }
}
