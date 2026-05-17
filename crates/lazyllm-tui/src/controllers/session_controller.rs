use std::sync::Arc;
use lazyllm_core::ports::SessionPort;
use lazyllm_core::session::{Session, SessionContext};
use crate::components::SessionPicker;

pub struct SessionController {
    port: Option<Arc<dyn SessionPort>>,
    pub picker: SessionPicker,
}

pub struct SessionListResult {
    pub sessions: Vec<Session>,
}

pub struct SessionSwitchResult {
    pub session: Session,
    pub context: SessionContext,
    pub token_count: usize,
    pub max_tokens: usize,
}

pub struct SessionCreateResult {
    pub session_id: String,
    pub title: String,
    pub max_tokens: u32,
}

impl SessionController {
    pub fn new(port: Option<Arc<dyn SessionPort>>) -> Self {
        Self {
            port,
            picker: SessionPicker::new(),
        }
    }

    pub async fn open_sessions_popup(&self) -> Result<Vec<Session>, String> {
        match &self.port {
            Some(port) => port.list_sessions().await.map_err(|e| format!("{}", e)),
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn create_new_session(
        &self,
        session_id: String,
        title: String,
        model: String,
        provider: String,
        session_type: &str,
    ) -> Result<Session, String> {
        match &self.port {
            Some(port) => port.create_session_with_type(session_id, title, model, provider, session_type)
                .await
                .map_err(|e| format!("{}", e)),
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn load_session(&self, id: &str) -> Result<SessionSwitchResult, String> {
        match &self.port {
            Some(port) => {
                let (session, context) = port.load_session(id).await
                    .map_err(|e| format!("{}", e))?;
                let tokens = port.active_token_count().await;
                let max = port.max_context_tokens().await;
                Ok(SessionSwitchResult {
                    session,
                    context,
                    token_count: tokens,
                    max_tokens: max,
                })
            }
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn delete_session(&self, id: &str) -> Result<Vec<Session>, String> {
        match &self.port {
            Some(port) => {
                port.delete_session(id).await.map_err(|e| format!("{}", e))?;
                let sessions = port.list_sessions().await.map_err(|e| format!("{}", e))?;
                Ok(sessions)
            }
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn clear_active_session(&self) -> Result<(), String> {
        match &self.port {
            Some(port) => port.clear_active_session().await.map_err(|e| format!("{}", e)),
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn save_checkpoint(&self) {
        if let Some(ref port) = self.port {
            let _ = port.save_active_session().await;
        }
    }

    pub async fn add_message(
        &self,
        role: lazyllm_core::message::MessageRole,
        content: String,
    ) -> Result<(u32, u32), String> {
        match &self.port {
            Some(port) => {
                port.add_message(role, content).await.map_err(|e| format!("{}", e))?;
                let tokens = port.active_token_count().await as u32;
                let max = port.max_context_tokens().await as u32;
                let _ = port.flush().await;
                Ok((tokens, max))
            }
            None => Ok((0, 0)),
        }
    }

    pub async fn flush(&self) -> Result<(), String> {
        match &self.port {
            Some(port) => port.flush().await.map_err(|e| format!("{}", e)),
            None => Ok(()),
        }
    }

    pub async fn maybe_checkpoint(&self) {
        if let Some(ref port) = self.port {
            let _ = port.maybe_checkpoint().await;
        }
    }

    pub async fn get_context_state(&self) -> (u32, u32) {
        match &self.port {
            Some(port) => (
                port.active_token_count().await as u32,
                port.max_context_tokens().await as u32,
            ),
            None => (0, 0),
        }
    }

    pub async fn needs_compaction(&self) -> bool {
        match &self.port {
            Some(port) => port.needs_compaction().await,
            None => false,
        }
    }

    pub async fn compact(&self) -> Result<lazyllm_core::session::CompactionResult, String> {
        match &self.port {
            Some(port) => port.compact().await.map_err(|e| format!("{}", e)),
            None => Err("Session storage not available".to_string()),
        }
    }

    pub async fn update_session_model(
        &self,
        model: String,
        provider: String,
        max_tokens: usize,
    ) -> Result<(), String> {
        match &self.port {
            Some(port) => port.update_session_model(model, provider, max_tokens).await
                .map_err(|e| format!("{}", e)),
            None => Ok(()),
        }
    }

    pub async fn set_token_counter_model(&self, model_name: &str) {
        if let Some(ref port) = self.port {
            port.set_token_counter_model(model_name).await;
        }
    }

    pub async fn get_active_context(&self) -> Option<SessionContext> {
        match &self.port {
            Some(port) => port.get_active_context().await,
            None => None,
        }
    }

    pub async fn has_port(&self) -> bool {
        self.port.is_some()
    }

    pub async fn switch_session_for_mode(&self, mode: lazyllm_core::mode::AgentMode) -> Option<SessionSwitchResult> {
        let target_type = mode.session_type();
        let port = self.port.as_ref()?;
        let _ = port.save_active_session().await;
        let sessions = port.list_sessions().await.ok()?;
        let matching: Vec<_> = sessions.iter()
            .filter(|s| s.session_type == target_type)
            .collect();
        let target = matching.first()?;
        match port.load_session(&target.id).await {
            Ok((session, context)) => {
                let tokens = port.active_token_count().await;
                let max = port.max_context_tokens().await;
                Some(SessionSwitchResult {
                    session,
                    context,
                    token_count: tokens,
                    max_tokens: max,
                })
            }
            Err(_) => None,
        }
    }

    pub async fn initialize_session(&self) -> Option<SessionSwitchResult> {
        let port = self.port.as_ref()?;
        let mut sessions = port.list_sessions().await.ok()?;
        if sessions.is_empty() { return None; }
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let latest = &sessions[0];
        match port.load_session(&latest.id).await {
            Ok((session, context)) => {
                let tokens = context.token_count;
                Some(SessionSwitchResult {
                    session,
                    context,
                    token_count: tokens,
                    max_tokens: port.max_context_tokens().await,
                })
            }
            Err(_) => None,
        }
    }
}
