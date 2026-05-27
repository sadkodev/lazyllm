use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::events::AppEvent;
use crate::llm::{LlmMessage, NativeToolCall, ToolDefinition};
use crate::message::MessageRole;
use crate::permissions::ToolPermissions;
use crate::security::RiskLevel;
use crate::tool::{Tool, ToolResult};

/// Input for an agent-as-tool call.
#[derive(Debug, Deserialize, Serialize)]
pub struct AgentToolArgs {
    pub prompt: String,
}

/// A tool that wraps an agent loop, enabling agent composition.
///
/// Inspired by Rig's `impl Tool for Agent<M>` pattern: any agent can
/// be used as a callable tool within another agent's tool set.
///
/// Usage:
/// ```ignore
/// let sub_agent = my_agent_service.create_agent_tool("researcher");
/// main_agent.register_tool(Arc::new(sub_agent));
/// ```
pub struct AgentAsTool {
    name: String,
    description: String,
    /// Channel to the agent's event loop. Tool calls are sent here
    /// and responses arrive as AppEvent payloads.
    event_tx: mpsc::Sender<AppEvent>,
}

impl AgentAsTool {
    pub fn new(name: &str, description: &str, event_tx: mpsc::Sender<AppEvent>) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            event_tx,
        }
    }
}

#[async_trait::async_trait]
impl Tool for AgentAsTool {
    fn name(&self) -> &str { &self.name }

    fn description(&self) -> &str { &self.description }

    fn risk_level(&self) -> RiskLevel { RiskLevel::Low }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "The task prompt for the sub-agent" }
            },
            "required": ["prompt"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let args: AgentToolArgs = match serde_json::from_value(input) {
            Ok(a) => a,
            Err(e) => return ToolResult::error(format!("Invalid agent tool args: {}", e)),
        };

        // Send the prompt as a user message through the event channel.
        // The agent loop picks this up and processes it.
        let _ = self.event_tx
            .send(AppEvent::SendMessage(args.prompt))
            .await;

        // In a full implementation, we'd await the response via a oneshot channel.
        // For now, return an acknowledgment — the response arrives asynchronously.
        ToolResult::success(format!(
            "Sub-agent '{}' processing: task dispatched asynchronously. Results will appear in the next response.",
            self.name
        ))
    }
}
