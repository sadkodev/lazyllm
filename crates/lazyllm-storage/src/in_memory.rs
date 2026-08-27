use crate::types::ChatRepository;
use lazyllm_core::chat::Chat;
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::Mutex;

/// A simple in-memory chat repository for testing and fast prototyping.
pub struct InMemoryChatRepository {
    chats: Mutex<HashMap<String, Chat>>,
}

impl Default for InMemoryChatRepository {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryChatRepository {
    #[must_use]
    pub fn new() -> Self {
        Self {
            chats: Mutex::new(HashMap::new()),
        }
    }
}

#[async_trait]
impl ChatRepository for InMemoryChatRepository {
    async fn save_chat(&self, chat: &Chat) -> Result<(), String> {
        let mut chats = self.chats.lock().await;
        chats.insert(chat.id().to_string(), chat.clone());
        Ok(())
    }

    async fn load_chat(&self, id: &str) -> Result<Option<Chat>, String> {
        let chats = self.chats.lock().await;
        Ok(chats.get(id).cloned())
    }

    async fn delete_chat(&self, id: &str) -> Result<(), String> {
        let mut chats = self.chats.lock().await;
        chats.remove(id);
        Ok(())
    }

    async fn list_chats(&self) -> Result<Vec<String>, String> {
        let chats = self.chats.lock().await;
        Ok(chats.keys().cloned().collect())
    }
}
