use std::sync::Arc;

use crate::domain::session::{
    CompactionResult, Session, SessionContext, SessionError, StorageBackend, TokenCounter,
    TokenStrategy,
};

pub struct SessionManager {
    storage: Arc<dyn StorageBackend>,
    token_counter: Arc<dyn TokenCounter>,
    token_strategy: Arc<dyn TokenStrategy>,
    max_context_tokens: usize,
    auto_compact_threshold: f32,
    active_session: Option<Session>,
    active_context: Option<SessionContext>,
    compact_on_threshold: bool,
}

impl SessionManager {
    pub fn new(
        storage: Arc<dyn StorageBackend>,
        token_counter: Arc<dyn TokenCounter>,
        token_strategy: Arc<dyn TokenStrategy>,
    ) -> Self {
        Self {
            storage,
            token_counter,
            token_strategy,
            max_context_tokens: 4096,
            auto_compact_threshold: 0.8,
            active_session: None,
            active_context: None,
            compact_on_threshold: true,
        }
    }

    pub fn with_max_tokens(mut self, max_tokens: usize) -> Self {
        self.max_context_tokens = max_tokens;
        self
    }

    pub fn set_max_tokens(&mut self, max_tokens: usize) {
        self.max_context_tokens = max_tokens;
    }

    pub fn with_auto_compact_threshold(mut self, threshold: f32) -> Self {
        self.auto_compact_threshold = threshold;
        self
    }

    pub fn with_auto_compact(mut self, enabled: bool) -> Self {
        self.compact_on_threshold = enabled;
        self
    }

    pub async fn create_session(
        &mut self,
        id: String,
        title: String,
        model_name: String,
    ) -> Result<Session, SessionError> {
        let session = Session::new(id.clone(), title, model_name);
        let context = SessionContext::new(id.clone());

        self.storage.save_session(&session, &context).await?;
        self.active_session = Some(session.clone());
        self.active_context = Some(context);

        Ok(session)
    }

    pub async fn load_session(&mut self, id: &str) -> Result<Session, SessionError> {
        let (session, context) = self
            .storage
            .load_session(id).await?
            .ok_or_else(|| SessionError::not_found(id.to_string()))?;

        self.active_session = Some(session.clone());
        self.active_context = Some(context);

        Ok(session)
    }

    pub async fn save_active_session(&self) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&self.active_session, &self.active_context) {
            self.storage.save_session(session, context).await?;
        }
        Ok(())
    }

    pub fn add_message(
        &mut self,
        role: crate::domain::message::MessageRole,
        content: String,
    ) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            context.add_message(role, content.clone());
            let system_text = context.system_prompt.as_deref();
            context.token_count = self
                .token_counter
                .count_messages(&context.messages, system_text);

            session.total_messages += 1;
            session.token_count = context.token_count;
            session.touch();

            if self.compact_on_threshold {
                let threshold_tokens =
                    (self.max_context_tokens as f32 * self.auto_compact_threshold) as usize;
                if context.token_count > threshold_tokens {
                    self.compact()?;
                }
            }
            Ok(())
        } else {
            Err(SessionError::invalid_operation("No active session".into()))
        }
    }

    pub fn compact(&mut self) -> Result<CompactionResult, SessionError> {
        let max_tokens = self.max_context_tokens;
        let token_counter: &dyn crate::domain::session::TokenCounter = self.token_counter.as_ref();
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            let result = self
                .token_strategy
                .compact(context, max_tokens, token_counter);

            session.token_count = context.token_count;
            session.increment_compaction();
            session.touch();

            Ok(result)
        } else {
            Err(SessionError::invalid_operation("No active session".into()))
        }
    }

    /// Flush in-memory state to storage explicitly. Call on shutdown.
    pub async fn flush(&mut self) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            self.storage.save_session(session, context).await?;
        }
        Ok(())
    }

    pub fn set_system_prompt(&mut self, prompt: String) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            context.set_system_prompt(prompt);
            session.touch();
            Ok(())
        } else {
            Err(SessionError::invalid_operation("No active session".into()))
        }
    }

    pub fn clear_active_session(&mut self) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            context.clear();
            session.touch();
            Ok(())
        } else {
            Err(SessionError::invalid_operation("No active session".into()))
        }
    }

    pub async fn delete_session(&self, id: &str) -> Result<(), SessionError> {
        self.storage.delete_session(id).await
    }

    pub async fn list_sessions(&self) -> Result<Vec<Session>, SessionError> {
        self.storage.list_sessions().await
    }

    pub fn get_active_session(&self) -> Option<&Session> {
        self.active_session.as_ref()
    }

    pub async fn update_session_title(&mut self, title: String) -> Result<(), SessionError> {
        if let Some(ref mut session) = self.active_session {
            session.title = title;
            session.updated_at = chrono::Utc::now();
            let context = self
                .active_context
                .as_ref()
                .ok_or_else(|| SessionError::invalid_operation("No active context".to_string()))?;
            self.storage.save_session(session, context).await?;
            Ok(())
        } else {
            Err(SessionError::invalid_operation(
                "No active session".to_string(),
            ))
        }
    }

    pub async fn set_session_model(&mut self, model_name: String) {
        if let Some(ref mut session) = self.active_session {
            session.model_name = model_name.clone();
            session.touch();
            if let Some(ref context) = self.active_context {
                let _ = self.storage.save_session(session, context).await;
            }
        }
    }

    pub fn get_active_context(&self) -> Option<&SessionContext> {
        self.active_context.as_ref()
    }

    pub fn get_active_messages(&self) -> Option<Vec<crate::domain::Message>> {
        self.active_context.as_ref().map(|c| c.messages.clone())
    }

    pub fn set_active_session(&mut self, session: Session, context: SessionContext) {
        self.active_session = Some(session);
        self.active_context = Some(context);
    }

    pub fn active_token_count(&self) -> usize {
        self.active_context
            .as_ref()
            .map(|c| c.token_count)
            .unwrap_or(0)
    }

    pub fn needs_compaction(&self) -> bool {
        let threshold = (self.max_context_tokens as f32 * self.auto_compact_threshold) as usize;
        self.active_token_count() > threshold
    }

    pub fn set_token_counter_model(&self, model_name: &str) {
        self.token_counter.set_model(model_name);
    }

    pub fn max_context_tokens(&self) -> usize {
        self.max_context_tokens
    }
}
