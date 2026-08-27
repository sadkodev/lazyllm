use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SessionStatus {
    Active,
    Archived,
    Compacted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub status: SessionStatus,
    pub token_count: usize,
    pub compaction_count: u32,
    pub model_name: String,
    pub model_provider: String,
    pub total_messages: usize,
    /// The workspace (project directory) this session belongs to.
    pub workspace_path: String,
    /// How many messages between auto-checkpoints.
    pub checkpoint_interval: usize,
    /// Messages since last checkpoint.
    pub messages_since_checkpoint: usize,
    /// Session type: "chat" for conversational, "coding" for programming modes.
    pub session_type: String,
}

impl Session {
    #[must_use]
    pub fn new(id: String, title: String, model_name: String, model_provider: String) -> Self {
        let now = Utc::now();
        Self {
            id,
            title,
            created_at: now,
            updated_at: now,
            status: SessionStatus::Active,
            token_count: 0,
            compaction_count: 0,
            model_name,
            model_provider,
            total_messages: 0,
            workspace_path: String::new(),
            checkpoint_interval: 10,
            messages_since_checkpoint: 0,
            session_type: "coding".to_string(),
        }
    }

    #[must_use]
    pub fn with_session_type(mut self, session_type: &str) -> Self {
        self.session_type = session_type.to_string();
        self
    }

    pub fn touch(&mut self) {
        self.updated_at = Utc::now();
    }

    pub fn increment_compaction(&mut self) {
        self.compaction_count += 1;
    }

    /// Returns the current checkpoint index (how many checkpoints have been taken in this session).
    #[must_use]
    pub fn checkpoint_index(&self) -> usize {
        self.total_messages / self.checkpoint_interval.max(1)
    }

    /// Returns the ID for the next checkpoint.
    #[must_use]
    pub fn next_checkpoint_id(&self) -> String {
        format!("{}_ckpt_{}", self.id, self.checkpoint_index())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionContext {
    pub session_id: String,
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub messages: Vec<crate::Message>,
    pub token_count: usize,
    pub compression_ratio: f32,
}

impl SessionContext {
    #[must_use]
    pub fn new(session_id: String) -> Self {
        Self {
            session_id,
            system_prompt: None,
            messages: Vec::new(),
            token_count: 0,
            compression_ratio: 1.0,
        }
    }

    pub fn add_message(&mut self, role: crate::message::MessageRole, content: String) {
        self.messages
            .push(crate::Message::new(role, content));
    }

    pub fn set_system_prompt(&mut self, prompt: String) {
        self.system_prompt = Some(prompt);
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.token_count = 0;
        self.compression_ratio = 1.0;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactionResult {
    pub original_tokens: usize,
    pub compacted_tokens: usize,
    pub messages_removed: usize,
    pub strategy_name: &'static str,
}

#[derive(Debug, Clone)]
pub struct SessionError(pub String);

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Session error: {}", self.0)
    }
}

impl std::error::Error for SessionError {}

impl SessionError {
    #[must_use]
    pub fn not_found(id: String) -> Self {
        SessionError(format!("Session not found: {id}"))
    }
    #[must_use]
    pub fn invalid_operation(msg: String) -> Self {
        SessionError(format!("Invalid operation: {msg}"))
    }
    #[must_use]
    pub fn storage(msg: String) -> Self {
        SessionError(format!("Storage error: {msg}"))
    }
}

impl From<serde_json::Error> for SessionError {
    fn from(e: serde_json::Error) -> Self {
        SessionError(format!("JSON error: {e}"))
    }
}

impl From<rusqlite::Error> for SessionError {
    fn from(e: rusqlite::Error) -> Self {
        SessionError(format!("SQLite error: {e}"))
    }
}

impl From<tokio::task::JoinError> for SessionError {
    fn from(e: tokio::task::JoinError) -> Self {
        SessionError(format!("Async task error: {e}"))
    }
}

pub trait TokenCounter: Send + Sync {
    fn count(&self, text: &str) -> usize;
    fn count_messages(
        &self,
        messages: &[crate::Message],
        system_prompt: Option<&str>,
    ) -> usize;
    /// Update the counter for a specific model (heuristic tuning).
    /// Default no-op for counters that don't need model awareness.
    fn set_model(&self, _model_name: &str) {}
}

pub trait TokenStrategy: Send + Sync {
    fn name(&self) -> &'static str;
    fn compact(
        &self,
        context: &mut SessionContext,
        max_tokens: usize,
        token_counter: &dyn TokenCounter,
    ) -> CompactionResult;
}

#[async_trait::async_trait]
pub trait StorageBackend: Send + Sync {
    async fn save_session(
        &self,
        session: &Session,
        context: &SessionContext,
    ) -> Result<(), SessionError>;
    async fn load_session(
        &self,
        id: &str,
    ) -> Result<Option<(Session, SessionContext)>, SessionError>;
    async fn delete_session(&self, id: &str) -> Result<(), SessionError>;
    async fn list_sessions(&self) -> Result<Vec<Session>, SessionError>;
    async fn update_session(&self, session: &Session) -> Result<(), SessionError>;
    async fn list_sessions_paginated(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Session>, SessionError>;
    fn set_workspace_filter(&self, _workspace: Option<String>) {}
    fn get_storage_type(&self) -> &'static str;
}
