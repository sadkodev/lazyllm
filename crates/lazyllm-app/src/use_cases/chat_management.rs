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
    llm_provider: Box<dyn LlmProvider + Send + Sync>,
    secondary_providers: std::collections::HashMap<String, Box<dyn LlmProvider + Send + Sync>>,
    chat_repository: Box<dyn lazyllm_storage::types::ChatRepository + Send + Sync>,
    current_model: Model,
    secondary_model: Option<Model>,
    active_chat_id: Option<String>,
    chats: HashMap<String, Chat>,
    root_path: PathBuf,
    #[allow(dead_code)]
    master_prompt: Option<String>,
    prompt_blocks: PromptBlocks,
    agent_registry: AgentRegistry,
    active_agent: Option<String>,
    tool_executor: ToolExecutor,
    tool_server: ToolServerHandle,
    mcp_tool_names: std::sync::Arc<tokio::sync::RwLock<Vec<String>>>,
    mcp_configs: std::sync::Arc<tokio::sync::RwLock<Vec<crate::config::mcp_config::McpServerConfig>>>,
    agent_count_cache: std::sync::Arc<tokio::sync::RwLock<usize>>,
    skill_registry: std::sync::Arc<tokio::sync::RwLock<SkillRegistry>>,
    skill_count_cache: std::sync::Arc<tokio::sync::RwLock<usize>>,
    current_plan: Option<Plan>,
    last_system_prompt_tokens: usize,
    bg_tx: Option<tokio::sync::mpsc::Sender<BgTask>>,
    rag_retriever: Option<RagRetriever>,
    vector_store: Option<Arc<tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>>>,
    embedder: OllamaEmbedder,
    user_profile_ctx: Option<String>,
    agent_router: AgentRouter,
    pipeline_executor: Option<PipelineExecutor>,
    experimental_multi_agent: bool,
    tool_permissions: std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>,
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

    fn index_message(&self, session_id: &str, role: MessageRole, content: &str, chat: &Chat) {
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

    async fn build_conversation_messages(&self, chat: &Chat, agent_mode: AgentMode) -> Result<(Vec<lazyllm_core::llm::LlmMessage>, usize), ChatServiceError> {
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
            system_content.push_str("You are lazyllm, a CLI coding assistant.
Use the provided tool calling mechanism to run commands, edit code, and write files.
If unsure about flags, run --help first. Never invent arguments.
Before searching: run `tree -I 'node_modules|.git|dist|target' -L 3` (or `ls -R` if tree unavailable). Never guess file locations.
Never search in dist/, build/, target/, node_modules/ — those are build output. Source is in src/.
CRITICAL: Use actual tool calls for ALL shell operations. Writing pseudo-commands in text is FORBIDDEN — you MUST call shell_command for ALL shell operations. Never simulate commands — always execute them. Always end with a summary of what you did.

");
            // Small models still get ground truth — they need PWD
            let env_state = crate::security::system_info::SystemInfo::get_full_environment();
            system_content.push_str(&format!("\n## ENV\nPWD: {}\n{}\n",
                self.root_path.to_string_lossy(),
                &env_state));
        } else {
            system_content.push_str("You are lazyllm, a CLI coding assistant. Help with software engineering using the tools available.

# Output Style
Show every command you execute with a $ prefix (e.g., `$ git diff --stat`). Include the output inline below each command. Add a short 1-line narration between steps explaining what you are checking or doing next. Use backticks for file paths, command names, and code references. Always end your response with a bullet-point summary of changes, actions taken, or key results. Be direct and structured — no filler, but always show your process.

# Tools
Use the native tool calling mechanism when you need to inspect, edit, or run code. You will receive the result, then respond.

# Explore First
Before searching or editing, ALWAYS explore the directory with `tree -I 'node_modules|.git|dist|target|.astro' -L 3` to show the project structure. If `tree` is not available, fall back to `ls -R`. Always exclude build/ignored directories. Never guess file locations or run broad searches without first scoping the codebase.

# Ignore Directories
NEVER search or edit in build/ignored directories listed in ENV `Ignore:` (e.g. dist/, build/, target/, node_modules/). Source code lives in src/, lib/, app/ — search there first.

# Agent Protocol — 3 Phases
Work in 3 distinct phases. Do NOT mix phases:
Phase 1 (EXPLORE): Read files ONCE. Run tree/ls. Gather context. Never re-read the same file — cache it in your memory. If you need more lines, scroll with offset/limit instead of re-reading.
Phase 2 (PLAN): State your plan in 1-2 lines referencing files you've already seen. Do NOT call read_file again — you already have the content.
Phase 3 (BUILD): Execute edits with write_file/replace_in_file. Do not go back to reading files. Use what you know.

If a tool call fails, try a different approach. Don't repeat the same failed call.
ANTI-LOOP: If you read the same file twice, STOP. You already have its content. Move to Phase 2.

# Tool discipline
Only call tool functions that are listed in your available tools. If a tool name is not in your tool list, it does NOT exist — do NOT invent tool names like \"cat\", \"file_read\", \"grep\", etc. To read a file, use read_file (not shell_command cat). To run shell commands (ls, grep, find, tree, etc.), use the shell_command tool with a \"command\" parameter. To write files, use write_file. To replace lines, use replace_in_file.

# Hardcoding Audit
When asked to check for hardcoding: use read_file to inspect component files, then compare labels, URLs, and text against the i18n/translations file. Report findings as a table with columns: Line | Hardcoded text | Should be | Translation key. Never claim no hardcoding without actually reading the files with read_file.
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
    ) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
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
            .add_message(MessageRole::User, user_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        self.index_message(&active_id, MessageRole::User, user_content, &active_chat);

        if self.rag_retriever.is_some() {
            tracing::info!("RAG_RETRIEVE | user_message_chars={}", user_content.len());
        }

        let (mut messages, system_tokens) = self.build_conversation_messages(&active_chat, agent_mode).await?;
        self.last_system_prompt_tokens = system_tokens;

        let processed_content = self.process_mentions(user_content).await;
        if let Some(last) = messages.last_mut() {
            if last.role == MessageRole::User {
                last.content = processed_content;
            }
        }

        let model_name = self.current_model.name().to_string();
        let is_small = model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b");
        let context_limit = self.llm_provider.get_context_limit();
        let max_tokens = compute_max_tokens(&messages, context_limit);

        // Tools are always sent to the model — filtering is done by allowed_tools.
        // Removing the is_small gate lets qwen3:4b and other small models use
        // native tool calling instead of simulating commands in text.
        let all_defs = self.get_tool_definitions();
        tracing::info!("TOOL_DEFS | all_defs={}" , all_defs.len());
        let tool_definitions = match agent_mode.allowed_tools() {
            None => all_defs,
            Some(allowed) if allowed.is_empty() => Vec::new(),
            Some(allowed) => all_defs.into_iter()
                .filter(|d| allowed.contains(&d.name.as_str()))
                .collect(),
        };

        let allowed_tool_names: Option<Vec<String>> = match agent_mode.allowed_tools() {
            None => None,
            Some(allowed) if allowed.is_empty() => Some(Vec::new()),
            Some(allowed) => Some(allowed.iter().map(|s| s.to_string()).collect()),
        };

        info!(
            "AGENT_LOOP_REQ | model={} | msgs={} | max_tok={} | tools={} | mode={:?} | allowed={:?}",
            model_name, messages.len(), max_tokens, tool_definitions.len(), agent_mode, allowed_tool_names
        );

        let agent_loop = AgentLoop::new().with_max_tokens(max_tokens);
        let mut work: Vec<LlmMessage> = Vec::new();

        // Fix 6: Inject transition message when switching from Plan to Build.
        // If the chat history contains read_file tool results (indicating Plan
        // happened), and we're now in Build mode, inject a bridge message so
        // the model knows files were already explored and should not re-read.
        if agent_mode == AgentMode::Build {
            let has_plan_context = messages.iter()
                .any(|m| m.role == MessageRole::Tool
                    && m.tool_name.as_deref() == Some("read_file"));
            if has_plan_context {
                work.push(LlmMessage {
                    role: MessageRole::System,
                    content: "You are transitioning from PLAN to BUILD mode. Files were already explored in previous turns. Do NOT re-read files or run tree/ls again. Start implementing changes directly using write_file/replace_in_file based on what was found in Plan.".to_string(),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: None,
                });
            }
        }

        let chat_history = messages.clone();
        let result = agent_loop
            .run(
                self.llm_provider.as_ref(),
                &self.tool_executor,
                &chat_history,
                &mut work,
                &tool_definitions,
                &allowed_tool_names,
                &event_tx,
                Some(self.tool_permissions.clone()),
                agent_mode,
            )
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let (cleaned, stripped_chars) = lazyllm_core::text_utils::strip_thinking_blocks(&result.content);
        let final_content = if cleaned.is_empty() && stripped_chars > 0 {
            info!("AGENT_LOOP_FINALIZE | EMPTY after stripping — using raw response");
            result.content.clone()
        } else {
            cleaned
        };

        // Persist ALL turn messages (assistant + tool results) to chat history
        // so the agent remembers what tools were called and what was read/executed
        let cleaned_messages: Vec<(MessageRole, String)> = result.messages
            .iter()
            .filter(|m| !m.content.trim().is_empty())
            .map(|m| {
                let (clean_content, _) = lazyllm_core::text_utils::strip_thinking_blocks(&m.content);
                (m.role.clone(), if clean_content.is_empty() { m.content.clone() } else { clean_content })
            })
            .collect();

        for (role, content) in &cleaned_messages {
            active_chat.add_message(role.clone(), content)
                .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
        }

        if !final_content.trim().is_empty() {
            self.index_message(&active_id, MessageRole::Assistant, &final_content, &active_chat);
        }

        self.chats.insert(active_id, active_chat);

        Ok(crate::agent_loop::AgentLoopResult {
            content: final_content,
            messages: result.messages,
            input_tokens: result.input_tokens,
            output_tokens: result.output_tokens,
        })
    }


    /// Run a simple chat completion — no tools, no agent_loop.
    /// Used for CHAT mode (AgentMode::None) where the model answers conversationally.
    pub async fn run_chat(
        &mut self,
        user_content: &str,
        event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    ) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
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
            .add_message(MessageRole::User, user_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        self.index_message(&active_id, MessageRole::User, user_content, &active_chat);

        let (messages, system_tokens) = self.build_conversation_messages(&active_chat, AgentMode::None).await?;
        self.last_system_prompt_tokens = system_tokens;

        let model_name = self.current_model.name().to_string();
        let context_limit = self.llm_provider.get_context_limit();
        let max_tokens = compute_max_tokens(&messages, context_limit);

        info!(
            "CHAT_STREAM | model={} | msgs={} | max_tok={} | tools=0 | mode=CHAT",
            model_name, messages.len(), max_tokens
        );

        let request = lazyllm_core::llm::LlmRequest {
            messages,
            max_tokens,
            temperature: 0.7,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let stream = self.llm_provider
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut final_content = String::new();
        let mut total_input_tokens: u64 = 0;
        let mut total_output_tokens: u64 = 0;

        use futures::StreamExt;
        let mut stream = Box::pin(stream);
        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(chunk) => {
                    if !chunk.content.is_empty() {
                        final_content.push_str(&chunk.content);
                        let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content)).await;
                    }
                    if let Some(inp) = chunk.input_tokens {
                        total_input_tokens += inp;
                    }
                    if let Some(out) = chunk.output_tokens {
                        total_output_tokens += out;
                    }
                }
                Err(e) => {
                    if final_content.is_empty() {
                        return Err(ChatServiceError::ProviderError(e.to_string()));
                    }
                    break;
                }
            }
        }

        let (cleaned, stripped_chars) = lazyllm_core::text_utils::strip_thinking_blocks(&final_content);
        let final_response = if cleaned.is_empty() && stripped_chars > 0 {
            info!("CHAT_STREAM | EMPTY after stripping — using raw response");
            final_content.clone()
        } else {
            cleaned
        };

        if !final_response.trim().is_empty() {
            active_chat.add_message(MessageRole::Assistant, &final_response)
                .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;
        }

        self.index_message(&active_id, MessageRole::Assistant, &final_response, &active_chat);

        self.chats.insert(active_id, active_chat);

        // Signal end-of-stream so thinking_bar stops
        let _ = event_tx
            .send(AppEvent::LlmResponseEnd {
                input_tokens: total_input_tokens as u32,
                output_tokens: total_output_tokens as u32,
            })
            .await;

        Ok(crate::agent_loop::AgentLoopResult {
            content: final_response,
            messages: vec![],
            input_tokens: total_input_tokens,
            output_tokens: total_output_tokens,
        })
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