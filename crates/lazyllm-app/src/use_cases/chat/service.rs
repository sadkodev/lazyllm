use tracing::info;
use futures::{Stream, StreamExt};
use crate::prompt_builder::compute_max_tokens;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::fs;

use lazyllm_llm::provider::LlmProvider;
use lazyllm_tools::tool_server::ToolServerHandle;
use crate::background::task::BgTask;
use crate::agent_router::PipelineType;
use lazyllm_core::chat::Chat;
use lazyllm_core::message::MessageRole;
use lazyllm_core::model::Model;
use lazyllm_core::agent::{Agent, AgentRegistry};
use lazyllm_core::skill::{Skill, SkillRegistry, SkillInfo};
use lazyllm_core::plan::Plan;
use lazyllm_core::llm::ToolDefinition;
use lazyllm_core::sandbox::Sandbox;
use lazyllm_core::events::AppEvent;
use lazyllm_tools::tool_trait::Tool;
use lazyllm_core::mode::AgentMode;

pub use crate::use_cases::chat::error::ChatServiceError;

pub struct ChatService {
    pub(crate) llm: crate::use_cases::chat::llm_coordinator::LlmCoordinator,
    pub(crate) sessions: crate::use_cases::chat::chat_session::ChatSessionService,
    root_path: PathBuf,
    pub(crate) prompt_builder: crate::use_cases::chat::prompt_builder::ConversationPromptBuilder,
    pub(crate) tools: crate::use_cases::chat::tool_registry::ToolRegistry,
    pub(crate) mcp: crate::use_cases::chat::mcp_coordinator::McpCoordinator,
    agents: crate::use_cases::chat::agent_manager::AgentManager,
    skills: crate::use_cases::chat::skill_registry::SkillRegistryWrapper,
    pub(crate) background: crate::use_cases::chat::background::BackgroundTaskQueue,
    pub(crate) permissions: crate::use_cases::chat::permissions::PermissionsHolder,
    pub(crate) multi_agent: crate::use_cases::chat::multi_agent::MultiAgentCoordinator,
    pub(crate) plans: crate::use_cases::chat::plan_manager::PlanManager,
    pub(crate) last_system_prompt_tokens: usize,
    pub(crate) rag: crate::use_cases::chat::rag_service::RagService,
    /// Prompt-cache reuse between consecutive model requests (all turns).
    pub(crate) prefix_meter: Arc<std::sync::Mutex<lazyllm_core::prompt_reuse::PrefixMeter>>,
    /// Session journal (runs, tool calls, file changes). In memory unless
    /// `set_journal` gives a persistent one.
    pub(crate) journal: Arc<lazyllm_core::journal::Journal>,
}

impl ChatService {
    #[must_use]
    pub fn new(
        llm_provider: Box<dyn LlmProvider + Send + Sync>,
        chat_repository: Box<dyn lazyllm_storage::types::ChatRepository + Send + Sync>,
        current_model: Model,
        root_path: PathBuf,
    ) -> Self {
        Self {
            llm: crate::use_cases::chat::llm_coordinator::LlmCoordinator::new(llm_provider, current_model),
            sessions: crate::use_cases::chat::chat_session::ChatSessionService::new(chat_repository),
            root_path: root_path.clone(),
            prompt_builder: crate::use_cases::chat::prompt_builder::ConversationPromptBuilder::new(root_path.clone()),
            tools: crate::use_cases::chat::tool_registry::ToolRegistry::new(root_path),
            mcp: crate::use_cases::chat::mcp_coordinator::McpCoordinator::new(lazyllm_tools::tool_server::ToolServerHandle::empty()),
            agents: crate::use_cases::chat::agent_manager::AgentManager::new(),
            skills: crate::use_cases::chat::skill_registry::SkillRegistryWrapper::new(),
            background: crate::use_cases::chat::background::BackgroundTaskQueue::new(),
            permissions: crate::use_cases::chat::permissions::PermissionsHolder::new(),
            multi_agent: crate::use_cases::chat::multi_agent::MultiAgentCoordinator::new(),
            plans: crate::use_cases::chat::plan_manager::PlanManager::new(),
            last_system_prompt_tokens: 0,
            rag: crate::use_cases::chat::rag_service::RagService::new(),
            prefix_meter: Arc::default(),
            journal: Arc::new(lazyllm_core::journal::Journal::in_memory()),
        }
    }

    /// Use `journal` for this service's runs (e.g. a persistent one).
    pub fn set_journal(&mut self, journal: Arc<lazyllm_core::journal::Journal>) {
        self.journal = journal;
    }

    /// The session journal, to read history from.
    #[must_use]
    pub fn journal(&self) -> Arc<lazyllm_core::journal::Journal> {
        Arc::clone(&self.journal)
    }

