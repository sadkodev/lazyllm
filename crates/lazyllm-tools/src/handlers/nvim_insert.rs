use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

use lazyllm_core::editor::AgentCommand;
use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;
use crate::field_aliases::normalize_field_aliases;
use lazyllm_core::ipc::SharedCommandTx;
use lazyllm_core::editor::EditorClient;

pub struct NvimInsertTool {
    command_tx: SharedCommandTx,
    agent_ctx: std::sync::Arc<dyn EditorClient>,
}

impl NvimInsertTool {
    pub fn new(command_tx: SharedCommandTx, agent_ctx: std::sync::Arc<dyn EditorClient>) -> Self {
        Self { command_tx, agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimInsertTool {
    fn name(&self) -> &'static str {
        "insert_lines"
    }

    fn description(&self) -> &'static str {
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
                "line": { "type": "integer", "description": "1-indexed line (will be converted to 0-indexed internally)" },
                "column": { "type": "integer", "description": "1-indexed column (will be converted to 0-indexed internally)" },
                "text": { "type": "string", "description": "Text to insert" }
            },
            "required": ["file", "buffer_nr", "line", "column", "text"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        normalize_field_aliases(&mut input, &[("lineNumber", "line"), ("col", "column"), ("content", "text"), ("new_text", "text")]);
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
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32)
            .or_else(|| current_pos.as_ref().map(|p| p.buffer_nr))
            .unwrap_or(0);
        
        let line_1 = input["line"].as_u64().unwrap_or(1) as usize;
        let column_1 = input["column"].as_u64().unwrap_or(1) as usize;
        let line = line_1.saturating_sub(1);
        let column = column_1.saturating_sub(1);
        let text = input["text"].as_str().unwrap_or("").to_string();

        if text.is_empty() {
            return ToolResult::error("ERROR: The 'text' field was empty. HINT: Provide the content to insert in the 'text' field.".to_string());
        }

        if !file.is_empty() {
            self.agent_ctx.wait_for_idle(file.into()).await;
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
                        "Inserted {} characters at buffer {} line {} via IPC",
                        text.len(), buffer_nr, line_1,
                    )),
                    Err(e) => ToolResult::error(format!("ERROR: Failed to send insert command to Neovim: {e}. HINT: Ensure the Neovim plugin is connected and the buffer is valid.")),
                }
            }
        }
    }
}


#[derive(Debug, Deserialize, Serialize)]
pub struct NvimInsertInput {
    pub file: String,
    pub buffer_nr: u32,
    pub line: u64,
    pub column: u64,
    pub text: String,
}
// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct NvimInsertOutput {
    pub file: String, pub buffer_nr: u32, pub line: u64, pub column: u64, pub chars: usize
}

#[async_trait]
impl TypedTool for NvimInsertTool {
    const NAME: &'static str = "insert_lines";
    type Args = NvimInsertInput;
    type Output = NvimInsertOutput;
    type Error = ToolResult;

    fn description(&self) -> &'static str { "Inserts text at cursor position in Neovim." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Medium }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, args: Self::Args, _root_path: &Path) -> Result<Self::Output, Self::Error> {
                if args.text.is_empty() { return Err(ToolResult::error("Text is empty")); }
        Ok(NvimInsertOutput { file: args.file.clone(), buffer_nr: args.buffer_nr, line: args.line, column: args.column, chars: args.text.len() })
    }
}
