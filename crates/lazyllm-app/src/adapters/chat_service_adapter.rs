use std::sync::Arc;
use async_trait::async_trait;
use tokio::sync::{Mutex, mpsc};

use lazyllm_core::agent::Agent;
use lazyllm_core::config::GlobalConfig;
use lazyllm_core::events::{AppEvent, McpServerItem};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::model::{Model, ModelProvider};
use lazyllm_core::ports::ChatPort;
use lazyllm_llm::provider_factory::{DefaultLlmProviderFactory, LlmProviderFactory};

use crate::use_cases::chat_management::ChatService;

pub struct ChatServiceAdapter {
    svc: Arc<Mutex<ChatService>>,
    config: GlobalConfig,
}


impl ChatServiceAdapter {
    pub fn new(svc: Arc<Mutex<ChatService>>, config: &GlobalConfig) -> Self {
        Self { svc, config: config.clone() }
    }

    async fn fetch_skills(&self, sender: mpsc::Sender<AppEvent>) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            let skills = guard.skill_infos();
            let _ = sender.send(AppEvent::SkillsLoaded(skills)).await;
        });
    }

    async fn skill_count(&self) -> usize {
        let guard = self.svc.lock().await;
        guard.list_skills().len()
    }
}

#[async_trait]
impl ChatPort for ChatServiceAdapter {
    async fn run_init(&self, master_prompt: String, user_profile_ctx: String) {
        let mut guard = self.svc.lock().await;
        guard.set_master_prompt(master_prompt);
        guard.set_user_profile_ctx(user_profile_ctx);
    }

    async fn fetch_models(&self, sender: mpsc::Sender<AppEvent>) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            match guard.list_models_detailed().await {
                Ok(models) => { let _ = sender.send(AppEvent::ModelsLoaded(models)).await; }
                Err(e) => { let _ = sender.send(AppEvent::Error(format!("Failed to load models: {}", e))).await; }
            }
        });
    }

    async fn fetch_available_models(&self, sender: mpsc::Sender<AppEvent>) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            let models = guard.get_available_models().await;
            let _ = sender
                .send(AppEvent::LlmResponseChunk(format!("LOADED_MODELS:{}", models.join(","))))
                .await;
        });
    }

    async fn fetch_agents(&self, sender: mpsc::Sender<AppEvent>) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            let agents = guard.list_agents();
            let mut msg = String::from("[AGENT_LIST]\n");
            for a in &agents {
                msg.push_str(&format!("- **{}** ({}) — tools: [{}]\n", a.id, a.description, a.tools.join(", ")));
            }
            if agents.is_empty() {
                msg.push_str("No agents configured. Create .md files in ~/.config/lazyllm/agent/agents/");
            }
            let _ = sender.send(AppEvent::SendMessage(msg)).await;
        });
    }

    async fn activate_agent(&self, name: &str) -> Result<Agent, String> {
        let mut guard = self.svc.lock().await;
        guard.set_active_agent(name)?;
        guard.active_agent().cloned().ok_or_else(|| "Agent activation failed".to_string())
    }

    async fn deactivate_agent(&self) {
        let mut guard = self.svc.lock().await;
        guard.clear_active_agent();
    }

    async fn get_active_agent(&self) -> Option<Agent> {
        let guard = self.svc.lock().await;
        guard.active_agent().cloned()
    }

    async fn sync_session_context(
        &self,
        messages: Vec<(MessageRole, String)>,
        session_id: String,
    ) -> Result<(), String> {
        let mut guard = self.svc.lock().await;
        guard.create_new_chat_session(session_id.clone())
            .await
            .map_err(|e| format!("Failed to create chat session: {}", e))?;
        guard.set_active_chat(session_id)
            .map_err(|e| format!("Failed to set active chat: {}", e))?;
        if let Ok(chat) = guard.get_active_chat_mut() {
            chat.clear();
            for (role, content) in &messages {
                let _ = chat.add_message(role.clone(), content.clone());
            }
        }
        Ok(())
    }

    async fn clear_history(&self) -> Result<(), String> {
        let mut guard = self.svc.lock().await;
        guard.clear_chat().await.map_err(|e| format!("{}", e))
    }

    async fn update_model(
        &self,
        provider_name: &str,
        model_name: &str,
    ) -> Result<(ModelProvider, String, usize), String> {
        let provider: ModelProvider = provider_name.parse()
            .map_err(|_| format!("Invalid provider: {}", provider_name))?;

        let prov_config = self.config.get_provider(provider_name)
            .map_err(|e| format!("{}", e))?;
        let mut temp_config = prov_config.clone();
        temp_config.default_model = model_name.to_string();

        let factory = DefaultLlmProviderFactory::new();
        let new_provider = factory.create_provider(&temp_config)
            .map_err(|e| format!("Failed to create provider: {}", e))?;

        let new_model = Model::new(model_name.to_string(), provider.clone())
            .map_err(|e| format!("Invalid model: {}", e))?;

        let mut guard = self.svc.lock().await;
        guard.set_provider(new_provider);
        guard.set_model(new_model);
        let ctx = guard.get_context_limit();
        Ok((provider, model_name.to_string(), ctx))
    }

    async fn current_model(&self) -> Model {
        let guard = self.svc.lock().await;
        guard.current_model().clone()
    }

    async fn run_chat_request(
        &self,
        prompt: &str,
        sender: mpsc::Sender<AppEvent>,
    ) -> Result<(), String> {
        let prompt = prompt.to_string();
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let mut guard = svc.lock().await;
            let _ = guard.run_chat(&prompt, sender).await;
        });
        Ok(())
    }

    async fn run_agent_request(
        &self,
        prompt: &str,
        sender: mpsc::Sender<AppEvent>,
        mode: AgentMode,
    ) -> Result<(), String> {
        let prompt = prompt.to_string();
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let mut guard = svc.lock().await;
            let _ = guard.run_agent_loop(&prompt, sender, mode).await;
        });
        Ok(())
    }

    async fn is_multi_agent_enabled(&self) -> bool {
        let guard = self.svc.lock().await;
        guard.is_multi_agent_enabled()
    }

    async fn agent_count(&self) -> usize {
        let guard = self.svc.lock().await;
        guard.list_agents().len()
    }

    async fn mcp_servers_info(&self) -> Vec<McpServerItem> {
        let guard = self.svc.lock().await;
        guard.mcp_servers_info()
    }

    async fn mcp_tool_count(&self) -> usize {
        let guard = self.svc.lock().await;
        guard.mcp_tool_count()
    }

    async fn mcp_tool_names(&self) -> Vec<String> {
        let guard = self.svc.lock().await;
        guard.mcp_tool_names_list()
    }

    async fn reconnect_mcp(&self) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            let names = guard.reconnect_mcp().await;
            tracing::info!("MCP | reconnected: {} tools", names.len());
        });
    }

    async fn fetch_skills(&self, sender: mpsc::Sender<AppEvent>) {
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let guard = svc.lock().await;
            let skills = guard.skill_infos();
            let _ = sender.send(AppEvent::SkillsLoaded(skills)).await;
        });
    }

    async fn skill_count(&self) -> usize {
        let guard = self.svc.lock().await;
        guard.list_skills().len()
    }
}
