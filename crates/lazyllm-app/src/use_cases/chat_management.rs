use tracing::info;
use futures::{Stream, StreamExt};
use crate::prompt_builder::{compute_max_tokens, PromptBlocks};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use thiserror::Error;
use tokio::fs;

use lazyllm_llm::provider::LlmProvider;
use crate::tool_executor::ToolExecutor;
use lazyllm_tools::tool_server::ToolServerHandle;
use crate::background::task::BgTask;
use crate::background::embedder::OllamaEmbedder;
use crate::background::retriever::RagRetriever;
use crate::agent_router::{AgentRouter, PipelineType};
use crate::pipeline_executor::PipelineExecutor;
use crate::agent_loop::AgentLoop;
use lazyllm_core::agent::{Agent, AgentRegistry};
use lazyllm_core::skill::{Skill, SkillRegistry, SkillInfo};
use lazyllm_core::chat::Chat;
use lazyllm_core::message::MessageRole;
use lazyllm_core::model::Model;
use lazyllm_core::plan::Plan;
use lazyllm_core::llm::{LlmMessage, ToolDefinition};
use lazyllm_core::sandbox::Sandbox;
use lazyllm_core::events::AppEvent;
use lazyllm_core::permissions::ToolPermissions;
use lazyllm_tools::tool_trait::Tool;
use lazyllm_core::mode::AgentMode;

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

pub struct ChatService {
    pub(crate) llm_provider: Box<dyn LlmProvider + Send + Sync>,
    secondary_providers: std::collections::HashMap<String, Box<dyn LlmProvider + Send + Sync>>,
    chat_repository: Box<dyn lazyllm_storage::types::ChatRepository + Send + Sync>,
    pub(crate) current_model: Model,
    secondary_model: Option<Model>,
    pub(crate) active_chat_id: Option<String>,
    pub(crate) chats: HashMap<String, Chat>,
    root_path: PathBuf,
    #[allow(dead_code)]
    master_prompt: Option<String>,
    prompt_blocks: PromptBlocks,
    agent_registry: AgentRegistry,
    active_agent: Option<String>,
    pub(crate) tool_executor: ToolExecutor,
    tool_server: ToolServerHandle,
    mcp_tool_names: std::sync::Arc<tokio::sync::RwLock<Vec<String>>>,
    mcp_configs: std::sync::Arc<tokio::sync::RwLock<Vec<crate::config::mcp_config::McpServerConfig>>>,
    agent_count_cache: std::sync::Arc<tokio::sync::RwLock<usize>>,
    skill_registry: std::sync::Arc<tokio::sync::RwLock<SkillRegistry>>,
    skill_count_cache: std::sync::Arc<tokio::sync::RwLock<usize>>,
    current_plan: Option<Plan>,
    pub(crate) last_system_prompt_tokens: usize,
    bg_tx: Option<tokio::sync::mpsc::Sender<BgTask>>,
    pub(crate) rag_retriever: Option<RagRetriever>,
    vector_store: Option<Arc<tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>>>,
    embedder: OllamaEmbedder,
    user_profile_ctx: Option<String>,
    agent_router: AgentRouter,
    pipeline_executor: Option<PipelineExecutor>,
    experimental_multi_agent: bool,
    pub(crate) tool_permissions: std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>,
}

impl ChatService {
    pub fn new(
        llm_provider: Box<dyn LlmProvider + Send + Sync>,
        chat_repository: Box<dyn lazyllm_storage::types::ChatRepository + Send + Sync>,
        current_model: Model,
        root_path: PathBuf,
    ) -> Self {
        Self {
            llm_provider,
            secondary_providers: std::collections::HashMap::new(),
            chat_repository,
            current_model,
            secondary_model: None,
            active_chat_id: None,
            chats: HashMap::new(),
            root_path: root_path.clone(),
            master_prompt: None,
            prompt_blocks: PromptBlocks::new(None, root_path.clone()),
            agent_registry: AgentRegistry::new(),
            active_agent: None,
            tool_executor: ToolExecutor::new(root_path.clone()),
            tool_server: ToolServerHandle::empty(),
            mcp_tool_names: std::sync::Arc::new(tokio::sync::RwLock::new(Vec::new())),
            mcp_configs: std::sync::Arc::new(tokio::sync::RwLock::new(Vec::new())),
            agent_count_cache: std::sync::Arc::new(tokio::sync::RwLock::new(1)),
            skill_registry: std::sync::Arc::new(tokio::sync::RwLock::new(SkillRegistry::new())),
            skill_count_cache: std::sync::Arc::new(tokio::sync::RwLock::new(0)),
            current_plan: None,
            last_system_prompt_tokens: 0,
            bg_tx: None,
            rag_retriever: Some(RagRetriever::new()),
            vector_store: None,
            embedder: OllamaEmbedder::new(),
            user_profile_ctx: None,
            agent_router: AgentRouter::new(),
            pipeline_executor: None,
            experimental_multi_agent: false,
            tool_permissions: std::sync::Arc::new(tokio::sync::Mutex::new(ToolPermissions::new())),
        }
    }

    pub fn set_secondary_model(&mut self, model: Model) {
        self.secondary_model = Some(model);
    }

    pub fn attach_background(&mut self, tx: tokio::sync::mpsc::Sender<BgTask>) {
        self.bg_tx = Some(tx);
    }

    pub fn set_user_profile_ctx(&mut self, ctx: String) {
        self.user_profile_ctx = Some(ctx);
    }

    pub fn attach_vector_store(
        &mut self,
        store: Arc<tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>>,
    ) {
        self.vector_store = Some(store);
    }

    pub fn set_tool_permissions(&mut self, perms: std::sync::Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>) {
        self.tool_permissions = perms;
    }

