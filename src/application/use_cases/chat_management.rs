use async_trait::async_trait;
use futures::{Stream, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use thiserror::Error;
use tokio::fs;

use crate::{
    application::ports::llm_provider::LlmProvider,
    domain::{chat::Chat, message::MessageRole, model::Model, tool::Tool},
    infrastructure::security::Sandbox,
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
    async fn list_chats(&self) -> Result<Vec<String>, String>;
}

/// Service for managing chat interactions.
pub struct ChatService {
    llm_provider: Box<dyn LlmProvider + Send + Sync>,
    chat_repository: Box<dyn ChatRepository + Send + Sync>,
    current_model: Model,
    active_chat_id: Option<String>,
    chats: HashMap<String, Chat>,
    root_path: PathBuf,
    master_prompt: Option<String>,
    tools: Vec<Arc<dyn Tool>>,
}

impl ChatService {
    /// Creates a new chat service.
    pub fn new(
        llm_provider: Box<dyn LlmProvider + Send + Sync>,
        chat_repository: Box<dyn ChatRepository + Send + Sync>,
        current_model: Model,
        root_path: PathBuf,
    ) -> Self {
        Self {
            llm_provider,
            chat_repository,
            current_model,
            active_chat_id: None,
            chats: HashMap::new(),
            root_path,
            master_prompt: None,
            tools: Vec::new(),
        }
    }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.tools.push(tool);
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.master_prompt = Some(prompt);
    }

    /// Replaces the active LLM provider (hot-swap).
    pub fn set_provider(&mut self, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.llm_provider = provider;
    }

    /// Initializes the chat service by loading existing chats or creating a default one.
    pub async fn initialize(&mut self) -> Result<(), ChatServiceError> {
        let chat_ids = self
            .chat_repository
            .list_chats()
            .await
            .map_err(ChatServiceError::RepositoryError)?;

        if chat_ids.is_empty() {
            let new_chat_id = "default_chat".to_string();
            self.create_new_chat_session(new_chat_id.clone()).await?;
            self.set_active_chat(new_chat_id)?;
        } else {
            for id in chat_ids {
                if let Some(mut chat) = self
                    .chat_repository
                    .load_chat(&id)
                    .await
                    .map_err(ChatServiceError::RepositoryError)?
                {
                    chat.set_model(self.current_model.clone());
                    self.chats.insert(id, chat);
                }
            }
            self.active_chat_id = self.chats.keys().next().cloned();
            if self.active_chat_id.is_none() {
                let new_chat_id = "default_chat".to_string();
                self.create_new_chat_session(new_chat_id.clone()).await?;
                self.set_active_chat(new_chat_id)?;
            }
        }
        Ok(())
    }

    /// Resolves @mentions in the content and returns the enriched prompt.
    async fn process_mentions(&self, content: &str) -> String {
        let mut enriched_content = content.to_string();
        let mut attachments = String::new();

        for word in content.split_whitespace() {
            if let Some(path_str) = word.strip_prefix('@') {
                if let Ok(safe_path) = Sandbox::resolve_safe_path(&self.root_path, path_str) {
                    if let Ok(file_content) = fs::read_to_string(&safe_path).await {
                        attachments.push_str(&format!(
                            "\n\n<file_attachment path=\"{}\">\n{}\n</file_attachment>",
                            path_str, file_content
                        ));
                    }
                }
            }
        }

        if !attachments.is_empty() {
            enriched_content.push_str("\n\n--- Attached Context ---");
            enriched_content.push_str(&attachments);
        }

        enriched_content
    }

    /// Creates a new chat session and sets it as active.
    pub async fn create_new_chat_session(&mut self, id: String) -> Result<(), ChatServiceError> {
        if self.chats.contains_key(&id) {
            return Err(ChatServiceError::DomainError(format!(
                "Chat session with ID {} already exists",
                id
            )));
        }
        let mut new_chat = Chat::new(id.clone());
        new_chat.set_model(self.current_model.clone());
        self.chat_repository
            .save_chat(&new_chat)
            .await
            .map_err(ChatServiceError::RepositoryError)?;
        self.chats.insert(id.clone(), new_chat);
        self.active_chat_id = Some(id);
        Ok(())
    }

    pub fn set_active_chat(&mut self, chat_id: String) -> Result<(), ChatServiceError> {
        if self.chats.contains_key(&chat_id) {
            self.active_chat_id = Some(chat_id);
            Ok(())
        } else {
            Err(ChatServiceError::ChatNotFound(chat_id))
        }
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

    pub fn get_active_chat(&self) -> Result<&Chat, ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?;
        self.chats
            .get(active_id)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))
    }

    pub fn list_chat_sessions(&self) -> Vec<String> {
        self.chats.keys().cloned().collect()
    }

    fn build_conversation_messages(&self, chat: &Chat) -> Vec<crate::domain::llm::LlmMessage> {
        let mut messages = Vec::new();
        let mut system_content = String::new();

        // 1. Core Identity & Tools (The Basics)
        if let Some(ref master) = self.master_prompt {
            system_content.push_str(&format!("{}\n\n", master));
        }

        if !self.tools.is_empty() {
            system_content.push_str("## TOOLS:\n");
            for tool in &self.tools {
                system_content.push_str(&format!("- {}: {}\n", tool.name(), tool.description()));
            }
            system_content.push_str("\nFormat: ```tool_call {\"name\": \"...\", \"input\": {...}} ```\n\n");
        }

        // 2. The Absolute Truth (Moved here for better focus)
        let env_state = crate::infrastructure::security::SystemInfo::get_full_environment();
        system_content.push_str(&format!("## CURRENT ENVIRONMENT (GROUND TRUTH):\n{}\n", env_state));
        system_content.push_str("Use this data to answer directly. Never say 'I am checking'.\n");

        messages.push(crate::domain::llm::LlmMessage {
            role: MessageRole::System,
            content: system_content,
        });

        // 3. History (Limited)
        let max_history = 10;
        let history = chat.messages();
        let skip = if history.len() > max_history {
            history.len() - max_history
        } else {
            0
        };

        for msg in history.iter().skip(skip) {
            messages.push(crate::domain::llm::LlmMessage {
                role: msg.role().clone(),
                content: msg.content().to_string(),
            });
        }

        messages
    }

    /// Sends a user or system message and gets LLM response stream.
    pub async fn send_message_stream(
        &mut self,
        content: impl Into<String>,
        role: MessageRole,
    ) -> Result<
        std::pin::Pin<Box<dyn Stream<Item = Result<String, ChatServiceError>> + Send>>,
        ChatServiceError,
    > {
        let original_content = content.into();
        
        let active_id_clone = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();
        
        let mut active_chat = self
            .chats
            .remove(&active_id_clone)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id_clone.clone()))?;

        active_chat
            .add_message(role.clone(), &original_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        let mut messages = self.build_conversation_messages(&active_chat);

        // If it was a user message, enrichment with mentions is only for that role
        if role == MessageRole::User {
            let processed_content = self.process_mentions(&original_content).await;
            if let Some(last) = messages.last_mut() {
                if last.role == MessageRole::User {
                    last.content = processed_content;
                }
            }
        }

        let request = crate::domain::llm::LlmRequest {
            messages,
            max_tokens: active_chat.model().max_tokens().unwrap_or(2048),
            temperature: active_chat.model().temperature(),
        };

        self.chats.insert(active_id_clone.clone(), active_chat);

        let llm_stream = self
            .llm_provider
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        Ok(Box::pin(llm_stream.map(
            move |chunk_result| match chunk_result {
                Ok(chunk) => Ok(chunk),
                Err(e) => Err(ChatServiceError::ProviderError(e.to_string())),
            },
        )))
    }

    pub async fn handle_tool_calls(&mut self, text: &str) -> Option<String> {
        let mut results = Vec::new();
        
        // Handle potential escaping of backticks in some models
        let clean_text = text.replace("\\`\\`\\`", "```");
        let text = &clean_text;

        // Patterns to look for: ```tool_call or ```json or just ```
        let tags = ["```tool_call", "```json", "```"];
        
        let mut current_pos = 0;
        while let Some(start_match) = self.find_any_start_tag(text, current_pos, &tags) {
            let (start_tag, start_idx) = start_match;
            let absolute_start = start_idx + start_tag.len();
            
            // Look for closing ``` or end of string
            let end_idx = text[absolute_start..].find("```").unwrap_or(text[absolute_start..].len());
            let raw_json = text[absolute_start..absolute_start + end_idx].trim();
            
            if !raw_json.is_empty() {
                // AGGRESSIVE CLEANING: Find the first '{' and the last '}'
                let json_start = raw_json.find('{');
                let json_end = raw_json.rfind('}');
                
                if let (Some(s), Some(e)) = (json_start, json_end) {
                    let clean_json = &raw_json[s..=e];
                    match serde_json::from_str::<Value>(clean_json) {
                        Ok(call) => {
                            if let (Some(name), Some(input)) = (call.get("name").and_then(|v| v.as_str()), call.get("input")) {
                                if let Some(tool) = self.tools.iter().find(|t| t.name() == name) {
                                    let result = tool.execute(input.clone(), &self.root_path).await;
                                    results.push(format!("Tool Result ({}):\n{}", name, result.output));
                                } else {
                                    results.push(format!("Error: Tool '{}' not found", name));
                                }
                            }
                        },
                        Err(e) => {
                            if start_tag == "```tool_call" || clean_json.contains("\"name\":") {
                                results.push(format!("Error parsing tool JSON: {}\nContent: {}", e, clean_json));
                            }
                        }
                    }
                }
            }
            
            current_pos = absolute_start + end_idx + 3;
            if current_pos >= text.len() { break; }
        }

        if results.is_empty() {
            None
        } else {
            Some(results.join("\n\n"))
        }
    }

    fn find_any_start_tag(&self, text: &str, offset: usize, tags: &[&str]) -> Option<(&'static str, usize)> {
        let mut best_match: Option<(&str, usize)> = None;
        
        for tag in tags {
            if let Some(idx) = text[offset..].find(tag) {
                let absolute_idx = offset + idx;
                if best_match.is_none() || absolute_idx < best_match.unwrap().1 {
                    best_match = Some((tag, absolute_idx));
                }
            }
        }
        
        best_match.map(|(t, i)| (match t {
            "```tool_call" => "```tool_call",
            "```json" => "```json",
            _ => "```",
        }, i))
    }

    pub async fn finalize_ai_response(
        &mut self,
        full_response: String,
    ) -> Result<(), ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();
        let mut chat = self
            .chats
            .remove(&active_id)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        chat.add_message(MessageRole::Assistant, &full_response)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
        self.chat_repository
            .save_chat(&chat)
            .await
            .map_err(ChatServiceError::RepositoryError)?;
        self.chats.insert(active_id, chat);
        Ok(())
    }

    pub async fn clear_chat(&mut self) -> Result<(), ChatServiceError> {
        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();
        let mut chat = self
            .chats
            .remove(&active_id)
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        chat.clear();
        self.chat_repository
            .save_chat(&chat)
            .await
            .map_err(ChatServiceError::RepositoryError)?;
        self.chats.insert(active_id, chat);
        Ok(())
    }

    pub fn set_model(&mut self, model: Model) {
        self.current_model = model.clone();
        if let Some(active_id) = self.active_chat_id.clone() {
            if let Some(chat) = self.chats.get_mut(&active_id) {
                chat.set_model(model);
            }
        }
    }

    pub fn current_model(&self) -> &Model {
        &self.current_model
    }

    /// Fetches available models from the provider.
    pub async fn get_available_models(&self) -> Vec<String> {
        self.llm_provider.list_models().await.unwrap_or_default()
    }
}
