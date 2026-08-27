use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::hash::Hash;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum MessageRole {
    User,
    Assistant,
    System,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct Message {
    pub id: String,
    pub role: MessageRole,
    pub content: String,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub timestamp: DateTime<Utc>,
}

impl fmt::Display for MessageRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            MessageRole::User => "User",
            MessageRole::Assistant => "Assistant",
            MessageRole::System => "System",
            MessageRole::Tool => "Tool",
        };
        write!(f, "{s}")
    }
}

impl Message {
    pub fn new(role: MessageRole, content: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            role,
            content: content.into(),
            tool_call_id: None,
            tool_name: None,
            timestamp: Utc::now(),
        }
    }

    #[must_use]
    pub fn with_tool_metadata(mut self, id: String, name: String) -> Self {
        self.tool_call_id = Some(id);
        self.tool_name = Some(name);
        self
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn role(&self) -> &MessageRole {
        &self.role
    }

    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }

    #[must_use]
    pub fn timestamp(&self) -> &DateTime<Utc> {
        &self.timestamp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_create_message() {
        let msg = Message::new(MessageRole::User, "Hello world");
        assert_eq!(msg.role(), &MessageRole::User);
        assert_eq!(msg.content(), "Hello world");
    }
}

/// Typed message prefix for internal routing — replaces fragile string prefix detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefixedMessage {
    /// `/plan` command — plan mode activation
    Plan(String),
    /// Tool execution output sent back to the LLM
    ToolOutput(String),
    /// Tool execution error — no LLM trigger
    ToolError(String),
    /// User approved stdout — send back to LLM
    UserApprovedStdout(String),
    /// Normal user message
    Normal(String),
}

impl PrefixedMessage {
    #[must_use]
    pub fn parse(text: &str) -> Self {
        if let Some(stripped) = text.strip_prefix("[PLAN] ") {
            PrefixedMessage::Plan(stripped.to_string())
        } else if let Some(stripped) = text.strip_prefix("[TOOL_OUTPUT] ") {
            PrefixedMessage::ToolOutput(stripped.to_string())
        } else if let Some(stripped) = text.strip_prefix("[TOOL_ERROR] ") {
            PrefixedMessage::ToolError(stripped.to_string())
        } else if let Some(stripped) = text.strip_prefix("[USER_APPROVED_STDOUT] ") {
            PrefixedMessage::UserApprovedStdout(stripped.to_string())
        } else {
            PrefixedMessage::Normal(text.to_string())
        }
    }
}