    pub fn set_secondary_model(&mut self, model: Model) { self.llm.set_secondary_model(model); }

    pub fn attach_background(&mut self, tx: tokio::sync::mpsc::Sender<BgTask>) { self.background.attach(tx); }

    pub fn set_user_profile_ctx(&mut self, ctx: String) { self.background.set_user_profile_ctx(ctx); }

    pub fn attach_vector_store(&mut self, store: Arc<tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>>) { self.rag.attach_vector_store(store); }

    pub fn set_tool_permissions(&mut self, perms: std::sync::Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>) { self.permissions.set(perms); }

    pub fn enable_multi_agent(&mut self, experimental: bool) {
        let tool_exec = self.tools.clone_executor();
        self.multi_agent.enable(experimental, tool_exec);
    }

    #[must_use]
    pub fn is_multi_agent_enabled(&self) -> bool { self.multi_agent.is_enabled() }

    #[must_use]
    pub fn route_message(&self, user_message: &str) -> PipelineType { self.multi_agent.route_message(user_message) }

    pub(crate) fn index_message(&self, session_id: &str, role: MessageRole, content: &str, chat: &Chat) {
        if let Some(tx) = self.background.tx() {
            let _ = tx.try_send(BgTask::IndexMessage {
                session_id: session_id.to_string(),
                workspace: String::new(),
                role,
                content: content.to_string(),
                message_index: chat.messages().len().saturating_sub(1),
            });
        }
    }

    pub fn enqueue_index(&self, task: BgTask) { self.background.enqueue(task); }

    #[must_use]
    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> { self.tools.tools() }
    #[must_use]
    pub fn tool_server(&self) -> &ToolServerHandle { self.tools.server() }

    #[must_use]
    pub fn mcp_tool_names_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<Vec<String>>> { self.mcp.tool_names_handle() }

    #[must_use]
    pub fn mcp_servers_info(&self) -> Vec<lazyllm_core::events::McpServerItem> { self.mcp.servers_info() }

    #[must_use]
    pub fn mcp_tool_names_list(&self) -> Vec<String> { self.mcp.tool_names_list() }

    #[must_use]
    pub fn mcp_tool_count(&self) -> usize { self.mcp.tool_count() }

    pub fn set_mcp_configs(&self, configs: Vec<crate::config::mcp_config::McpServerConfig>) { self.mcp.set_configs(configs); }

