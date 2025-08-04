use super::message::{Message, MessageRole};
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
}

impl Chat {
    /// Creates a new chat with a unique identifier.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            messages: Vec::new(),
        }
    }

    /// Returns the chat ID.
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
        if content.trim().is_empty() {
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
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Clears the chat history.
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    /// Returns the last message, if any.
    pub fn last_message(&self) -> Option<&Message> {
        self.messages.last()
    }

    /// Returns the number of messages in the chat.
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Returns true if the chat has no messages.
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::message::MessageRole;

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
        let result = chat.add_message(MessageRole::User, "   ");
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
}
