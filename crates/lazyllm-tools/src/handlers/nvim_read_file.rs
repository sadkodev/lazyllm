use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;
use crate::field_aliases::normalize_field_aliases;
use lazyllm_core::editor::EditorClient;

pub struct NvimReadFileTool {
    agent_ctx: std::sync::Arc<dyn EditorClient>,
}

impl NvimReadFileTool {
    pub fn new(agent_ctx: std::sync::Arc<dyn EditorClient>) -> Self {
        Self { agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimReadFileTool {
    fn name(&self) -> &'static str {
        "nvim_read_file"
    }

    fn description(&self) -> &'static str {
        "Read a file from disk. If the user is currently editing the file in Neovim, returns the file content with editor position context. Prefer this over shell_command (cat) when the user has Neovim connected."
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

    fn normalize_input(&self, mut input: Value) -> Value {
        normalize_field_aliases(&mut input, &[("path", "file"), ("filepath", "file")]);
        input
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        // Auto-populate file from editor context if missing
        let current_pos = self.agent_ctx.current_position().await;
        
        let file = input.get("file")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| current_pos.as_ref().map(|p| p.file.clone()))
            .unwrap_or_default();

        // Check if the user is currently editing this file
        let editor_note = self.agent_ctx.current_position().await
            .filter(|pos| pos.file == file)
            .map(|pos| format!("\n\n[NVIM CONTEXT: User is editing this file at line {}, column {} in buffer {}]\n", pos.line, pos.column, pos.buffer_nr))
            .unwrap_or_default();

        match tokio::fs::read_to_string(&file).await {
            Ok(content) => {
                let result = format!("Content of {file}:{editor_note}\n{content}\n{editor_note}");
                ToolResult::success(result)
            }
            Err(e) => ToolResult::error(format!("ERROR: Failed to read {file}: {e}. HINT: Verify the file path exists and is accessible.")),
        }
    }
}


#[derive(Debug, Deserialize, Serialize)]
pub struct NvimReadFileInput {
    pub file: String,
}
// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct NvimReadFileOutput {
    pub file: String, pub content: String, pub editor_note: String
}

#[async_trait]
impl TypedTool for NvimReadFileTool {
    const NAME: &'static str = "nvim_read_file";
    type Args = NvimReadFileInput;
    type Output = NvimReadFileOutput;
    type Error = ToolResult;

    fn description(&self) -> &'static str { "Reads a file from disk via Neovim editor context." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, args: Self::Args, _root_path: &Path) -> Result<Self::Output, Self::Error> {
                let content = tokio::fs::read_to_string(&args.file).await.map_err(|e| ToolResult::error(format!("Read error: {e}")))?;
        Ok(NvimReadFileOutput { file: args.file.clone(), content, editor_note: args.file.clone() })
    }
}