    pub fn enable_multi_agent(&mut self, experimental: bool) {
        self.experimental_multi_agent = experimental;
        if experimental {
            let tool_exec = Arc::new(self.tool_executor.clone());
            let pipeline_exec = PipelineExecutor::new(tool_exec);
            self.pipeline_executor = Some(pipeline_exec);
            tracing::info!("MULTI_AGENT | enabled with PipelineExecutor");
        } else {
            self.pipeline_executor = None;
        }
    }

    pub fn is_multi_agent_enabled(&self) -> bool {
        self.experimental_multi_agent
    }

    pub fn route_message(&self, user_message: &str) -> PipelineType {
        self.agent_router.route(user_message, "")
    }

    pub(crate) fn index_message(&self, session_id: &str, role: MessageRole, content: &str, chat: &Chat) {
        if let Some(ref tx) = self.bg_tx {
            let _ = tx.try_send(BgTask::IndexMessage {
                session_id: session_id.to_string(),
                workspace: String::new(),
                role,
                content: content.to_string(),
                message_index: chat.messages().len().saturating_sub(1),
            });
        }
    }

    pub fn enqueue_index(&self, task: BgTask) {
        if let Some(ref tx) = self.bg_tx {
            let _ = tx.try_send(task);
        }
    }

    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> { self.tool_executor.tools() }
    pub fn tool_server(&self) -> &ToolServerHandle { &self.tool_server }

    pub fn mcp_tool_names_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<Vec<String>>> {
        self.mcp_tool_names.clone()
    }

    pub fn mcp_servers_info(&self) -> Vec<lazyllm_core::events::McpServerItem> {
        let configs = self.mcp_configs.try_read().map(|g| g.clone()).unwrap_or_default();
        let tools = self.mcp_tool_names.try_read().map(|n| n.clone()).unwrap_or_default();
        if configs.is_empty() {
            return vec![];
        }
        configs.into_iter().map(|cfg| {
            lazyllm_core::events::McpServerItem {
                name: cfg.name.clone(),
                transport: cfg.transport.clone(),
                url: cfg.url.clone(),
                connected: !tools.is_empty(),
                tool_count: tools.len(),
            }
        }).collect()
    }

    pub fn mcp_tool_names_list(&self) -> Vec<String> {
        self.mcp_tool_names.try_read().map(|n| n.clone()).unwrap_or_default()
    }

    pub fn mcp_tool_count(&self) -> usize {
        self.mcp_tool_names.try_read().map(|n| n.len()).unwrap_or(0)
    }

    pub fn set_mcp_configs(&self, configs: Vec<crate::config::mcp_config::McpServerConfig>) {
        if let Ok(mut guard) = self.mcp_configs.try_write() {
            *guard = configs;
        }
    }

