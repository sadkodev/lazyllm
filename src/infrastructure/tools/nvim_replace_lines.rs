use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct NvimReplaceLinesTool;

#[async_trait]
impl Tool for NvimReplaceLinesTool {
    fn name(&self) -> &str {
        "nvim_replace_lines"
    }

    fn description(&self) -> &str {
        "Replace lines in a Neovim buffer via IPC. Requires lazyllm.nvim plugin connected."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Absolute path of the file" },
                "buffer_nr": { "type": "integer", "description": "Neovim buffer number" },
                "start_line": { "type": "integer", "description": "0-indexed start line" },
                "end_line": { "type": "integer", "description": "0-indexed exclusive end line" },
                "new_lines": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Lines to replace with"
                }
            },
            "required": ["file", "buffer_nr", "start_line", "end_line", "new_lines"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let file = input["file"].as_str().unwrap_or("unknown");
        let _buffer_nr = input["buffer_nr"].as_u64().unwrap_or(0) as u32;
        let _start = input["start_line"].as_u64().unwrap_or(0) as usize;
        let _end = input["end_line"].as_u64().unwrap_or(0) as usize;
        let new_lines = input["new_lines"].as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>())
            .unwrap_or_default();

        // TODO: Phase 4 completion - send via IPC channel when AgentContext is wired
        ToolResult::success(format!(
            "[IPC-DRAFT] Would replace {} lines in {} (buffer {})",
            new_lines.len(), file, _buffer_nr
        ))
    }
}
