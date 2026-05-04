use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::editor::state::AgentContext;

pub struct NvimReadFileTool {
    agent_ctx: AgentContext,
}

impl NvimReadFileTool {
    pub fn new(agent_ctx: AgentContext) -> Self {
        Self { agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimReadFileTool {
    fn name(&self) -> &str {
        "nvim_read_file"
    }

    fn description(&self) -> &str {
        "Read a file from disk. If the user is currently editing the file in Neovim, returns the file content with editor position context. Prefer this over file_read when the user has Neovim connected."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Absolute path of the file to read" }
            },
            "required": ["file"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let file = input["file"].as_str().unwrap_or("").to_string();

        // Check if the user is currently editing this file
        let editor_note = self.agent_ctx.current_position().await
            .filter(|pos| pos.file == file)
            .map(|pos| format!("\n\n[NVIM CONTEXT: User is editing this file at line {}, column {} in buffer {}]\n", pos.line, pos.column, pos.buffer_nr))
            .unwrap_or_default();

        match tokio::fs::read_to_string(&file).await {
            Ok(content) => {
                let result = format!("Content of {}:{}\n{}\n{}", file, editor_note, content, editor_note);
                ToolResult::success(result)
            }
            Err(e) => ToolResult::error(format!("Failed to read {}: {}", file, e)),
        }
    }
}
