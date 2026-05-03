use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct NvimInsertTool;

#[async_trait]
impl Tool for NvimInsertTool {
    fn name(&self) -> &str {
        "nvim_insert"
    }

    fn description(&self) -> &str {
        "Insert text at cursor position in Neovim via IPC. Requires lazyllm.nvim plugin connected."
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
        let file = input["file"].as_str().unwrap_or("unknown");
        let buffer_nr = input["buffer_nr"].as_u64().unwrap_or(0) as u32;
        let line = input["line"].as_u64().unwrap_or(0) as usize;
        let column = input["column"].as_u64().unwrap_or(0) as usize;
        let text = input["text"].as_str().unwrap_or("");

        // TODO: Phase 4 completion - send via IPC channel when AgentContext is wired
        ToolResult::success(format!(
            "[IPC-DRAFT] Would insert text at {}:{} in {} (buffer {})",
            line, column, file, buffer_nr
        ))
    }
}
