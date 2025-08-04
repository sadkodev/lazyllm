use async_trait::async_trait;
use futures::{Stream, StreamExt};
use thiserror::Error;

use crate::{
    application::ports::llm_provider::LlmProvider,
    domain::{chat::Chat, message::MessageRole, model::Model},
};

/// Errors that can occur in the chat service.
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

/// Abstraction for chat persistence.
#[async_trait]
pub trait ChatRepository {
    async fn save_chat(&self, chat: &Chat) -> Result<(), String>;
    async fn load_chat(&self, id: &str) -> Result<Option<Chat>, String>;
    async fn delete_chat(&self, id: &str) -> Result<(), String>;
}

/// Service for managing chat interactions.
pub struct ChatService {
    llm_provider: Box<dyn LlmProvider + Send + Sync>,
    chat_repository: Box<dyn ChatRepository + Send + Sync>,
    current_model: Model,
}

impl ChatService {
    /// Creates a new chat service.
    pub fn new(
        llm_provider: Box<dyn LlmProvider + Send + Sync>,
        chat_repository: Box<dyn ChatRepository + Send + Sync>,
        current_model: Model,
    ) -> Self {
        Self {
            llm_provider,
            chat_repository,
            current_model,
        }
    }

    /// Creates a new chat session.
    pub async fn create_chat(&self, id: impl Into<String>) -> Result<Chat, ChatServiceError> {
        let chat = Chat::new(id);
        self.chat_repository
            .save_chat(&chat)
            .await
            .map_err(ChatServiceError::RepositoryError)?;
        Ok(chat)
    }

    /// Builds conversation prompt from chat history.
    fn build_conversation_prompt(&self, chat: &Chat) -> String {
        if chat.messages().is_empty() {
            return String::new();
        }

        chat.messages()
            .iter()
            .map(|msg| match msg.role() {
                MessageRole::User => format!("Human: {}", msg.content()),
                MessageRole::Assistant => format!("Assistant: {}", msg.content()),
                MessageRole::System => format!("System: {}", msg.content()),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Loads an existing chat.
    pub async fn load_chat(&self, id: &str) -> Result<Chat, ChatServiceError> {
        self.chat_repository
            .load_chat(id)
            .await
            .map_err(ChatServiceError::RepositoryError)?
            .ok_or_else(|| ChatServiceError::ChatNotFound(id.to_string()))
    }

    /// Sends a user message and gets LLM response stream.
    pub async fn send_message_stream(
        &self,
        chat: &mut Chat,
        content: impl Into<String>,
    ) -> Result<
        std::pin::Pin<Box<dyn Stream<Item = Result<String, ChatServiceError>> + Send>>,
        ChatServiceError,
    > {
        let content = content.into();

        chat.add_message(MessageRole::User, &content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        let prompt = self.build_conversation_prompt(chat);

        let request = crate::domain::llm::LlmRequest {
            prompt,
            max_tokens: 2048,
            temperature: 0.7,
        };

        let llm_stream = self
            .llm_provider
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut accumulated_response = String::new();

        let service_stream = llm_stream.map(move |chunk_result| match chunk_result {
            Ok(chunk) => {
                accumulated_response.push_str(&chunk);
                Ok(chunk)
            }
            Err(e) => Err(ChatServiceError::ProviderError(e.to_string())),
        });

        Ok(Box::pin(service_stream))
    }

    pub async fn clear_chat(&self, chat: &mut Chat) -> Result<(), ChatServiceError> {
        chat.clear();
        self.chat_repository
            .save_chat(chat)
            .await
            .map_err(ChatServiceError::RepositoryError)
    }

    /// Changes the current model.
    pub fn set_model(&mut self, model: Model) {
        self.current_model = model;
    }

    /// Gets the current model.
    pub fn current_model(&self) -> &Model {
        &self.current_model
    }
}
