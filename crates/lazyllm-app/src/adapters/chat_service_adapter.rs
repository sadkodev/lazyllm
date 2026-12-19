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
    /// Last model seen, answered while the service is busy.
    model: std::sync::RwLock<Option<Model>>,
    /// Shared with the service; readable while a request holds the lock.
    journal: Arc<lazyllm_core::journal::Journal>,
}

/// Returned when the service is held by a running request.
pub const BUSY: &str = "A request is running: wait for it or cancel it (Esc Esc) first.";

/// How long a UI call waits for the service before reporting it busy. A
/// running agent request holds the service for its whole run (minutes); the
/// UI awaits these calls on its event loop, so waiting for the lock froze the
/// whole interface, Esc included.
const UI_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

impl ChatServiceAdapter {
    pub fn new(svc: Arc<Mutex<ChatService>>, config: &GlobalConfig) -> Self {
        // Nothing holds the service yet at construction.
        let journal = svc.try_lock().map_or_else(|_| Arc::default(), |s| s.journal());
        Self { svc, config: config.clone(), model: std::sync::RwLock::new(None), journal }
    }

    /// The service, unless a running request holds it.
    async fn lock_unless_busy(&self) -> Result<tokio::sync::MutexGuard<'_, ChatService>, String> {
        tokio::time::timeout(UI_LOCK_WAIT, self.svc.lock()).await.map_err(|_| BUSY.to_string())
    }

    fn remember_model(&self, model: &Model) {
        if let Ok(mut slot) = self.model.write() {
            *slot = Some(model.clone());
        }
    }

}

#[async_trait]
impl ChatPort for ChatServiceAdapter {
    fn journal(&self) -> Option<Arc<lazyllm_core::journal::Journal>> {
        Some(Arc::clone(&self.journal))
    }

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
                Err(e) => { let _ = sender.send(AppEvent::Error(format!("Failed to load models: {e}"))).await; }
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
        let mut guard = self.lock_unless_busy().await?;
        guard.set_active_agent(name)?;
        guard.active_agent().cloned().ok_or_else(|| "Agent activation failed".to_string())
    }

    async fn deactivate_agent(&self) {
        let Ok(mut guard) = self.lock_unless_busy().await else {
            tracing::warn!("deactivate_agent: {BUSY}");
            return;
        };
        guard.clear_active_agent();
    }

    async fn get_active_agent(&self) -> Option<Agent> {
        let guard = self.lock_unless_busy().await.ok()?;
        guard.active_agent().cloned()
    }

    async fn sync_session_context(
        &self,
        messages: Vec<(MessageRole, String)>,
        session_id: String,
    ) -> Result<(), String> {
        let mut guard = self.lock_unless_busy().await?;
        guard.create_new_chat_session(session_id.clone())
            .await
            .map_err(|e| format!("Failed to create chat session: {e}"))?;
        guard.set_active_chat(session_id)
            .map_err(|e| format!("Failed to set active chat: {e}"))?;
        if let Ok(chat) = guard.get_active_chat_mut() {
            chat.clear();
            for (role, content) in &messages {
                let _ = chat.add_message(role.clone(), content.clone());
            }
        }
        Ok(())
    }

    async fn clear_history(&self) -> Result<(), String> {
        let mut guard = self.lock_unless_busy().await?;
        guard.clear_chat().await.map_err(|e| format!("{e}"))
    }

    async fn update_model(
        &self,
        provider_name: &str,
        model_name: &str,
    ) -> Result<(ModelProvider, String, usize), String> {
        let provider: ModelProvider = provider_name.parse()
            .map_err(|()| format!("Invalid provider: {provider_name}"))?;

        let prov_config = self.config.get_provider(provider_name)
            .map_err(|e| format!("{e}"))?;
        let mut temp_config = prov_config.clone();
        temp_config.default_model = model_name.to_string();

        let factory = DefaultLlmProviderFactory::new();
        let new_provider = factory.create_provider(&temp_config)
            .map_err(|e| format!("Failed to create provider: {e}"))?;

        let new_model = Model::new(model_name.to_string(), provider.clone())
            .map_err(|e| format!("Invalid model: {e}"))?;

        let mut guard = self.lock_unless_busy().await?;
        guard.set_provider(new_provider);
        self.remember_model(&new_model);
        guard.set_model(new_model);
        let ctx = guard.get_context_limit();
        Ok((provider, model_name.to_string(), ctx))
    }

    async fn current_model(&self) -> Model {
        if let Ok(guard) = self.lock_unless_busy().await {
            let model = guard.current_model().clone();
            self.remember_model(&model);
            return model;
        }
        if let Ok(slot) = self.model.read()
            && let Some(model) = slot.as_ref()
        {
            return model.clone();
        }
        // Never seen yet (nothing can be running before the first call).
        let model = self.svc.lock().await.current_model().clone();
        self.remember_model(&model);
        model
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
        cancel_token: Option<tokio_util::sync::CancellationToken>,
    ) -> Result<(), String> {
        let prompt = prompt.to_string();
        let svc = Arc::clone(&self.svc);
        tokio::spawn(async move {
            let mut guard = svc.lock().await;
            // A failed run must reach the UI; otherwise it waits forever.
            if let Err(e) = guard.run_agent_loop(&prompt, sender.clone(), mode, cancel_token).await {
                tracing::warn!("AGENT_LOOP_FAILED | {e}");
                let _ = sender.send(AppEvent::Error(e.to_string())).await;
            }
        });
        Ok(())
    }

    async fn is_multi_agent_enabled(&self) -> bool {
        self.lock_unless_busy().await.is_ok_and(|g| g.is_multi_agent_enabled())
    }

    async fn agent_count(&self) -> usize {
        self.lock_unless_busy().await.map_or(0, |g| g.list_agents().len())
    }

    async fn mcp_servers_info(&self) -> Vec<McpServerItem> {
        self.lock_unless_busy().await.map_or_else(|_| Vec::new(), |g| g.mcp_servers_info())
    }

    async fn mcp_tool_count(&self) -> usize {
        self.lock_unless_busy().await.map_or(0, |g| g.mcp_tool_count())
    }

    async fn mcp_tool_names(&self) -> Vec<String> {
        self.lock_unless_busy().await.map_or_else(|_| Vec::new(), |g| g.mcp_tool_names_list())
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
        self.lock_unless_busy().await.map_or(0, |g| g.list_skills().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::use_cases::chat::tests::build_test_service;
    use std::time::{Duration, Instant};

    /// While a request holds the service, UI calls return at once (busy, or
    /// the last known value) instead of freezing the UI's event loop.
    #[tokio::test]
    async fn ui_calls_do_not_wait_for_a_running_request() {
        let svc = Arc::new(Mutex::new(build_test_service()));
        let adapter = ChatServiceAdapter::new(Arc::clone(&svc), &GlobalConfig::default());
        let model = adapter.current_model().await;

        let running = svc.lock().await; // a request in progress
        let started = Instant::now();
        assert_eq!(adapter.clear_history().await, Err(BUSY.to_string()));
        assert!(adapter.update_model("ollama", "other").await.unwrap_err().contains("request is running"));
        assert_eq!(adapter.current_model().await.name(), model.name());
        assert_eq!(adapter.mcp_tool_count().await, 0);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

        drop(running);
        assert_ne!(adapter.clear_history().await, Err(BUSY.to_string()), "free again once the request ends");
    }
}
