use async_trait::async_trait;
use lazyllm_core::chat::Chat;
use lazyllm_core::Message;

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub id: String,
    pub text: String,
    pub metadata: String,
    pub score: f32,
}

pub trait VectorStore: Send + Sync {
    fn insert(
        &mut self,
        id: &str,
        text: &str,
        embedding: Vec<f32>,
        metadata: &str,
    ) -> Result<(), String>;

    fn search(
        &self,
        query_embedding: &[f32],
        k: usize,
    ) -> Result<Vec<SearchResult>, String>;

    fn clear_workspace(&mut self, workspace: &str) -> Result<(), String>;
}

#[async_trait]
pub trait ChatRepository: Send + Sync {
    async fn save_chat(&self, chat: &Chat) -> Result<(), String>;
    async fn load_chat(&self, id: &str) -> Result<Option<Chat>, String>;
    async fn delete_chat(&self, id: &str) -> Result<(), String>;
    async fn list_chats(&self) -> Result<Vec<String>, String>;
}
