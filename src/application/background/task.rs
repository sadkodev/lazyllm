use crate::domain::message::MessageRole;

#[derive(Debug, Clone)]
pub enum BgTask {
    /// Index a single message for RAG retrieval.
    IndexMessage {
        session_id: String,
        workspace: String,
        role: MessageRole,
        content: String,
        message_index: usize,
    },
    /// Trigger a checkpoint summary after N messages.
    Checkpoint {
        session_id: String,
        workspace: String,
        messages: Vec<(MessageRole, String)>,
        checkpoint_index: usize,
    },
    /// Update user profile based on recent conversation.
    UpdateProfile {
        workspace: String,
        conversation_snippet: String,
    },
}

#[derive(Debug, Clone)]
pub enum BgResult {
    Indexed(String),
    CheckpointSaved(String),
    ProfileUpdated,
    Error(String),
}
