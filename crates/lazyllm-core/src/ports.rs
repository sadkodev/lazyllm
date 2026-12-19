use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::agent::Agent;
use crate::events::{AppEvent, McpServerItem};
use crate::message::MessageRole;
use crate::mode::AgentMode;
use crate::model::{Model, ModelProvider};
use crate::session::{CompactionResult, Session, SessionContext, SessionError};

#[async_trait]
pub trait ChatPort: Send + Sync {
    /// The session journal (runs, tool calls, file changes), if this port
    /// keeps one. Readable at any time, also while a request runs.
    fn journal(&self) -> Option<std::sync::Arc<crate::journal::Journal>> {
        None
    }
    /// Initialize prompt and profile context
    async fn run_init(&self, master_prompt: String, user_profile_ctx: String);
    /// Fetch detailed model metadata (spawns async)
    async fn fetch_models(&self, sender: mpsc::Sender<AppEvent>);
    /// Fetch available model names (spawns async)
    async fn fetch_available_models(&self, sender: mpsc::Sender<AppEvent>);
    /// Fetch agent list (spawns async)
    async fn fetch_agents(&self, sender: mpsc::Sender<AppEvent>);
    /// Activate an agent by name
    async fn activate_agent(&self, name: &str) -> Result<Agent, String>;
    /// Deactivate agent, return to default orchestrator
    async fn deactivate_agent(&self);
    /// Get currently active agent, if any
    async fn get_active_agent(&self) -> Option<Agent>;
    /// Create a new chat session in `ChatService` and sync messages from session context
    async fn sync_session_context(
        &self,
        messages: Vec<(MessageRole, String)>,
        session_id: String,
    ) -> Result<(), String>;
    /// Clear all chat history
    async fn clear_history(&self) -> Result<(), String>;
    /// Hot-swap model provider + model, return (provider, `model_name`, `context_limit`)
    async fn update_model(
        &self,
        provider_name: &str,
        model_name: &str,
    ) -> Result<(ModelProvider, String, usize), String>;
    /// Get the current model
    async fn current_model(&self) -> Model;
    /// Run a CHAT request (no tools, direct streaming)
    async fn run_chat_request(
        &self,
        prompt: &str,
        sender: mpsc::Sender<AppEvent>,
    ) -> Result<(), String>;
    /// Run an agent loop request (with tools)
    async fn run_agent_request(
        &self,
        prompt: &str,
        sender: mpsc::Sender<AppEvent>,
        mode: AgentMode,
        cancel_token: Option<tokio_util::sync::CancellationToken>,
    ) -> Result<(), String>;
    /// Check if multi-agent mode is enabled
    async fn is_multi_agent_enabled(&self) -> bool;
    /// Get number of loaded agents
    async fn agent_count(&self) -> usize;
    /// Get MCP server information for the popup
    async fn mcp_servers_info(&self) -> Vec<McpServerItem>;
    /// Get count of MCP-managed tools
    async fn mcp_tool_count(&self) -> usize;
    /// Get names of MCP-managed tools
    async fn mcp_tool_names(&self) -> Vec<String>;
    /// Trigger MCP reconnection
    /// Fetch skill list (spawns async)
    async fn fetch_skills(&self, sender: mpsc::Sender<AppEvent>);
    /// Get count of loaded skills
    async fn skill_count(&self) -> usize;
    async fn reconnect_mcp(&self);
}

#[async_trait]
pub trait SessionPort: Send + Sync {
    /// List all sessions for the current workspace
    async fn list_sessions(&self) -> Result<Vec<Session>, SessionError>;
    /// Load a session by ID (returns session + context)
    async fn load_session(&self, id: &str) -> Result<(Session, SessionContext), SessionError>;
    /// Create a new session with a specified type ("chat" or "coding")
    async fn create_session_with_type(
        &self,
        id: String,
        title: String,
        model: String,
        provider: String,
        session_type: &str,
    ) -> Result<Session, SessionError>;
    /// Delete a session
    async fn delete_session(&self, id: &str) -> Result<(), SessionError>;
    /// Persist the active session to storage
    async fn save_active_session(&self) -> Result<(), SessionError>;
    /// Flush changes to storage
    async fn flush(&self) -> Result<(), SessionError>;
    /// Get the workspace root path
    async fn workspace(&self) -> String;
    /// Get user profile summary for context injection
    async fn user_profile_summary(&self) -> Option<String>;
    /// Initialize user profile if unset
    async fn init_user_profile(&self);
    /// Add a message to the active session
    async fn add_message(
        &self,
        role: MessageRole,
        content: String,
    ) -> Result<(), SessionError>;
    /// Checkpoint if enough messages accumulated
    async fn maybe_checkpoint(&self) -> Result<bool, SessionError>;
    /// Get current token count
    async fn active_token_count(&self) -> usize;
    /// Get max context token limit
    async fn max_context_tokens(&self) -> usize;
    /// Check if compaction is needed
    async fn needs_compaction(&self) -> bool;
    /// Run compaction on the active context
    async fn compact(&self) -> Result<CompactionResult, SessionError>;
    /// Clear active session (in-memory)
    async fn clear_active_session(&self) -> Result<(), SessionError>;
    /// Get the active session context
    async fn get_active_context(&self) -> Option<SessionContext>;
    /// Update session model metadata and change the token counter
    async fn update_session_model(
        &self,
        model: String,
        provider: String,
        max_tokens: usize,
    ) -> Result<(), SessionError>;
    /// Set the token counter's model name for accurate counting
    async fn set_token_counter_model(&self, model_name: &str);
    /// Get all messages from the active session context
    async fn get_active_messages(&self) -> Option<Vec<crate::message::Message>>;
}
