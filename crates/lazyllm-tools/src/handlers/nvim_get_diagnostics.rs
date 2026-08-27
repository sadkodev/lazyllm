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

pub struct NvimGetDiagnosticsTool {
    command_tx: SharedCommandTx,
    agent_ctx: std::sync::Arc<dyn EditorClient>,
}

impl NvimGetDiagnosticsTool {
    pub fn new(command_tx: SharedCommandTx, agent_ctx: std::sync::Arc<dyn EditorClient>) -> Self {
        Self { command_tx, agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimGetDiagnosticsTool {
    fn name(&self) -> &'static str {
        "diagnostics"
    }

    fn description(&self) -> &'static str {
        "Get LSP diagnostics (errors, warnings, hints) from the current Neovim buffer. Returns formatted diagnostic messages with line and column numbers."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional: file to get diagnostics for (defaults to current buffer)" },
                "buffer_nr": { "type": "integer", "description": "Optional: specific buffer number (defaults to current buffer)" }
            }
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        normalize_field_aliases(&mut input, &[("path", "file")]);
        input
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        // Auto-populate from editor context
        let current_pos = self.agent_ctx.current_position().await;
        
        let buffer_nr = input.get("buffer_nr")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32)
            .or_else(|| current_pos.as_ref().map(|p| p.buffer_nr))
            .unwrap_or(0);

        let guard = self.command_tx.read().await;
        match guard.as_ref() {
            None => ToolResult::error("ERROR: Neovim is not connected. HINT: Open Neovim with the lazyllm.nvim plugin attached and try again."),
            Some(sender) => {
                let cmd = AgentCommand::ExecCommand {
                    command: format!("lua vim.diagnostic.get({buffer_nr})"),
                };
                match sender.send(cmd).await {
                    Ok(()) => ToolResult::success(format!(
                        "Diagnostics requested for buffer {buffer_nr}. The result will be in the next message."
                    )),
                    Err(e) => ToolResult::error(format!("ERROR: Failed to request diagnostics from Neovim: {e}. HINT: Ensure the Neovim plugin is connected and the buffer is valid.")),
                }
            }
        }
    }
}


#[derive(Debug, Deserialize, Serialize)]
pub struct NvimGetDiagnosticsInput {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub buffer_nr: Option<u32>,
}
// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct NvimGetDiagnosticsOutput {
    pub buffer_nr: u32, pub file: String
}

#[async_trait]
impl TypedTool for NvimGetDiagnosticsTool {
    const NAME: &'static str = "diagnostics";
    type Args = NvimGetDiagnosticsInput;
    type Output = NvimGetDiagnosticsOutput;
    type Error = ToolResult;

    fn description(&self) -> &'static str { "Gets LSP diagnostics from Neovim." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, args: Self::Args, _root_path: &Path) -> Result<Self::Output, Self::Error> {
                Ok(NvimGetDiagnosticsOutput { buffer_nr: args.buffer_nr.unwrap_or(0), file: args.file.unwrap_or_default() })
    }
}