    pub async fn reconnect_mcp(&self) -> Vec<String> { self.mcp.reconnect().await }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) { self.tools.register_tool(tool); }

    pub fn load_agents(&mut self, agents_dir: &std::path::Path) -> Result<(), String> {
        self.agents.load_agents(agents_dir)
    }

    pub fn set_active_agent(&mut self, agent_id: &str) -> Result<(), String> {
        self.agents.set_active_agent(agent_id)
    }

    pub fn clear_active_agent(&mut self) { self.agents.clear_active_agent(); }

    #[must_use]
    pub fn active_agent(&self) -> Option<&Agent> { self.agents.active_agent() }

    #[must_use]
    pub fn list_agents(&self) -> Vec<&Agent> { self.agents.list_agents() }

    #[must_use]
    pub fn agent_registry(&self) -> &AgentRegistry { self.agents.registry() }

    #[must_use]
    pub fn agent_count_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<usize>> { self.agents.count_handle() }

    pub fn refresh_agent_count(&self) { self.agents.refresh_count(); }

    pub fn load_skills(&mut self, project_root: &std::path::Path) -> Result<(), String> {
        let listing = self.skills.load(project_root)?;
        self.prompt_builder.set_skills_listing(listing.0);
        Ok(())
    }

    pub async fn load_skills_async(&mut self, project_root: &std::path::Path) -> Result<(), String> {
        let listing = self.skills.load_async(project_root).await?;
        self.prompt_builder.set_skills_listing(listing.0);
        Ok(())
    }

    #[must_use]
    pub fn skill_registry(&self) -> std::sync::Arc<tokio::sync::RwLock<SkillRegistry>> {
        // Returns the Arc handle directly. Callers used to receive
        // `&Arc<RwLock<...>>` and chained `.try_read()` on it; auto-deref
        // through the new return type is equivalent.
        self.skills.handle()
    }

    #[must_use]
    pub fn skill_registry_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<SkillRegistry>> { self.skills.handle() }

    #[must_use]
    pub fn list_skills(&self) -> Vec<Skill> { self.skills.list() }

    #[must_use]
    pub fn skill_infos(&self) -> Vec<SkillInfo> { self.skills.infos() }

    #[must_use]
    pub fn skill_count_handle(&self) -> std::sync::Arc<tokio::sync::RwLock<usize>> { self.skills.count_handle() }

    pub fn refresh_skill_count(&self) { self.skills.refresh_count(); }

    pub fn set_master_prompt(&mut self, prompt: String) { self.prompt_builder.set_master_prompt(prompt); }

    pub fn set_plan(&mut self, plan: Plan) { self.plans.set(plan); }

    #[must_use]
    pub fn get_plan(&self) -> Option<&Plan> { self.plans.get() }

    pub fn clear_plan(&mut self) { self.plans.clear(); }

    pub fn set_provider(&mut self, provider: Box<dyn LlmProvider + Send + Sync>) { self.llm.set_provider(provider); }

    /// Register a named provider for later activation.
    pub fn register_provider(&mut self, name: &str, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.llm.register_provider(name, provider);
    }

    /// Switch the active provider to a registered one.
    /// The current provider is saved back into the registry.
    pub fn switch_provider(&mut self, name: &str) -> Result<(), String> {
        self.llm.switch_provider(name)
    }

    /// List all registered provider names.
    #[must_use]
    pub fn provider_names(&self) -> Vec<&String> { self.llm.provider_names() }

    /// Return the name of the currently active provider.
    #[must_use]
    pub fn llm_provider_name(&self) -> &str { self.llm.provider_name() }

    /// Return how many providers are registered.
    #[must_use]
    pub fn provider_count(&self) -> usize { self.llm.provider_count() }

    /// Profile of the active model (tier, capabilities) that drives the
    /// harness policy.
    pub async fn model_profile(&self) -> lazyllm_core::model_profile::ModelProfile {
        self.llm.provider().model_profile().await
    }

    pub async fn initialize(&mut self) -> Result<(), ChatServiceError> {
        self.sessions.initialize(self.llm.current_model()).await?;
        self.warm_cache().await;
        Ok(())
    }

    pub(crate) async fn process_mentions(&self, content: &str) -> String {
        let mut enriched_content = content.to_string();
        let mut attachments = String::new();

        for word in content.split_whitespace() {
            if let Some(path_str) = word.strip_prefix('@')
                && let Ok(safe_path) = Sandbox::resolve_safe_path(&self.root_path, path_str)
                    && let Ok(file_content) = fs::read_to_string(&safe_path).await {
                        attachments.push_str(&format!(
                            "\n\n<file_attachment path=\"{path_str}\">\n{file_content}\n</file_attachment>"
                        ));
                    }
        }

        if !attachments.is_empty() {
            enriched_content.push_str("\n\n--- Attached Context ---");
            enriched_content.push_str(&attachments);
        }

        enriched_content
    }

    pub async fn create_new_chat_session(&mut self, id: String) -> Result<(), ChatServiceError> {
        self.sessions.create_new_chat_session(id, self.llm.current_model()).await
    }

    pub fn set_active_chat(&mut self, chat_id: String) -> Result<(), ChatServiceError> { self.sessions.set_active_chat(chat_id) }

    pub fn get_active_chat_mut(&mut self) -> Result<&mut Chat, ChatServiceError> { self.sessions.get_active_chat_mut() }

    pub fn get_active_chat(&self) -> Result<&Chat, ChatServiceError> { self.sessions.get_active_chat() }

    #[must_use]
    pub fn list_chat_sessions(&self) -> Vec<String> { self.sessions.list_chat_sessions() }

    pub async fn list_models_detailed(&self) -> Result<Vec<lazyllm_core::events::ModelInfo>, ChatServiceError> {
        self.llm.list_models_detailed().await
    }

    pub(crate) async fn build_conversation_messages(
        &self,
        chat: &Chat,
        agent_mode: AgentMode,
    ) -> Result<(Vec<lazyllm_core::llm::LlmMessage>, usize), ChatServiceError> {
        let model_name = self.llm.current_model().name();
        let model_tier = Some(self.llm.provider().model_profile().await.tier);
        let deps = crate::use_cases::chat::prompt_builder::PromptBuilderDeps {
            model_name,
            model_tier,
            context_limit: self.llm.context_limit(),
            active_agent: self.agents.active_agent(),
            user_profile_ctx: self.background.user_profile_ctx(),
            root_path: &self.root_path,
            rag_retriever: Some(self.rag.retriever()),
            vector_store: self.rag.vector_store(),
            embedder: self.rag.embedder(),
        };
        self.prompt_builder.build(chat, agent_mode, deps).await
    }
    /// Sends a user message and streams the LLM response.
    /// Returns a stream of content strings for backward compatibility with
    /// internal callers (`analyze_text`, plan, agents).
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
            .sessions
            .active_chat_id()
            .cloned()
            .ok_or_else(|| ChatServiceError::DomainError("No active chat session".to_string()))?;

        let mut active_chat = self
            .sessions
            .chats()
            .get(&active_id)
            .cloned()
            .ok_or_else(|| ChatServiceError::ChatNotFound(active_id.clone()))?;

        active_chat
            .add_message(role.clone(), &original_content)
            .map_err(|e| ChatServiceError::DomainError(e.to_string()))?;

        self.index_message(&active_id, role.clone(), &original_content, &active_chat);

        if role == MessageRole::User
            && self.rag.is_enabled() {
                tracing::info!("RAG_RETRIEVE | user_message_chars={}", original_content.len());
            }

        let (mut messages, system_tokens) = self.build_conversation_messages(&active_chat, AgentMode::None).await?;
        self.last_system_prompt_tokens = system_tokens;

        if role == MessageRole::User {
            let processed_content = self.process_mentions(&original_content).await;
            if let Some(last) = messages.last_mut()
                && last.role == MessageRole::User {
                    last.content = processed_content;
                }
        }

        let model_name = self.llm.current_model().name().to_string();
        let is_gemma4 = model_name.contains("gemma4") || model_name.contains("gemma-4");
        let _is_small = model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b");
        let context_limit = self.llm.context_limit();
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

        self.sessions.chats_mut().insert(active_id, active_chat);

        let llm_stream = self
            .llm
            .provider()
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



    /// Run a simple chat completion — no tools, no `agent_loop`.
    /// Delegates to `chat_session_orchestrator` — logic lives there.
    pub async fn run_chat(
        &mut self,
        user_content: &str,
        event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    ) -> Result<crate::agent_loop::AgentLoopResult, ChatServiceError> {
        crate::use_cases::chat_session_orchestrator::run_chat(self, user_content, event_tx).await
    }

    /// Execute a tool by name directly (for manual/user-approved actions).
    pub async fn execute_tool_by_name(&self, tool_name: &str, input: &str) -> Option<lazyllm_tools::tool_trait::ToolResult> { self.tools.execute_by_name(tool_name, input).await }

    #[must_use]
    pub fn get_tool_definitions(&self) -> Vec<ToolDefinition> { self.tools.definitions() }

    /// Finalize AI response — strips thinking blocks, persists to chat.
    pub async fn finalize_ai_response(
        &mut self,
        full_response: String,
    ) -> Result<(), ChatServiceError> {
        self.sessions.finalize_ai_response(full_response, self.background.tx()).await
    }

    pub async fn clear_chat(&mut self) -> Result<(), ChatServiceError> {
        self.sessions.clear_active_chat().await
    }

    pub fn set_model(&mut self, model: Model) {
        self.llm.set_model(model.clone());
        self.sessions.set_active_chat_model(&model);
    }

    #[must_use]
    pub fn current_model(&self) -> &Model { self.llm.current_model() }

    #[must_use]
    pub fn get_context_limit(&self) -> usize { self.llm.context_limit() }

    pub async fn warm_cache(&self) { self.llm.warm_cache().await; }

    pub async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, ChatServiceError> {
        let _model = self.llm.secondary_model().unwrap_or_else(|| self.llm.current_model());
        
        let prompt = format!(
            "Instruction: {instruction}\n\nText to analyze:\n---\n{text}\n---"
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

        let mut stream = self.llm.provider().generate_response_stream(&request).await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
            }
        }
        Ok(output)
    }

    pub async fn get_available_models(&self) -> Vec<String> { self.llm.list_models().await }

    pub async fn plan(&self, goal: &str) -> Result<Plan, ChatServiceError> {
        return self.plans.generate(&self.llm, self.tools.executor(), goal).await;
        let tool_names: Vec<String> = self.tools.executor().tool_names();
        let tools_desc = tool_names.join("\n- ");
        let planning_prompt = format!(
            r#"You are an AI orchestrator. The user wants to achieve this goal:

"{goal}"

Available tools:
- {tools_desc}

Create a concrete execution plan. Output ONLY a JSON object in this exact format (no markdown, no explanation):

{{"thought_process": "your reasoning here", "steps": [{{"id": "1", "description": "what to do", "tool": "tool_name or null", "reasoning": "why this step"}}]}}

Rules:
- Each step must be concrete and verifiable.
- Only use tool names from the available list.
- If no tool is needed, use "tool": null.
- "depends_on" is an array of step IDs that must finish before this step runs. Use [] if independent.
- Keep the plan to 3-7 steps.
- thought_process must explain the strategy.
"#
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

        let mut stream = self.llm.provider().generate_response_stream(&request).await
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
            .map_err(|e| ChatServiceError::DomainError(format!("Plan parse error: {e}")))?;

        let mut plan = Plan::new(goal.to_string(), raw.thought_process);
        for s in raw.steps {
            plan.add_step(s.id, s.description, s.tool, s.reasoning, s.depends_on);
        }
        plan.finalized = true;

        Ok(plan)
    }

    pub async fn execute_plan(&self) -> Result<Vec<(String, String)>, ChatServiceError> {
        self.plans.execute(&self.llm, self.tools.executor()).await
    }
}

