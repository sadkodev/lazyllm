//! Chat session persistence and the active-session pointer.
//!
//! Owns:
//! - `chats: HashMap<String, Chat>` — every Chat object this service knows about.
//! - `active_chat_id: Option<String>` — which chat is currently "selected".
//! - `chat_repository: Box<dyn ChatRepository>` — storage backend (file or in-memory).
//!
//! `ChatSessionService` is the single source of truth for which chat a new
//! message should be appended to and where persisted messages get written.
//! All other modules go through this one instead of holding their own copy
//! of any chat-related state.

use std::collections::HashMap;

use lazyllm_core::chat::Chat;
use lazyllm_core::events::AppEvent;
use lazyllm_core::message::MessageRole;
use lazyllm_storage::types::ChatRepository;
use tracing::info;

use lazyllm_core::text_utils;
use crate::background::task::BgTask;

use crate::use_cases::chat::error::ChatServiceError;

pub struct ChatSessionService {
    chats: HashMap<String, Chat>,
    active_chat_id: Option<String>,
    chat_repository: Box<dyn ChatRepository + Send + Sync>,
}

impl ChatSessionService {
    pub fn new(chat_repository: Box<dyn ChatRepository + Send + Sync>) -> Self {
        Self {
            chats: HashMap::new(),
            active_chat_id: None,
            chat_repository,
        }
    }

    pub fn active_chat_id(&self) -> Option<&String> {
        self.active_chat_id.as_ref()
    }

    pub fn chats(&self) -> &HashMap<String, Chat> {
        &self.chats
    }

    pub fn chats_mut(&mut self) -> &mut HashMap<String, Chat> {
        &mut self.chats
    }

    pub fn set_active_chat(&mut self, chat_id: String) -> Result<(), ChatServiceError> {
        if self.chats.contains_key(&chat_id) {
            self.active_chat_id = Some(chat_id);
            Ok(())
        } else {
            Err(ChatServiceError::ChatNotFound(chat_id))
        }
    }

    pub fn list_chat_sessions(&self) -> Vec<String> {
        self.chats.keys().cloned().collect()
    }

    pub fn get_active_chat(&self) -> Result<&Chat, ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?;
        self.chats
            .get(active_id)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))
    }

    pub fn get_active_chat_mut(&mut self) -> Result<&mut Chat, ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?;
        self.chats
            .get_mut(active_id)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))
    }

    /// Create a new chat session, persist it via the repository, and make it active.
    pub async fn create_new_chat_session(
        &mut self,
        id: String,
        current_model: &lazyllm_core::model::Model,
    ) -> Result<(), ChatServiceError> {
        if self.chats.contains_key(&id) {
            return Err(ChatServiceError::DomainError(format!(
                "Chat session with ID {} already exists",
                id
            )));
        }
        let mut new_chat = Chat::new(id.clone());
        new_chat.set_model(current_model.clone());
        self.chat_repository
            .save_chat(&new_chat)
            .await
            .map_err(ChatServiceError::RepositoryError)?;
        self.chats.insert(id.clone(), new_chat);
        self.active_chat_id = Some(id);
        Ok(())
    }

    /// Load chats from the repository on startup.
    pub async fn initialize(
        &mut self,
        current_model: &lazyllm_core::model::Model,
    ) -> Result<(), ChatServiceError> {
        let chat_ids = self
            .chat_repository
            .list_chats()
            .await
            .map_err(ChatServiceError::RepositoryError)?;

        if chat_ids.is_empty() {
            let new_chat_id = "default_chat".to_string();
            self.create_new_chat_session(new_chat_id.clone(), current_model)
                .await?;
            self.set_active_chat(new_chat_id)?;
        } else {
            for id in chat_ids {
                if let Some(mut chat) = self
                    .chat_repository
                    .load_chat(&id)
                    .await
                    .map_err(ChatServiceError::RepositoryError)?
                {
                    chat.set_model(current_model.clone());
                    self.chats.insert(id, chat);
                }
            }
            self.active_chat_id = self.chats.keys().next().cloned();
            if self.active_chat_id.is_none() {
                let new_chat_id = "default_chat".to_string();
                self.create_new_chat_session(new_chat_id.clone(), current_model)
                    .await?;
                self.set_active_chat(new_chat_id)?;
            }
        }
        Ok(())
    }

    /// Clear the active chat's messages and persist the empty state.
    pub async fn clear_active_chat(&mut self) -> Result<(), ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();
        let mut chat = self
            .chats
            .get(&active_id)
            .cloned()
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;
        chat.clear();
        self.chats.insert(active_id, chat);
        Ok(())
    }

    /// Strip thinking blocks and persist the final assistant message.
    pub async fn finalize_ai_response(
        &mut self,
        full_response: String,
        background_tx: Option<&tokio::sync::mpsc::Sender<BgTask>>,
    ) -> Result<(), ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();
        let mut chat = self
            .chats
            .get(&active_id)
            .cloned()
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        let (cleaned, stripped_chars) = text_utils::strip_thinking_blocks(&full_response);
        let clean_len = cleaned.len();
        info!(
            "LLM_FINALIZE | raw={}chars | clean={}chars | thinking_stripped={}chars",
            full_response.len(),
            clean_len,
            stripped_chars
        );
        let final_response = if clean_len == 0 && stripped_chars > 0 {
            info!("LLM_FINALIZE | EMPTY after stripping — falling back to raw response");
            full_response
        } else {
            cleaned
        };
        chat.add_message(MessageRole::Assistant, &final_response)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        if let Some(tx) = background_tx {
            let _ = tx.try_send(BgTask::IndexMessage {
                session_id: active_id.clone(),
                workspace: String::new(),
                role: MessageRole::Assistant,
                content: final_response.clone(),
                message_index: chat.messages().len().saturating_sub(1),
            });
        }

        self.chats.insert(active_id, chat);
        Ok(())
    }

    /// Update the model on the active chat (if any). Used when the user
    /// switches models and we want to keep the per-chat model in sync.
    pub fn set_active_chat_model(&mut self, model: &lazyllm_core::model::Model) {
        if let Some(active_id) = self.active_chat_id.clone() {
            if let Some(chat) = self.chats.get_mut(&active_id) {
                chat.set_model(model.clone());
            }
        }
    }

}