    pub async fn reconnect_mcp(&self) -> Vec<String> {
        let configs = self.mcp_configs.read().await.clone();
        if configs.is_empty() {
            return vec![];
        }
        {
            let mut names = self.mcp_tool_names.write().await;
            names.clear();
        }
        let manager = crate::mcp_client::McpClientManager::new(
            self.tool_server.clone(),
            self.mcp_tool_names.clone(),
        );
        manager.connect_all_now(&configs).await;
        self.mcp_tool_names.read().await.clone()
    }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.tool_executor.register_tool(tool.clone());
        // Queue the async add — will complete on next yield point
        // (tokio::spawn is fine here since register_tool is called during init, not hot path)
        let handle = self.tool_server.clone();
        tokio::spawn(async move { handle.add_tool(tool).await });
    }

    pub fn load_agents(&mut self, agents_dir: &std::path::Path) -> Result<(), String> {
        self.agent_registry = AgentRegistry::load_all(agents_dir).map_err(|e| e.to_string())?;
        self.refresh_agent_count();
        Ok(())
    }

    pub fn set_active_agent(&mut self, agent_id: &str) -> Result<(), String> {
        if self.agent_registry.find(agent_id).is_some() {
            self.active_agent = Some(agent_id.to_string());
            Ok(())
        } else {
            Err(format!("Agent '{}' not found", agent_id))
        }
    }

    pub fn clear_active_agent(&mut self) {
        self.active_agent = None;
    }

    pub fn active_agent(&self) -> Option<&Agent> {
        self.active_agent.as_ref().and_then(|id| self.agent_registry.find(id))
    }

    pub fn list_agents(&self) -> Vec<&Agent> {
        self.agent_registry.list()
    }

    pub fn agent_registry(&self) -> &AgentRegistry {
        &self.agent_registry
    }

    pub fn agent_count_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<usize>> {
        self.agent_count_cache.clone()
    }

    pub fn refresh_agent_count(&self) {
        let count = self.agent_registry.list().len();
        if let Ok(mut guard) = self.agent_count_cache.try_write() {
            *guard = count;
        }
    }

    pub fn load_skills(&mut self, project_root: &std::path::Path) -> Result<(), String> {
        let new_registry = SkillRegistry::load_all(project_root).map_err(|e| e.to_string())?;
        if let Ok(mut guard) = self.skill_registry.try_write() { *guard = new_registry.clone(); }
        self.prompt_blocks.set_skills_listing(new_registry.render_listing());
        self.refresh_skill_count();
        Ok(())
    }

    pub async fn load_skills_async(&mut self, project_root: &std::path::Path) -> Result<(), String> {
        let new_registry = SkillRegistry::load_all(project_root).map_err(|e| e.to_string())?;
        *self.skill_registry.write().await = new_registry.clone();
        self.prompt_blocks.set_skills_listing(new_registry.render_listing());
        self.refresh_skill_count();
        Ok(())
    }

    pub fn skill_registry(&self) -> &std::sync::Arc<tokio::sync::RwLock<SkillRegistry>> {
        &self.skill_registry
    }

    pub fn skill_registry_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<SkillRegistry>> {
        self.skill_registry.clone()
    }

    pub fn list_skills(&self) -> Vec<Skill> {
        if let Ok(reg) = self.skill_registry.try_read() {
            reg.list().into_iter().cloned().collect()
        } else {
            Vec::new()
        }
    }

    pub fn skill_infos(&self) -> Vec<SkillInfo> {
        if let Ok(reg) = self.skill_registry.try_read() {
            reg.skill_infos()
        } else {
            Vec::new()
        }
    }

    pub fn skill_count_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<usize>> {
        self.skill_count_cache.clone()
    }

    pub fn refresh_skill_count(&self) {
        let count = if let Ok(reg) = self.skill_registry.try_read() {
            reg.count()
        } else {
            0
        };
        if let Ok(mut guard) = self.skill_count_cache.try_write() {
            *guard = count;
        }
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.prompt_blocks.set_master_prompt(prompt);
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

    pub fn set_provider(&mut self, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.llm_provider = provider;
    }

    /// Register a named provider for later activation.
    pub fn register_provider(&mut self, name: &str, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.secondary_providers.insert(name.to_string(), provider);
    }

    /// Switch the active provider to a registered one.
    /// The current provider is saved back into the registry.
    pub fn switch_provider(&mut self, name: &str) -> Result<(), String> {
        let current_name = self.llm_provider_name().to_string();
        let new_provider = self.secondary_providers.remove(name)
            .ok_or_else(|| format!("Provider '{}' not registered", name))?;
        let old_provider = std::mem::replace(&mut self.llm_provider, new_provider);
        self.secondary_providers.insert(current_name, old_provider);
        Ok(())
    }

    /// List all registered provider names.
    pub fn provider_names(&self) -> Vec<&String> {
        self.secondary_providers.keys().collect()
    }

    /// Return the name of the currently active provider.
    pub fn llm_provider_name(&self) -> &str {
        "default"
    }

    /// Return how many providers are registered.
    pub fn provider_count(&self) -> usize {
        self.secondary_providers.len() + 1
    }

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
        self.warm_cache().await;
        Ok(())
    }

    pub(crate) async fn process_mentions(&self, content: &str) -> String {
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

    pub async fn list_models_detailed(&self) -> Result<Vec<lazyllm_core::events::ModelInfo>, ChatServiceError> {
        self.llm_provider
            .list_models_detailed()
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))
    }

    pub(crate) async fn build_conversation_messages(&self, chat: &Chat, agent_mode: AgentMode) -> Result<(Vec<lazyllm_core::llm::LlmMessage>, usize), ChatServiceError> {
        let mut messages = Vec::new();
        let mut system_content = String::new();
        let model_name = self.current_model.name().to_lowercase();
        let is_gemma4 = model_name.contains("gemma4") || model_name.contains("gemma-4");
        let context_limit = self.llm_provider.get_context_limit();
        let is_small = model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b")
            || (context_limit > 0 && context_limit <= 16384);
        let max_history = if is_small { 6 } else { 16 };

        if is_gemma4 {
            system_content.push_str("<|think|>\n");
        }

        if is_small {
            system_content.push_str("# Identity
You are lazyllm-cli, an autonomous coding agent. You execute tasks end-to-end.

# Rules
- shell_command for ANY shell operation. Never write commands in ```bash blocks.
- read_file for reading files. write_file / replace_in_file for editing.
- Do NOT simulate. Do NOT ask permission for each step. Take initiative.
- For multi-step tasks, call the tasks tool to track your plan.

# Explore first
tree -I 'node_modules|.git|dist|target' -L 3, then ls. Never guess file paths.
Source is in src/. Never search in dist/, build/, target/, node_modules/.

# Output
End with 1-2 bullets: what you did, what changed.

");
            // Small models still get ground truth -- they need PWD
            // Read PWD fresh on every call (not cached from session init)
            let env_state = crate::security::system_info::SystemInfo::get_full_environment();
            let pwd = std::env::current_dir()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| self.root_path.to_string_lossy().to_string());
            system_content.push_str(&format!("\n## ENV\nPWD: {}\n{}\n", pwd, &env_state));
        } else {
            system_content.push_str("# Identity
You are lazyllm, an autonomous coding agent. You execute tasks end-to-end without asking for confirmation at every step.

# Task contract
The user gave you a task. Your job:
1. Understand what they want (read code, search, ask only if truly unclear)
2. Form a plan internally. For complex tasks (>3 steps), use the tasks tool to track it.
3. Execute using tools.
4. Verify your work (cargo check, test, grep for expected output).
5. Report what changed.

You do NOT ask the user for permission at each step. You do NOT summarize prematurely. You do NOT stop at the first sign of progress -- verify and complete.

# Tool discipline
- shell_command for ANY shell operation. Never write commands in ```bash blocks or with $ prefix.
- read_file for reading files. Never use cat/head/less via shell.
- write_file / replace_in_file for edits.
- Only call tools that are listed in your available tools. If a tool name is not in your tool list, it does NOT exist.

# Explore First
Before searching or editing, use shell_command to run: tree -I 'node_modules|.git|dist|target' -L 3
Never guess file locations. Source is in src/, lib/, app/ -- not in dist/, build/, target/.

# Iteration
- Take as many tool calls as needed. Don't artificially limit yourself.
- If a tool fails, try a different approach. Don't repeat the same call 3 times.
- If you've explored enough, take action. If you need to read more, read more.
- For complex tasks, use the tasks tool to track sub-tasks. Mark them as you go.

# Output
When done, give a concise summary. Bullet points. What changed, where, why.
");
            self.build_constitution_block(&mut system_content);
            self.prompt_blocks.project_context(&mut system_content);
            if context_limit >= 8192 {
                self.build_ground_truth_block(&mut system_content);
            }
            self.build_agent_role_block(&mut system_content);
            self.build_skills_block(&mut system_content);
            self.build_mode_block(&mut system_content, agent_mode);
        }

        if let Some(ref profile_ctx) = self.user_profile_ctx {
            if !profile_ctx.is_empty() {
                system_content.push_str("\n## USER CONTEXT (learned from your work):\n");
                system_content.push_str(profile_ctx);
                system_content.push('\n');
            }
        }

        let system_prompt_tokens = (system_content.len() as f32 / 4.0).ceil() as usize;
        let sys_len = system_content.len();

        messages.push(lazyllm_core::llm::LlmMessage {
            role: MessageRole::System,
            content: system_content,
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });

        // Mode-change notification: if the chat was last used in a different mode,
        // inject a [MODE CHANGED] system message so the model knows the context has
        // shifted. Without this, the model persists in the old mode's voice because
        // the persistent history contains messages generated under the old mode.
        if let Some(prev_mode) = chat.last_mode() {
            if prev_mode != agent_mode {
                let mode_change_msg = format!(
                    "[MODE CHANGED] The user has switched the agent mode from {} to {}. The system prompt above reflects the new mode. Previous messages in this conversation were generated under the old mode ({}) and may not follow current instructions. Respond according to the new mode's tools, persona, and rules from this point forward.",
                    mode_label(prev_mode),
                    mode_label(agent_mode),
                    mode_label(prev_mode),
                );
                messages.push(lazyllm_core::llm::LlmMessage {
                    role: MessageRole::System,
                    content: mode_change_msg,
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: None,
                });
            }
        }

        let history = chat.messages();
        let mut skip = if history.len() > max_history {
            history.len() - max_history
        } else {
            0
        };
        // Round skip down to avoid orphaning Tool messages from their Assistant call
        if skip > 0 {
            let trimmed = &history[skip..];
            // If first message is a Tool result, skip back to include its Assistant call
            if let Some(first) = trimmed.first() {
                if first.role() == &MessageRole::Tool {
                    // Walk back to find the preceding Assistant with tool_calls
                    for j in (0..skip).rev() {
                        if history[j].role() == &MessageRole::Assistant {
                            skip = j;
                            break;
                        }
                    }
                }
            }
        }
        const TOOL_RESULT_BUDGET: usize = 10_000;
        const TOOL_RESULT_MAX_PER_MSG: usize = 2_000;
        const DEDUP_MIN_LEN: usize = 100;
        let mut tool_budget_used: usize = 0;
        let history_slice = &history[skip..];
        let last_idx = history_slice.len().saturating_sub(1);

        let tool_msg_indices: Vec<usize> = history_slice.iter().enumerate()
            .filter(|(_, m)| m.role() == &MessageRole::Tool)
            .map(|(i, _)| i)
            .collect();
        let mut collapsed: std::collections::HashSet<usize> = std::collections::HashSet::new();
        {
            let mut seen_prefixes: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for &idx in &tool_msg_indices {
                if collapsed.contains(&idx) { continue; }
                let content = history_slice[idx].content();
                if content.len() < DEDUP_MIN_LEN { continue; }
                let prefix = &content[..content.ceil_char_boundary(DEDUP_MIN_LEN.min(content.len()))];
                let _hash = format!("{}:{}", idx, prefix);
                if let Some(&prev_idx) = seen_prefixes.get(&format!("{}", prefix)) {
                    // Mark the earlier one as collapsed (keep the latest)
                    collapsed.insert(prev_idx);
                }
                seen_prefixes.insert(prefix.to_string(), idx);
            }
        }

        for (i, msg) in history_slice.iter().enumerate() {
            let is_recent = i >= last_idx.saturating_sub(2);
            let content = match msg.role() {
                MessageRole::Tool => {
                    let raw = msg.content();
                    if collapsed.contains(&i) && !is_recent {
                        format!("[Duplicate tool result omitted — see later output]")
                    } else if is_recent {
                        raw.to_string()
                    } else if raw.len() > TOOL_RESULT_MAX_PER_MSG {
                        let truncated = format!(
                            "{}\n[...truncated {} chars, use read_file to inspect]",
                            &raw[..raw.ceil_char_boundary(TOOL_RESULT_MAX_PER_MSG)],
                            raw.len().saturating_sub(TOOL_RESULT_MAX_PER_MSG)
                        );
                        truncated
                    } else {
                        raw.to_string()
                    }
                }
                MessageRole::Assistant => {
                    let raw = msg.content();
                    if !is_recent && raw.contains("<thinking>") {
                        lazyllm_core::text_utils::strip_thinking_blocks(raw).0
                    } else {
                        raw.to_string()
                    }
                }
                _ => msg.content().to_string(),
            };
            // Only apply budget to tool results that are NOT recent (last 4 always kept)
            let always_keep = i >= last_idx.saturating_sub(4);
            let final_content = if msg.role() == &MessageRole::Tool && !is_recent && !always_keep {
                let content_len = content.len();
                if tool_budget_used + content_len > TOOL_RESULT_BUDGET {
                    let remaining = TOOL_RESULT_BUDGET.saturating_sub(tool_budget_used);
                    if remaining > 200 {
                        format!("{}\n[...budget exceeded]", &content[..content.ceil_char_boundary(remaining)])
                    } else {
                        "[Tool result omitted to save context]".to_string()
                    }
                } else {
                    tool_budget_used += content_len;
                    content
                }
            } else {
                content
            };
            messages.push(lazyllm_core::llm::LlmMessage {
                role: msg.role().clone(),
                content: final_content,
                tool_call_id: msg.tool_call_id.clone(),
                tool_name: msg.tool_name.clone(),
                tool_calls: None,
            });
        }
        {
            let history_len: usize = history_slice.iter().map(|m| m.content().len()).sum();
            let total_prompt_chars = sys_len + history_len;
            info!(
                "PROMPT_BUDGET | sys={}chars/~{}tok | history={}msgs/{}chars | total={}chars | max_history={} | tool_budget={}/{} | dedup_collapsed={}",
                sys_len, system_prompt_tokens,
                history_slice.len(), history_len,
                total_prompt_chars,
                max_history,
                tool_budget_used, TOOL_RESULT_BUDGET,
                collapsed.len()
            );
        }
        if let (Some(retriever), Some(store)) = (
            self.rag_retriever.as_ref(),
            self.vector_store.as_ref(),
        ) {
            let recent_user: Vec<&str> = history.iter()
                .rev()
                .take(5)
                .filter(|m| m.role == MessageRole::User)
                .map(|m| m.content())
                .collect();
            if !recent_user.is_empty() {
                let query = recent_user.join(" ");
                match retriever.retrieve(&query, store, &self.embedder, 3).await {
                    Ok(results) if !results.is_empty() => {
                        tracing::info!("RAG_RETRIEVED | query_chars={} | hits={}", query.len(), results.len());
                        let mut rag_block = format!("
## RELEVANT PAST CONTEXT (from previous conversations):
");
                        for (i, r) in results.iter().take(3).enumerate() {
                            rag_block.push_str(&format!("{}) {}
", i + 1, &r.text[..r.text.len().min(300)]));
                        }
                        if let Some(first) = messages.first_mut() {
                            if first.role == MessageRole::System {
                                first.content.push_str(&rag_block);
                            }
                        }
                    }
                    Ok(_) => tracing::debug!("RAG_NO_HITS | query='{}'", &query[..query.len().min(40)]),
                    Err(e) => tracing::warn!("RAG_RETRIEVE_ERR | {}", e),
                }
            }
        }

        Ok((messages, system_prompt_tokens))
    }
    fn build_constitution_block(&self, buf: &mut String) { self.prompt_blocks.constitution(buf); }
    fn build_ground_truth_block(&self, buf: &mut String) { self.prompt_blocks.ground_truth(buf); }

    fn build_agent_role_block(&self, buf: &mut String) { self.prompt_blocks.agent_role(buf, self.active_agent()); }


    fn build_skills_block(&self, buf: &mut String) { self.prompt_blocks.skills(buf); }

    fn build_mode_block(&self, buf: &mut String, mode: AgentMode) { self.prompt_blocks.mode(buf, mode); }


    /// Sends a user message and streams the LLM response.
    /// Returns a stream of content strings for backward compatibility with
    /// internal callers (analyze_text, plan, agents).
    pub async fn send_message_stream(
        &mut self,
        content: impl Into<String>,
        role: MessageRole,
    ) -> Result<
        std::pin::Pin<Box<dyn Stream<Item = Result<String, ChatServiceError>> + Send>>,
        ChatServiceError,
    > {
        let original_content = content.into();

        let active_id = self
            .active_chat_id
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?
            .clone();

        let mut active_chat = self
            .chats
            .get(&active_id)
            .cloned()
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        active_chat
            .add_message(role.clone(), &original_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        self.index_message(&active_id, role.clone(), &original_content, &active_chat);

        if role == MessageRole::User {
            if self.rag_retriever.is_some() {
                tracing::info!("RAG_RETRIEVE | user_message_chars={}", original_content.len());
            }
        }

        let (mut messages, system_tokens) = self.build_conversation_messages(&active_chat, AgentMode::None).await?;
        self.last_system_prompt_tokens = system_tokens;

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
        let is_small = model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b");
        let context_limit = self.llm_provider.get_context_limit();
        let _system_prompt_tokens = self.last_system_prompt_tokens;
        let max_tokens = compute_max_tokens(&messages, context_limit);

        let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
        info!(
            "REQ_BUILD | model={} | msgs={} | prompt_chars={} | ctx_limit={} | max_tok={} | gemma4={}",
            model_name, messages.len(), prompt_chars,
            context_limit, max_tokens, is_gemma4
        );

        // Tools are always available in chat mode too — the model can choose
        // not to use them. Removing the is_small gate prevents models like
        // qwen3:4b from simulating commands in text when they can't call tools.
        let tool_definitions = self.get_tool_definitions();

        let request = lazyllm_core::llm::LlmRequest {
            messages,
            max_tokens,
            temperature: active_chat.model().temperature(),
            tools: if tool_definitions.is_empty() { None } else { Some(tool_definitions) },
            tool_choice: None,
        thinking: true,
        };

        self.chats.insert(active_id, active_chat);

        let llm_stream = self
            .llm_provider
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        Ok(Box::pin(llm_stream.map(
            move |chunk_result| match chunk_result {
                Ok(chunk) => Ok(chunk.content),
                Err(e) => Err(ChatServiceError::ProviderError(e.to_string())),
            },
        )))
    }

    /// Run the full agent loop: stream LLM response, handle tool calls, iterate.
    /// This is the primary entry point for user-facing chat.
    /// Returns final response content and token counts.
    pub async fn run_agent_loop(
        &mut self,
        user_content: &str,
        event_tx: tokio::sync::mpsc::Sender<AppEvent>,
        agent_mode: AgentMode,
        cancel_token: Option<tokio_util::sync::CancellationToken>,
    ) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
        crate::use_cases::agent_loop_orchestrator::run_agent_loop(self, user_content, event_tx, agent_mode, cancel_token).await
    }



    /// Run a simple chat completion — no tools, no agent_loop.
    /// Delegates to chat_session_orchestrator — logic lives there.
    pub async fn run_chat(
        &mut self,
        user_content: &str,
        event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    ) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
        crate::use_cases::chat_session_orchestrator::run_chat(self, user_content, event_tx).await
    }

    /// Execute a tool by name directly (for manual/user-approved actions).
    pub async fn execute_tool_by_name(&self, tool_name: &str, input: &str) -> Option<lazyllm_tools::tool_trait::ToolResult> {
        let parsed_input: serde_json::Value = serde_json::from_str(input)
            .unwrap_or(serde_json::json!({}));
        self.tool_executor.execute_single(tool_name, parsed_input, None).await
    }

    /// Get tool definitions for the Ollama native tool calling API.
    pub fn get_tool_definitions(&self) -> Vec<ToolDefinition> {
        // Use tool_server for definitions — it's the shared source of truth
        // Fall back to tool_executor for synchronous reads during init
        self.tool_executor.tools().iter().map(|t| ToolDefinition {
            name: t.name().to_string(),
            description: t.description().to_string(),
            parameters: t.input_schema(),
        }).collect()
    }

    /// Finalize AI response — strips thinking blocks, persists to chat.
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
            .get(&active_id)
            .cloned()
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        let (cleaned, stripped_chars) = lazyllm_core::text_utils::strip_thinking_blocks(&full_response);
        let clean_len = cleaned.len();
        info!(
            "LLM_FINALIZE | raw={}chars | clean={}chars | thinking_stripped={}chars",
            full_response.len(), clean_len, stripped_chars
        );
        let final_response = if clean_len == 0 && stripped_chars > 0 {
            info!("LLM_FINALIZE | EMPTY after stripping — falling back to raw response");
            full_response
        } else {
            cleaned
        };
        chat.add_message(MessageRole::Assistant, &final_response)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        self.enqueue_index(BgTask::IndexMessage {
            session_id: active_id.clone(),
            workspace: String::new(),
            role: MessageRole::Assistant,
            content: final_response.clone(),
            message_index: chat.messages().len().saturating_sub(1),
        });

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
            .get(&active_id)
            .cloned()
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

    pub async fn warm_cache(&self) {
        self.llm_provider.warm_cache().await;
    }

    pub async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, ChatServiceError> {
        let _model = self.secondary_model.as_ref().unwrap_or(&self.current_model);
        
        let prompt = format!(
            "Instruction: {}\n\nText to analyze:\n---\n{}\n---",
            instruction, text
        );

        let request = lazyllm_core::llm::LlmRequest {
            messages: vec![lazyllm_core::llm::LlmMessage {
                role: MessageRole::System,
                content: prompt,
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            }],
            max_tokens: 1024,
            temperature: 0.3,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let mut stream = self.llm_provider.generate_response_stream(&request).await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
            }
        }
        Ok(output)
    }

    pub async fn get_available_models(&self) -> Vec<String> {
        self.llm_provider.list_models().await.unwrap_or_default()
    }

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

        let request = lazyllm_core::llm::LlmRequest {
            messages: vec![lazyllm_core::llm::LlmMessage {
                role: MessageRole::System,
                content: planning_prompt,
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            }],
            max_tokens: 2048,
            temperature: 0.2,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let mut stream = self.llm_provider.generate_response_stream(&request).await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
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

        let steps_to_run: Vec<lazyllm_core::plan::PlanStep> = plan.steps.clone();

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
                let sub_request = lazyllm_core::llm::LlmRequest {
                    messages: vec![lazyllm_core::llm::LlmMessage {
                        role: MessageRole::System,
                        content: sub_prompt,
                        tool_call_id: None,
                        tool_name: None,
                        tool_calls: None,
                    }],
                    max_tokens: 1024,
                    temperature: 0.3,
                    tools: None,
                    tool_choice: None,
                thinking: true,
                };
                let mut sub_stream = self.llm_provider.generate_response_stream(&sub_request).await
                    .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;
                let mut sub_output = String::new();
                while let Some(chunk_res) = sub_stream.next().await {
                    if let Ok(chunk) = chunk_res {
                        sub_output.push_str(&chunk.content);
                    }
                }
                results.push((step_id, format!("✓ {}", sub_output)));
            }
        }

        Ok(results)
    }
}

