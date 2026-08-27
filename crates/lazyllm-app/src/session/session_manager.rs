use std::sync::Arc;

use lazyllm_core::session::{
    CompactionResult, Session, SessionContext, SessionError, StorageBackend, TokenCounter,
    TokenStrategy,
};
use lazyllm_core::user_profile::UserProfile;

pub struct SessionManager {
    storage: Arc<dyn StorageBackend>,
    token_counter: Arc<dyn TokenCounter>,
    token_strategy: Arc<dyn TokenStrategy>,
    max_context_tokens: usize,
    auto_compact_threshold: f32,
    active_session: Option<Session>,
    active_context: Option<SessionContext>,
    compact_on_threshold: bool,
    /// Tokens consumed by external prompt content (system prompt, tools, etc.)
    /// that are NOT in the `SessionContext` messages. Must be added to get true context.
    external_prompt_tokens: usize,
    workspace_root: String,
    pub user_profile: Option<UserProfile>,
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
            workspace_root: String::new(),
            external_prompt_tokens: 0,
            user_profile: None,
        }
    }

    #[must_use]
    pub fn with_max_tokens(mut self, max_tokens: usize) -> Self {
        self.max_context_tokens = max_tokens;
        self
    }

    pub fn set_max_tokens(&mut self, max_tokens: usize) {
        self.max_context_tokens = max_tokens;
    }

    pub fn set_external_prompt_tokens(&mut self, tokens: usize) {
        self.external_prompt_tokens = tokens;
    }

    /// TRUE context = external prompt + messages inside context
    #[must_use]
    pub fn true_context_tokens(&self) -> usize {
        self.external_prompt_tokens + self.active_token_count()
    }

    #[must_use]
    pub fn with_auto_compact_threshold(mut self, threshold: f32) -> Self {
        self.auto_compact_threshold = threshold;
        self
    }

    #[must_use]
    pub fn with_workspace(mut self, workspace: String) -> Self {
        self.workspace_root = workspace;
        self
    }

    #[must_use]
    pub fn workspace(&self) -> &str {
        &self.workspace_root
    }

    #[must_use]
    pub fn with_auto_compact(mut self, enabled: bool) -> Self {
        self.compact_on_threshold = enabled;
        self
    }

    pub async fn create_session(
        &mut self,
        id: String,
        title: String,
        model_name: String,
        model_provider: String,
    ) -> Result<Session, SessionError> {
        let mut session = Session::new(id.clone(), title, model_name, model_provider);
        session.workspace_path = self.workspace_root.clone();
        let context = SessionContext::new(id.clone());

        self.storage.save_session(&session, &context).await?;
        self.active_session = Some(session.clone());
        self.active_context = Some(context);

        Ok(session)
    }

    pub async fn create_session_with_type(
        &mut self,
        id: String,
        title: String,
        model_name: String,
        model_provider: String,
        session_type: &str,
    ) -> Result<Session, SessionError> {
        let mut session = Session::new(id.clone(), title, model_name, model_provider)
            .with_session_type(session_type);
        session.workspace_path = self.workspace_root.clone();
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
        role: lazyllm_core::message::MessageRole,
        content: String,
    ) -> Result<(), SessionError> {
        if let (Some(session), Some(context)) = (&mut self.active_session, &mut self.active_context)
        {
            context.add_message(role.clone(), content.clone());
            let system_text = context.system_prompt.as_deref();
            context.token_count = self
                .token_counter
                .count_messages(&context.messages, system_text);

            session.total_messages += 1;
            session.messages_since_checkpoint += 1;
            session.token_count = context.token_count;
            session.touch();

            // Ingest user/assistant content into per-workspace profile for personalization.
            if let Some(ref mut profile) = self.user_profile {
                let role_str = match role {
                    lazyllm_core::message::MessageRole::User => "user",
                    lazyllm_core::message::MessageRole::Assistant => "assistant",
                    lazyllm_core::message::MessageRole::System => "system",
                    lazyllm_core::message::MessageRole::Tool => "tool",
                };
                profile.ingest_turn(role_str, &content);
            }

            if self.compact_on_threshold {
                let threshold_tokens =
                    (self.max_context_tokens as f32 * self.auto_compact_threshold) as usize;
                let external = self.external_prompt_tokens;
                let message_tokens = context.token_count;
                let true_tokens = external + message_tokens;
                if true_tokens > threshold_tokens {
                    tracing::info!("COMPACT_TRIGGER | true={} > threshold={} (external={}, messages={})",
                        true_tokens, threshold_tokens, external, message_tokens);
                    self.compact()?;
                }
            }
            Ok(())
        } else {
            Err(SessionError::invalid_operation("No active session".into()))
        }
    }

    /// Returns true if a checkpoint was triggered.
    pub async fn maybe_checkpoint(&mut self) -> Result<bool, SessionError> {
        let (should_trigger, checkpoint_idx, msgs, session_id, workspace) = {
            if let Some(ref session) = self.active_session {
                if session.messages_since_checkpoint >= session.checkpoint_interval {
                    let idx = session.checkpoint_index();
                    let msgs = session.messages_since_checkpoint;
                    let id = session.id.clone();
                    let ws = session.workspace_path.clone();
                    (true, idx, msgs, id, ws)
                } else {
                    (false, 0, 0, String::new(), String::new())
                }
            } else {
                (false, 0, 0, String::new(), String::new())
            }
        };

        if !should_trigger {
            return Ok(false);
        }

        // Build a summary from the last N messages.
        let summary = if let Some(ref context) = self.active_context {
            let start = context.messages.len().saturating_sub(msgs);
            context.messages[start..]
                .iter()
                .map(|m| format!("{:?}: {}", m.role(), m.content().chars().take(200).collect::<String>()))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        };

        // Persist checkpoint summary to storage
        // NOTE: For now, the summary is persisted via the session save cycle.
        // In the future, use the dedicated checkpoints table.

        if let Some(ref mut session) = self.active_session {
            session.messages_since_checkpoint = 0;
            session.touch();
            tracing::info!(
                "CHECKPOINT | idx={} | workspace={} | msgs={} | chars={} | session_id={}",
                checkpoint_idx, workspace, msgs, summary.len(), session_id
            );
        }

        Ok(true)
    }

    pub fn compact(&mut self) -> Result<CompactionResult, SessionError> {
        let max_tokens = self.max_context_tokens;
        let token_counter: &dyn lazyllm_core::session::TokenCounter = self.token_counter.as_ref();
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

    #[must_use]
    pub fn get_active_session(&self) -> Option<&Session> {
        self.active_session.as_ref()
    }

    pub async fn update_session_title(
        &mut self,
        title: String,
    ) -> Result<(), SessionError> {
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

    pub async fn set_session_model(
        &mut self,
        model_name: String,
        model_provider: String,
    ) {
        if let Some(ref mut session) = self.active_session {
            session.model_name = model_name.clone();
            session.model_provider = model_provider.clone();
            session.touch();
            if let Some(ref context) = self.active_context {
                let _ = self.storage.save_session(session, context).await;
            }
        }
    }

    #[must_use]
    pub fn get_active_context(&self) -> Option<&SessionContext> {
        self.active_context.as_ref()
    }

    #[must_use]
    pub fn get_active_messages(&self) -> Option<Vec<lazyllm_core::Message>> {
        self.active_context.as_ref().map(|c| c.messages.clone())
    }

    pub fn set_active_session(
        &mut self,
        session: Session,
        context: SessionContext,
    ) {
        self.active_session = Some(session);
        self.active_context = Some(context);
    }

    #[must_use]
    pub fn active_token_count(&self) -> usize {
        self.active_context
            .as_ref()
            .map_or(0, |c| c.token_count)
    }

    #[must_use]
    pub fn needs_compaction(&self) -> bool {
        let threshold = (self.max_context_tokens as f32 * self.auto_compact_threshold) as usize;
        self.true_context_tokens() > threshold
    }

    pub fn set_token_counter_model(&self, model_name: &str) {
        self.token_counter.set_model(model_name);
    }

    #[must_use]
    pub fn max_context_tokens(&self) -> usize {
        self.max_context_tokens
    }
}
