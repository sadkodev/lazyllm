use std::sync::Arc;

use lazyllm::application::{ChatRepository, ChatService};
use lazyllm::domain::model::{Model, ModelProvider};
use lazyllm::infrastructure::llm::ollama::OllamaProvider;
use lazyllm::ui::tui::Tui;

//DEBUG: Implement a simple in-memory chat repository for testing
struct InMemoryChatRepository;

#[async_trait::async_trait]
impl ChatRepository for InMemoryChatRepository {
    async fn save_chat(&self, _chat: &lazyllm::domain::chat::Chat) -> Result<(), String> {
        Ok(())
    }

    async fn load_chat(&self, _id: &str) -> Result<Option<lazyllm::domain::chat::Chat>, String> {
        Ok(None)
    }

    async fn delete_chat(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
}
//DEBUG: End

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ollama = OllamaProvider::new(
        "http://localhost:11434".to_string(),
        "qwen3:4b".to_string(),
        5,
    );

    let chat_repository = Box::new(InMemoryChatRepository);

    let model = Model::new("qwen3:4b", ModelProvider::Ollama)?;

    let chat_service = Arc::new(ChatService::new(Box::new(ollama), chat_repository, model));

    let tui = Tui::new(chat_service.clone())?;
    tui.run()?;

    Ok(())
}