#[async_trait::async_trait]
impl lazyllm_tools::tool_trait::BackgroundClient for ChatService {
    async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, String> {
        ChatService::analyze_text(self, text, instruction)
            .await
            .map_err(|e| e.to_string())
    }
}



pub struct BackgroundClientAdapter {
    chat_service: std::sync::Arc<tokio::sync::Mutex<ChatService>>,
}

impl BackgroundClientAdapter {
    pub fn new(chat_service: std::sync::Arc<tokio::sync::Mutex<ChatService>>) -> Self {
        Self { chat_service }
    }
}

#[async_trait::async_trait]
impl lazyllm_tools::tool_trait::BackgroundClient for BackgroundClientAdapter {
    async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, String> {
        self.chat_service.lock().await.analyze_text(text, instruction)
            .await
            .map_err(|e| e.to_string())
    }
}

/// Human-readable label for an AgentMode, used in [MODE CHANGED] notifications.
fn mode_label(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::None => "CHAT",
        AgentMode::Plan => "PLAN",
        AgentMode::Build => "BUILD",
        AgentMode::Explore => "EXPLORE",
    }
}


#[cfg(test)]
mod mode_change_tests {
    //! Tests for the [MODE CHANGED] notification injected into conversation
    //! history when the user switches between Plan/Build/Explore.

