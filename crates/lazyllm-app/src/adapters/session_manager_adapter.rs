use std::sync::Arc;
use async_trait::async_trait;
use tokio::sync::Mutex;

use lazyllm_core::message::MessageRole;
use lazyllm_core::ports::SessionPort;
use lazyllm_core::session::{CompactionResult, Session, SessionContext, SessionError};

use crate::session::session_manager::SessionManager;

pub struct SessionManagerAdapter {
    manager: Arc<Mutex<SessionManager>>,
}

impl SessionManagerAdapter {
    #[must_use]
    pub fn new(manager: SessionManager) -> Self {
        Self { manager: Arc::new(Mutex::new(manager)) }
    }
}

#[async_trait]
impl SessionPort for SessionManagerAdapter {
    async fn list_sessions(&self) -> Result<Vec<Session>, SessionError> {
        self.manager.lock().await.list_sessions().await
    }

    async fn load_session(&self, id: &str) -> Result<(Session, SessionContext), SessionError> {
        let mut guard = self.manager.lock().await;
        let session = guard.load_session(id).await?;
        let ctx = guard.get_active_context().cloned().ok_or_else(|| {
            SessionError::invalid_operation("No active context after load".into())
        })?;
        Ok((session, ctx))
    }

    async fn create_session_with_type(
        &self,
        id: String,
        title: String,
        model: String,
        provider: String,
        session_type: &str,
    ) -> Result<Session, SessionError> {
        self.manager.lock().await.create_session_with_type(
            id, title, model, provider, session_type,
        ).await
    }

    async fn delete_session(&self, id: &str) -> Result<(), SessionError> {
        self.manager.lock().await.delete_session(id).await
    }

    async fn save_active_session(&self) -> Result<(), SessionError> {
        self.manager.lock().await.save_active_session().await
    }

    async fn flush(&self) -> Result<(), SessionError> {
        self.manager.lock().await.flush().await
    }

    async fn workspace(&self) -> String {
        self.manager.lock().await.workspace().to_string()
    }

    async fn user_profile_summary(&self) -> Option<String> {
        let guard = self.manager.lock().await;
        guard.user_profile.as_ref().map(lazyllm_core::user_profile::UserProfile::to_context_summary)
    }

    async fn init_user_profile(&self) {
        let mut guard = self.manager.lock().await;
        let ws = guard.workspace().to_string();
        guard.user_profile = Some(lazyllm_core::user_profile::UserProfile::new(&ws));
    }

    async fn add_message(
        &self,
        role: MessageRole,
        content: String,
    ) -> Result<(), SessionError> {
        self.manager.lock().await.add_message(role, content)
    }

    async fn maybe_checkpoint(&self) -> Result<bool, SessionError> {
        self.manager.lock().await.maybe_checkpoint().await
    }

    async fn active_token_count(&self) -> usize {
        self.manager.lock().await.active_token_count()
    }

    async fn max_context_tokens(&self) -> usize {
        self.manager.lock().await.max_context_tokens()
    }

    async fn needs_compaction(&self) -> bool {
        self.manager.lock().await.needs_compaction()
    }

    async fn compact(&self) -> Result<CompactionResult, SessionError> {
        self.manager.lock().await.compact()
    }

    async fn clear_active_session(&self) -> Result<(), SessionError> {
        self.manager.lock().await.clear_active_session()
    }

    async fn get_active_context(&self) -> Option<SessionContext> {
        self.manager.lock().await.get_active_context().cloned()
    }

    async fn update_session_model(
        &self,
        model: String,
        provider: String,
        max_tokens: usize,
    ) -> Result<(), SessionError> {
        let mut guard = self.manager.lock().await;
        guard.set_max_tokens(max_tokens);
        guard.set_session_model(model, provider).await;
        Ok(())
    }

    async fn set_token_counter_model(&self, model_name: &str) {
        self.manager.lock().await.set_token_counter_model(model_name);
    }

    async fn get_active_messages(&self) -> Option<Vec<lazyllm_core::message::Message>> {
        self.manager.lock().await.get_active_messages()
    }
}
