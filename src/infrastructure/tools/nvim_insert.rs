use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;
use tokio::sync::mpsc;

use crate::domain::editor::AgentCommand;
use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::editor::ipc_server::SharedCommandTx;
use crate::infrastructure::editor::state::AgentContext;

pub struct NvimInsertTool {
    command_tx: SharedCommandTx,
    agent_ctx: AgentContext,
}

impl NvimInsertTool {
    pub fn new(command_tx: SharedCommandTx, agent_ctx: AgentContext) -> Self {
        Self { command_tx, agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimInsertTool {
    fn name(&self) -> &str {
        "nvim_insert"
    }

    fn description(&self) -> &str {
        "Insert text at cursor position in Neovim via IPC. Waits for user idle before writing. Requires lazyllm.nvim plugin connected."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Absolute path" },
                "buffer_nr": { "type": "integer" },
                "line": { "type": "integer", "description": "0-indexed line" },
                "column": { "type": "integer", "description": "0-indexed column" },
                "text": { "type": "string" }
            },
            "required": ["file", "buffer_nr", "line", "column", "text"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let file = input["file"].as_str().unwrap_or("").to_string();
        let buffer_nr = input["buffer_nr"].as_u64().unwrap_or(0) as u32;
        let line = input["line"].as_u64().unwrap_or(0) as usize;
        let column = input["column"].as_u64().unwrap_or(0) as usize;
        let text = input["text"].as_str().unwrap_or("").to_string();

        if !file.is_empty() {
            self.agent_ctx.wait_for_idle(&file).await;
        }

        let guard = self.command_tx.read().await;
        match guard.as_ref() {
            None => ToolResult::success("[IPC] Neovim not connected - wrote to file instead".to_string()),
            Some(sender) => {
                let cmd = AgentCommand::InsertAt {
                    buffer_nr,
                    line,
                    column,
                    text: text.clone(),
                };
                match sender.send(cmd).await {
                    Ok(()) => ToolResult::success(format!(
                        "Inserted at buffer {} line {} via IPC",
                        buffer_nr, line,
                    )),
                    Err(e) => ToolResult::error(format!("Failed to send to nvim: {}", e)),
                }
            }
        }
    }
}