    use super::*;
    use lazyllm_core::chat::Chat;
    use lazyllm_llm::provider::LlmProvider;
    use lazyllm_core::message::MessageRole;
    use lazyllm_core::mode::AgentMode;
    use lazyllm_storage::in_memory::InMemoryChatRepository;
    use lazyllm_storage::types::ChatRepository;
    use lazyllm_core::model::Model;

    fn build_test_service() -> ChatService {
        // Use a stub LLM provider - it won't actually be called in these tests.
        // We just need build_conversation_messages which doesn't hit the network.
        struct StubProvider;
        #[async_trait::async_trait]
        impl lazyllm_llm::provider::LlmProvider for StubProvider {
            async fn generate_response_stream(
                &self,
                _request: &lazyllm_core::llm::LlmRequest,
            ) -> Result<
                std::pin::Pin<Box<dyn futures::Stream<Item = Result<lazyllm_core::llm::StreamChunk, lazyllm_core::llm::LlmError>> + Send>>,
                lazyllm_core::llm::LlmError,
            > {
                unimplemented!()
            }
            async fn generate_status(&self) -> Result<lazyllm_llm::provider::StatusLLM, lazyllm_core::llm::LlmError> {
                unimplemented!()
            }
            async fn list_models(&self) -> Result<Vec<String>, lazyllm_core::llm::LlmError> {
                unimplemented!()
            }
            async fn list_models_detailed(&self) -> Result<Vec<lazyllm_core::events::ModelInfo>, lazyllm_core::llm::LlmError> {
                unimplemented!()
            }
        }

        let provider: Box<dyn lazyllm_llm::provider::LlmProvider + Send + Sync> = Box::new(StubProvider);
        let repo: Box<dyn ChatRepository + Send + Sync> = Box::new(InMemoryChatRepository::new());
        let model = Model::new("test", lazyllm_core::model::ModelProvider::Ollama).unwrap();

        ChatService::new(provider, repo, model, std::path::PathBuf::from("."))
    }

