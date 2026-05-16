use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::domain::editor::AgentCommand;
use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};
use crate::infrastructure::editor::ipc_server::SharedCommandTx;
use crate::infrastructure::editor::state::AgentContext;

pub struct NvimReplaceLinesTool {
    command_tx: SharedCommandTx,
    agent_ctx: AgentContext,
}

impl NvimReplaceLinesTool {
    pub fn new(command_tx: SharedCommandTx, agent_ctx: AgentContext) -> Self {
        Self { command_tx, agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimReplaceLinesTool {
    fn name(&self) -> &str {
        "nvim_replace_lines"
    }

    fn description(&self) -> &str {
        "Replace lines in a Neovim buffer via IPC. Waits for user idle (CursorHold) before writing. Requires lazyllm.nvim plugin connected."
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
                "start_line": { "type": "integer", "description": "1-indexed start line (will be converted to 0-indexed internally)" },
                "end_line": { "type": "integer", "description": "1-indexed exclusive end line (will be converted to 0-indexed internally)" },
                "new_lines": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Lines to replace with"
                }
            },
            "required": ["file", "buffer_nr", "start_line", "end_line", "new_lines"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        // Alias normalization
        if let Some(map) = input.as_object_mut() {
            if let Some(v) = map.remove("startLine") { map.insert("start_line".to_string(), v); }
            if let Some(v) = map.remove("endLine") { map.insert("end_line".to_string(), v); }
            if let Some(v) = map.remove("lines") { map.insert("new_lines".to_string(), v); }
            // Convert scalar text/new_text to array new_lines if new_lines missing
            if !map.contains_key("new_lines") {
                let text_value = map.remove("new_text").or_else(|| map.remove("text"));
                if let Some(text) = text_value {
                    map.insert("new_lines".to_string(), Value::Array(
                        text.as_str().unwrap_or("").lines().map(|l| Value::String(l.to_string())).collect()
                    ));
                }
            }
        }
        input
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        // Auto-populate file/buffer_nr from editor context if missing
        let current_pos = self.agent_ctx.current_position().await;
        
        let file = input.get("file")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| current_pos.as_ref().map(|p| p.file.clone()))
            .unwrap_or_default();
        
        let buffer_nr = input.get("buffer_nr")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .or_else(|| current_pos.as_ref().map(|p| p.buffer_nr))
            .unwrap_or(0);
        
        let start_line_1 = input["start_line"].as_u64().unwrap_or(1) as usize;
        let end_line_1 = input["end_line"].as_u64().unwrap_or(1) as usize;
        // Convert 1-indexed to 0-indexed for nvim_buf_set_lines
        let start_line = start_line_1.saturating_sub(1);
        let end_line = end_line_1.saturating_sub(1);
        let new_lines = input["new_lines"].as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).map(String::from).collect::<Vec<_>>())
            .unwrap_or_default();

        if new_lines.is_empty() {
            return ToolResult::error(
                "ERROR: The 'new_lines' field was empty. HINT: Pass the 'new_lines' field (array of strings) or 'new_text'/'text' (string).".to_string()
            );
        }

        if !file.is_empty() {
            self.agent_ctx.wait_for_idle(&file).await;
        }

        let guard = self.command_tx.read().await;
        match guard.as_ref() {
            None => ToolResult::success("[IPC] Neovim not connected - wrote to file instead".to_string()),
            Some(sender) => {
                let cmd = AgentCommand::ReplaceLines {
                    buffer_nr,
                    start_line,
                    end_line,
                    new_lines: new_lines.clone(),
                };
                match sender.send(cmd).await {
                    Ok(()) => ToolResult::success(format!(
                        "Applied {} line changes to buffer {} (nvim IPC)",
                        new_lines.len(),
                        buffer_nr,
                    )),
                    Err(e) => ToolResult::error(format!("ERROR: Failed to send replace-lines command to Neovim: {}. HINT: Ensure the Neovim plugin is connected and the buffer is valid.", e)),
                }
            }
        }
    }
}
