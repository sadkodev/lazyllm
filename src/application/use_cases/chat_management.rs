use async_trait::async_trait;
use tracing::{info, warn};
use futures::{Stream, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use thiserror::Error;
use tokio::fs;

use crate::{
    application::ports::llm_provider::LlmProvider,
    application::tool_executor::{ToolExecutor, ToolRequest},
    domain::{agent::{Agent, AgentRegistry}, chat::Chat, message::MessageRole, model::Model, tool::Tool, plan::Plan},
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
    secondary_model: Option<Model>,
    active_chat_id: Option<String>,
    chats: HashMap<String, Chat>,
    root_path: PathBuf,
    master_prompt: Option<String>,
    editor_context: Option<String>,
    agent_registry: AgentRegistry,
    active_agent: Option<String>,
    tool_executor: ToolExecutor,
    current_plan: Option<Plan>,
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
            secondary_model: None,
            active_chat_id: None,
            chats: HashMap::new(),
            root_path: root_path.clone(),
            master_prompt: None,
            editor_context: None,
            agent_registry: AgentRegistry::new(),
            active_agent: None,
            tool_executor: ToolExecutor::new(root_path),
            current_plan: None,
        }
    }

    pub fn set_secondary_model(&mut self, model: Model) {
        self.secondary_model = Some(model);
    }

    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> { self.tool_executor.tools() }


    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.tool_executor.register_tool(tool);
    }

    /// Load agents from the filesystem directory.
    pub fn load_agents(&mut self, agents_dir: &std::path::Path) -> Result<(), String> {
        self.agent_registry = AgentRegistry::load_all(agents_dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Set the active agent by ID (persistent until reset).
    pub fn set_active_agent(&mut self, agent_id: &str) -> Result<(), String> {
        if self.agent_registry.find(agent_id).is_some() {
            self.active_agent = Some(agent_id.to_string());
            Ok(())
        } else {
            Err(format!("Agent '{}' not found", agent_id))
        }
    }

    /// Clear the active agent (return to default orchestrator).
    pub fn clear_active_agent(&mut self) {
        self.active_agent = None;
    }

    /// Get the currently active agent (if any).
    pub fn active_agent(&self) -> Option<&Agent> {
        self.active_agent.as_ref().and_then(|id| self.agent_registry.find(id))
    }

    /// List all available agents.
    pub fn list_agents(&self) -> Vec<&Agent> {
        self.agent_registry.list()
    }

    pub fn agent_registry(&self) -> &AgentRegistry {
        &self.agent_registry
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.master_prompt = Some(prompt);
    }

    pub fn set_editor_context(&mut self, context: String) {
        self.editor_context = Some(context);
    }

    pub fn set_plan(&mut self, plan: Plan) {
        self.current_plan = Some(plan);
    }

    pub fn get_plan(&self) -> Option<&Plan> {
        self.current_plan.as_ref()
    }

    pub fn clear_plan(&mut self) {
        self.current_plan = None;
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

    pub async fn list_models_detailed(&self) -> Result<Vec<crate::application::ports::llm_provider::ModelInfo>, ChatServiceError> {
        self.llm_provider
            .list_models_detailed()
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))
    }

    fn build_conversation_messages(&self, chat: &Chat) -> Vec<crate::domain::llm::LlmMessage> {
        let mut messages = Vec::new();
        let mut system_content = String::new();
        let model_name = self.current_model.name().to_lowercase();
        let is_gemma4 = model_name.contains("gemma4") || model_name.contains("gemma-4");
        let is_small = model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b");
        let max_history = if is_small { 8 } else { 20 };
        if is_gemma4 {
            system_content.push_str("<|think|>\n");
        }
        self.build_constitution_block(&mut system_content);
        self.build_ground_truth_block(&mut system_content);
        self.build_tools_block(&mut system_content);
        self.build_editor_context_block(&mut system_content);
        self.build_agent_role_block(&mut system_content);
        messages.push(crate::domain::llm::LlmMessage {
            role: MessageRole::System,
            content: system_content,
            tool_call_id: None,
            tool_name: None,
        });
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
                tool_call_id: msg.tool_call_id.clone(),
                tool_name: msg.tool_name.clone(),
            });
        }
        messages
    }
    fn build_constitution_block(&self, buf: &mut String) {
        if let Some(ref master) = self.master_prompt {
            buf.push_str(master);
            buf.push_str("\n\n");
        }
    }
    fn build_ground_truth_block(&self, buf: &mut String) {
        let env_state = crate::infrastructure::security::SystemInfo::get_full_environment();
        buf.push_str("## GROUND TRUTH (REALITY):\n");
        buf.push_str(&env_state);
        buf.push_str("\nTrust the data above over your internal training data.\n\n");
    }
        fn build_tools_block(&self, buf: &mut String) {
        let tools = self.tool_executor.tools();
        if tools.is_empty() {
            return;
        }
        buf.push_str("## AVAILABLE TOOLS (with exact input format):\n");
        for tool in tools {
            buf.push_str(&format!("- **{}**: {}\n", tool.name(), tool.description()));

            let schema = tool.input_schema();
            if let Some(properties) = schema.get("properties").and_then(|p| p.as_object()) {
                let required: Vec<&str> = schema
                    .get("required")
                    .and_then(|r| r.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                    .unwrap_or_default();

                buf.push_str("  Fields:\n");
                for (field_name, field_def) in properties.iter() {
                    let is_required = required.iter().any(|r| r == field_name);
                    let typ = field_def.get("type").and_then(|t| t.as_str()).unwrap_or("any");
                    let desc = field_def.get("description").and_then(|d| d.as_str()).unwrap_or("");
                    let req_marker = if is_required { " REQUIRED" } else { " optional" };
                    let mut type_str = typ.to_string();
                    if typ == "array" {
                        if let Some(items) = field_def.get("items") {
                            if let Some(item_type) = items.get("type").and_then(|t| t.as_str()) {
                                type_str = format!("array of {}", item_type);
                            }
                        }
                    }
                    buf.push_str(&format!("    - `{}`:{} ({}) - {}\n",
                        field_name, req_marker, type_str, desc));
                }
            }

            if let Some(example) = Self::build_tool_example(tool.as_ref()) {
                buf.push_str(&format!("  Example: {}\n", example));
            }
        }
        buf.push_str("\n## EXECUTION RULES:\n");
        buf.push_str("- To use a tool, use EXACTLY the field names shown above. Do NOT invent field names.\n");
        buf.push_str("- Tool call format: ```tool_call { \"name\": \"...\", \"input\": {...} }```\n");
        buf.push_str("- CRITICAL: Once you get a tool result, answer the user in natural language.\n");
        buf.push_str("- If the tool returns 'Missing required fields', read the Fields list above and correct your args.\n\n");
    }

    fn build_tool_example(tool: &dyn crate::domain::tool::Tool) -> Option<String> {
        let schema = tool.input_schema();
        let properties = schema.get("properties").and_then(|p| p.as_object())?;
        let mut ex = String::from("{");
        for (field_name, field_def) in properties.iter() {
            let typ = field_def.get("type").and_then(|t| t.as_str()).unwrap_or("any");
            let placeholder = match typ {
                "string" => {
                    let desc = field_def.get("description").and_then(|d| d.as_str()).unwrap_or("");
                    if desc.contains("path") { "/path/to/file".to_string() }
                    else if desc.contains("command") || desc.contains("executable") { "ls".to_string() }
                    else { "\"...\"".to_string() }
                },
                "integer" => "1".to_string(),
                "boolean" => "true".to_string(),
                "object" => "{}".to_string(),
                "array" => "[\"...\"]".to_string(),
                _ => "\"...\"".to_string(),
            };
            ex.push_str(&format!("\"{}\":{},", field_name, placeholder));
        }
        if ex.ends_with(',') {
            ex.pop();
        }
        ex.push('}');
        if !properties.is_empty() {
            Some(format!("tool_call {{\"name\": \"{}\", \"input\": {}}}", tool.name(), ex))
        } else {
            None
        }
    }


    fn build_editor_context_block(&self, buf: &mut String) {
        if let Some(ref editor_ctx) = self.editor_context {
            buf.push_str("## EDITOR CONTEXT (Neovim):\n");
            buf.push_str(editor_ctx);
            buf.push('\n');
        }
    }
    fn build_agent_role_block(&self, buf: &mut String) {
        if let Some(agent) = self.active_agent() {
            buf.push_str("\n=== ROLE DEFINITION ===\n");
            buf.push_str(&agent.render_prompt());
            buf.push_str("\n========================\n");
            buf.push_str("You MUST operate exclusively as the role above. ");
            buf.push_str("Your behavior and tool usage are governed by this role.\n");
        }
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

        let model_name = self.current_model.name().to_string();
        let is_gemma4 = model_name.contains("gemma4") || model_name.contains("gemma-4");

        let context_limit = self.llm_provider.get_context_limit();

        let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
        let estimated_prompt_tokens = (prompt_chars as f32 / 4.0).ceil() as usize;

        let safety_margin = 500;

        let available = context_limit.saturating_sub(estimated_prompt_tokens + safety_margin);
        let max_tokens = available.min(16384).max(512) as u32;

        info!(
            "REQ_BUILD | model={} | msgs={} | prompt_chars={} | prompt_tok_approx={} | ctx_limit={} | max_tok={} | gemma4={}",
            model_name, messages.len(), prompt_chars,
            estimated_prompt_tokens, context_limit, max_tokens, is_gemma4
        );

        let request = crate::domain::llm::LlmRequest {
            messages,
            max_tokens,
            temperature: active_chat.model().temperature(),
        };

        // REQ_BUILD logged above with dynamic max_tokens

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
        
        // Handle potential escaping of backticks
        let clean_text = text.replace("\\`\\`\\`", "```");
        let text = &clean_text;

        // Try to find JSON blocks both with and without backticks
        let tags = ["```tool_call", "```json", "```"];
        let mut current_pos = 0;
        
        let found_with_tags = self.find_any_start_tag(text, current_pos, &tags).is_some();

        if found_with_tags {
            while let Some(start_match) = self.find_any_start_tag(text, current_pos, &tags) {
                let (start_tag, start_idx) = start_match;
                let absolute_start = start_idx + start_tag.len();
                let end_idx = text[absolute_start..].find("```").unwrap_or(text[absolute_start..].len());
                let raw_json = text[absolute_start..absolute_start + end_idx].trim();
                self.process_json_block(raw_json, &mut results).await;
                current_pos = absolute_start + end_idx + 3;
                if current_pos >= text.len() { break; }
            }
        } else {
            // Fallback: If no backticks, try to find any { ... } in the whole text
            if let (Some(s), Some(e)) = (text.find('{'), text.rfind('}')) {
                self.process_json_block(&text[s..=e], &mut results).await;
            }
        }

        if results.is_empty() { None } else { Some(results.join("\n\n")) }
    }

    async fn process_json_block(&self, raw_json: &str, results: &mut Vec<String>) {
        let json_start = raw_json.find('{');
        let json_end = raw_json.rfind('}');
        
        if let (Some(s), Some(e)) = (json_start, json_end) {
            let clean_json = &raw_json[s..=e];
            if let Ok(call) = serde_json::from_str::<Value>(clean_json) {
                // Support Aliases: name/tool and input/parameters
                let name = call.get("name").or_else(|| call.get("tool"))
                    .and_then(|v| v.as_str());
                let input = call.get("input").or_else(|| call.get("parameters"));

                if let (Some(name), Some(input)) = (name, input) {
                    if let Some(result) = self.tool_executor.execute_single(name, input.clone(), None).await {

                    results.push(format!("Tool Result ({}):\n{}", name, result.output));
                    } else {
                        results.push(format!("Error: Tool '{}' not found", name));
                    }
                }
            }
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

    fn strip_thinking_blocks(text: &str) -> (String, usize) {
        let mut result = String::with_capacity(text.len());
        let mut thinking_content = String::new();
        let mut skip = false;
        let mut in_thought = false;
        let mut i = 0;
        let chars: Vec<char> = text.chars().collect();
        while i < chars.len() {
            if i + 11 < chars.len()
                && chars[i..i+11].iter().collect::<String>() == "<|channel|>"
            {
                skip = true;
                in_thought = true;
                i += 11;
                continue;
            }
            if i + 10 < chars.len()
                && chars[i..i+10].iter().collect::<String>() == "<channel|>"
            {
                skip = false;
                in_thought = false;
                i += 10;
                continue;
            }
            if in_thought {
                thinking_content.push(chars[i]);
            }
            if !skip {
                result.push(chars[i]);
            }
            i += 1;
        }
        let removed = text.len().saturating_sub(result.len());
        (result, removed)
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

        let stripped_metrics = full_response
            .lines()
            .filter(|l| !l.starts_with("__OLLAMA_METRICS__:"))
            .collect::<Vec<_>>()
            .join("\n");

        let raw_len = stripped_metrics.len();
        let (cleaned, stripped_chars) = Self::strip_thinking_blocks(&stripped_metrics);
        let clean_len = cleaned.len();
        info!(
            "LLM_FINALIZE | raw={}chars | metrics_stripped={}chars | clean={}chars | thinking_stripped={}chars",
            full_response.len(), raw_len, clean_len, stripped_chars
        );
        let final_response = if clean_len == 0 && stripped_chars > 0 {
            info!("LLM_FINALIZE | EMPTY after stripping — falling back to raw response");
            stripped_metrics
        } else {
            cleaned
        };
        chat.add_message(MessageRole::Assistant, &final_response)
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

    pub fn get_context_limit(&self) -> usize {
        self.llm_provider.get_context_limit()
    }

    pub async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, ChatServiceError> {
        let _model = self.secondary_model.as_ref().unwrap_or(&self.current_model);
        
        let prompt = format!(
            "Instruction: {}\n\nText to analyze:\n---\n{}\n---",
            instruction, text
        );

        let request = crate::domain::llm::LlmRequest {
            messages: vec![crate::domain::llm::LlmMessage {
                role: MessageRole::System,
                content: prompt,
                tool_call_id: None,
                tool_name: None,
            }],
            max_tokens: 1024,
            temperature: 0.3,
        };

        let mut stream = self.llm_provider.generate_response_stream(&request).await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk);
            }
        }
        Ok(output)
    }

    /// Fetches available models from the provider.
    pub async fn get_available_models(&self) -> Vec<String> {
        self.llm_provider.list_models().await.unwrap_or_default()
    }

    /// --- Planning System (Level 2.5) ---

    pub async fn plan(&self, goal: &str) -> Result<Plan, ChatServiceError> {
        let tool_names: Vec<String> = self.tool_executor.tool_names();
        let tools_desc = tool_names.join("\n- ");
        let planning_prompt = format!(
            r#"You are an AI orchestrator. The user wants to achieve this goal:

"{}"

Available tools:
- {}

Create a concrete execution plan. Output ONLY a JSON object in this exact format (no markdown, no explanation):

{{"thought_process": "your reasoning here", "steps": [{{"id": "1", "description": "what to do", "tool": "tool_name or null", "reasoning": "why this step"}}]}}

Rules:
- Each step must be concrete and verifiable.
- Only use tool names from the available list.
- If no tool is needed, use "tool": null.
- "depends_on" is an array of step IDs that must finish before this step runs. Use [] if independent.
- Keep the plan to 3-7 steps.
- thought_process must explain the strategy.
"#,
            goal, tools_desc
        );

        let request = crate::domain::llm::LlmRequest {
            messages: vec![crate::domain::llm::LlmMessage {
                role: MessageRole::System,
                content: planning_prompt,
                tool_call_id: None,
                tool_name: None,
            }],
            max_tokens: 2048,
            temperature: 0.2,
        };

        let mut stream = self.llm_provider.generate_response_stream(&request).await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk);
            }
        }

        let json_start = output.find('{').unwrap_or(0);
        let json_end = output.rfind('}').unwrap_or(output.len().saturating_sub(1));
        if json_start > json_end {
            return Err(ChatServiceError::DomainError("Plan response contained no JSON".to_string()));
        }
        let clean_json = &output[json_start..=json_end];

        #[derive(serde::Deserialize)]
        struct RawPlan { thought_process: String, steps: Vec<RawStep> }
        #[derive(serde::Deserialize)]
        struct RawStep { id: String, description: String, #[serde(default)] tool: Option<String>, reasoning: String, #[serde(default)] depends_on: Vec<String> }

        let raw: RawPlan = serde_json::from_str(clean_json)
            .map_err(|e| ChatServiceError::DomainError(format!("Plan parse error: {}", e)))?;

        let mut plan = Plan::new(goal.to_string(), raw.thought_process);
        for s in raw.steps {
            plan.add_step(s.id, s.description, s.tool, s.reasoning, s.depends_on);
        }
        plan.finalized = true;

        Ok(plan)
    }

    pub async fn execute_plan(&self) -> Result<Vec<(String, String)>, ChatServiceError> {
        let mut results = Vec::new();

        let plan = self.current_plan.as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active plan".to_string()))?;

        let steps_to_run: Vec<crate::domain::plan::PlanStep> = plan.steps.clone();

        for step in steps_to_run {
            let step_id = step.id.clone();
            if let Some(tool_name) = &step.tool {
                if let Some(result) = self.tool_executor.execute_single(tool_name, serde_json::json!({"file": step.description.clone()}), None).await {
                    let outcome = if result.is_error {
                        format!("✗ {}: {}", tool_name, result.output)
                    } else {
                        format!("✓ {}: {}", tool_name, result.output)
                    };
                    results.push((step_id, outcome));
                } else {
                    results.push((step_id, format!("✗ Tool '{}' not found", tool_name)));
                }
            } else {
                let sub_prompt = format!(
                    "Sub-task: {}\nReasoning: {}\n\nComplete this sub-task concisely.",
                    step.description, step.reasoning
                );
                let sub_request = crate::domain::llm::LlmRequest {
                    messages: vec![crate::domain::llm::LlmMessage {
                        role: MessageRole::System,
                        content: sub_prompt,
                        tool_call_id: None,
                        tool_name: None,
                    }],
                    max_tokens: 1024,
                    temperature: 0.3,
                };
                let mut sub_stream = self.llm_provider.generate_response_stream(&sub_request).await
                    .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;
                let mut sub_output = String::new();
                while let Some(chunk_res) = sub_stream.next().await {
                    if let Ok(chunk) = chunk_res {
                        sub_output.push_str(&chunk);
                    }
                }
                results.push((step_id, format!("✓ {}", sub_output)));
            }
        }

        Ok(results)
    }

}