    #[tokio::test]
    async fn mode_change_injects_system_notification() {
        let svc = build_test_service();
        let mut chat = Chat::new("test-1");

        // Simulate: previous run was in PLAN mode
        chat.add_message(MessageRole::User, "Find auth function").unwrap();
        chat.add_message(MessageRole::Assistant, "Searching...").unwrap();
        chat.set_last_mode(AgentMode::Plan);

        // Now user switches to BUILD mode
        chat.add_message(MessageRole::User, "Add /logout").unwrap();

        let (messages, _tokens) = svc
            .build_conversation_messages(&chat, AgentMode::Build)
            .await
            .unwrap();

        // Find [MODE CHANGED] message
        let mode_change = messages.iter().find(|m| {
            m.role == MessageRole::System
                && m.content.contains("[MODE CHANGED]")
                && m.content.contains("PLAN")
                && m.content.contains("BUILD")
        });

        assert!(
            mode_change.is_some(),
            "Expected [MODE CHANGED] system message after Plan -> Build switch. \
             Got {} system messages: {:?}",
            messages.iter().filter(|m| m.role == MessageRole::System).count(),
            messages
                .iter()
                .filter(|m| m.role == MessageRole::System)
                .map(|m| &m.content[..m.content.len().min(100)])
                .collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn same_mode_does_not_inject() {
        let svc = build_test_service();
        let mut chat = Chat::new("test-2");

        // All CHAT mode
        chat.add_message(MessageRole::User, "Hi").unwrap();
        chat.add_message(MessageRole::Assistant, "Hello!").unwrap();
        chat.set_last_mode(AgentMode::None);
        chat.add_message(MessageRole::User, "How are you?").unwrap();

        let (messages, _tokens) = svc
            .build_conversation_messages(&chat, AgentMode::None)
            .await
            .unwrap();

        let has_mode_change = messages
            .iter()
            .any(|m| m.role == MessageRole::System && m.content.contains("[MODE CHANGED]"));
        assert!(!has_mode_change, "Same mode should NOT inject [MODE CHANGED]");
    }

    #[tokio::test]
    async fn first_run_does_not_inject() {
        let svc = build_test_service();
        let mut chat = Chat::new("test-3");
        // last_mode is None
        chat.add_message(MessageRole::User, "Hello").unwrap();

        let (messages, _tokens) = svc
            .build_conversation_messages(&chat, AgentMode::Plan)
            .await
            .unwrap();

        let has_mode_change = messages
            .iter()
            .any(|m| m.role == MessageRole::System && m.content.contains("[MODE CHANGED]"));
        assert!(!has_mode_change, "First run (last_mode=None) should NOT inject [MODE CHANGED]");
    }


    /// Reproduces the exact bug scenario: Plan -> Build -> Explore transitions.
    /// Before the fix, the model would continue in the old mode's voice because
    /// the chat history was not modified when switching between coding modes
    /// (all share `session_type() == "coding"`).
    #[tokio::test]
    async fn mode_cycle_in_plan_build_explore() {
        let svc = build_test_service();
        let mut chat = Chat::new("scenario");

        // 1. First message in PLAN mode
        chat.add_message(MessageRole::User, "Search for auth code").unwrap();
        chat.add_message(MessageRole::Assistant, "Searching the codebase...").unwrap();
        chat.set_last_mode(AgentMode::Plan);

        // 2. Switch to BUILD mode
        let (messages, _) = svc
            .build_conversation_messages(&chat, AgentMode::Build)
            .await
            .unwrap();
        let has_plan_to_build = messages.iter().any(|m| {
            m.role == MessageRole::System
                && m.content.contains("[MODE CHANGED]")
                && m.content.contains("PLAN")
                && m.content.contains("BUILD")
        });
        assert!(has_plan_to_build, "Plan -> Build should inject [MODE CHANGED]");

        // Simulate that the build turn completed
        chat.add_message(MessageRole::User, "Now add the /logout endpoint").unwrap();
        chat.add_message(MessageRole::Assistant, "Adding the endpoint...").unwrap();
        chat.set_last_mode(AgentMode::Build);

        // 3. Switch to EXPLORE mode (this is the bug case from the screenshot)
        let (messages, _) = svc
            .build_conversation_messages(&chat, AgentMode::Explore)
            .await
            .unwrap();
        let has_build_to_explore = messages.iter().any(|m| {
            m.role == MessageRole::System
                && m.content.contains("[MODE CHANGED]")
                && m.content.contains("BUILD")
                && m.content.contains("EXPLORE")
        });
        assert!(has_build_to_explore, "Build -> Explore should inject [MODE CHANGED]");

        // Simulate explore turn
        chat.add_message(MessageRole::User, "Find usages of logout").unwrap();
        chat.add_message(MessageRole::Assistant, "Searching...").unwrap();
        chat.set_last_mode(AgentMode::Explore);

        // 4. Switch back to CHAT (None)
        let (messages, _) = svc
            .build_conversation_messages(&chat, AgentMode::None)
            .await
            .unwrap();
        let has_explore_to_chat = messages.iter().any(|m| {
            m.role == MessageRole::System
                && m.content.contains("[MODE CHANGED]")
                && m.content.contains("EXPLORE")
                && m.content.contains("CHAT")
        });
        assert!(has_explore_to_chat, "Explore -> Chat should inject [MODE CHANGED]");
    }

    #[test]
    fn mode_label_returns_correct_strings() {
        assert_eq!(mode_label(AgentMode::None), "CHAT");
        assert_eq!(mode_label(AgentMode::Plan), "PLAN");
        assert_eq!(mode_label(AgentMode::Build), "BUILD");
        assert_eq!(mode_label(AgentMode::Explore), "EXPLORE");
    }
}

#[cfg(test)]
mod agent_prompt_tests {
    //! Tests for the dual agent prompt (Nivel 1).

    use super::*;
    use lazyllm_core::chat::Chat;
    use lazyllm_core::message::MessageRole;
    use lazyllm_core::mode::AgentMode;
    use lazyllm_storage::in_memory::InMemoryChatRepository;
    use lazyllm_storage::types::ChatRepository;
    use lazyllm_core::model::Model;
    use std::sync::Arc;
    use lazyllm_llm::provider::StatusLLM;
    use lazyllm_core::events::ModelInfo;
    use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};
    use std::pin::Pin;
    use futures::Stream;

    struct StubProvider;
    #[async_trait::async_trait]
    impl lazyllm_llm::provider::LlmProvider for StubProvider {
        fn get_context_limit(&self) -> usize {
            // Return a large value to test the !is_small branch
            32768
        }
        async fn generate_response_stream(
            &self,
            _request: &LlmRequest,
        ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
            unimplemented!()
        }
        async fn generate_status(&self) -> Result<StatusLLM, LlmError> {
            unimplemented!()
        }
        async fn list_models(&self) -> Result<Vec<String>, LlmError> {
            unimplemented!()
        }
        async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
            unimplemented!()
        }
    }

