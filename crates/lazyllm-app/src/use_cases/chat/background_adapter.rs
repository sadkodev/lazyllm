//! Adapter that exposes `ChatService` to background tools via the
//! `BackgroundClient` trait.

use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::use_cases::chat::service::ChatService;

pub struct BackgroundClientAdapter {
    chat_service: Arc<Mutex<ChatService>>,
}

impl BackgroundClientAdapter {
    pub fn new(chat_service: Arc<Mutex<ChatService>>) -> Self {
        Self { chat_service }
    }
}

#[async_trait]
impl lazyllm_tools::tool_trait::BackgroundClient for BackgroundClientAdapter {
    async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, String> {
        self.chat_service
            .lock()
            .await
            .analyze_text(text, instruction)
            .await
            .map_err(|e| e.to_string())
    }
}