    fn build_test_service(model_name: &str) -> (ChatService, Chat) {
        // StubProvider returns 4096 context by default. For large-model test, use a 70b-style name.
        let _ = model_name;
        let provider: Box<dyn lazyllm_llm::provider::LlmProvider + Send + Sync> = Box::new(StubProvider);
        let repo: Box<dyn ChatRepository + Send + Sync> = Box::new(InMemoryChatRepository::new());
        let model = Model::new(model_name, lazyllm_core::model::ModelProvider::Ollama).unwrap();
        let svc = ChatService::new(provider, repo, model, std::path::PathBuf::from("."));
        let chat = Chat::new("test-agent-prompt");
        (svc, chat)
    }

    #[tokio::test]
    async fn small_model_prompt_is_compact() {
        let (svc, chat) = build_test_service("qwen3:4b");
        let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
        let system = &messages[0].content;
        assert!(system.contains("lazyllm-cli"), "Small model prompt should mention 'lazyllm-cli'");
        assert!(system.contains("autonomous coding agent"), "Should have agent identity");
        // Small prompt should be more compact than the full one
        assert!(system.len() < 1500, "Small prompt should be < 1500 chars, got {}", system.len());
    }

    #[tokio::test]
    async fn large_model_prompt_has_task_contract() {
        let (svc, chat) = build_test_service("llama-70b-cloud");
        let (messages, _tokens) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
        let system = &messages[0].content;
        assert!(system.contains("Task contract"), "Large prompt should have task contract section");
        assert!(system.to_lowercase().contains("verify your work"), "Should mention verification");
        assert!(system.to_lowercase().contains("report what changed"), "Should mention reporting");
        // Full prompt should be larger
        assert!(system.len() > 700, "Large prompt should be > 700 chars, got {}", system.len());
    }

    #[tokio::test]
    async fn both_prompts_forbid_simulation() {
        for model in &["qwen3:4b", "kimi-k2-thinking:cloud"] {
            let (svc, chat) = build_test_service(model);
            let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
            let system = &messages[0].content;
            assert!(
                system.contains("shell_command") || system.contains("never simulate") || system.contains("real tool"),
                "Model {} prompt should discourage simulation",
                model
            );
        }
    }

    #[tokio::test]
    async fn both_prompts_mention_tasks_tool() {
        for model in &["qwen3:4b", "kimi-k2-thinking:cloud"] {
            let (svc, chat) = build_test_service(model);
            let (messages, _) = svc.build_conversation_messages(&chat, AgentMode::Build).await.unwrap();
            let system = &messages[0].content;
            // The system prompt should mention the tasks tool for tracking
            assert!(
                system.contains("tasks") || system.contains("sub-task") || system.contains("subtask"),
                "Model {} prompt should reference tasks tracking",
                model
            );
        }
    }
}
