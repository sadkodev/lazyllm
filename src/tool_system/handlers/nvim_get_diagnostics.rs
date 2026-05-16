use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::editor::AgentCommand;
use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};
use crate::infrastructure::editor::ipc_server::SharedCommandTx;
use crate::infrastructure::editor::state::AgentContext;

pub struct NvimGetDiagnosticsTool {
    command_tx: SharedCommandTx,
    agent_ctx: AgentContext,
}

impl NvimGetDiagnosticsTool {
    pub fn new(command_tx: SharedCommandTx, agent_ctx: AgentContext) -> Self {
        Self { command_tx, agent_ctx }
    }
}

#[async_trait]
impl Tool for NvimGetDiagnosticsTool {
    fn name(&self) -> &str {
        "nvim_get_diagnostics"
    }

    fn description(&self) -> &str {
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
        if let Some(map) = input.as_object_mut() {
            if let Some(v) = map.remove("path") { map.insert("file".to_string(), v); }
        }
        input
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        // Auto-populate from editor context
        let current_pos = self.agent_ctx.current_position().await;
        
        let buffer_nr = input.get("buffer_nr")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .or_else(|| current_pos.as_ref().map(|p| p.buffer_nr))
            .unwrap_or(0);

        let guard = self.command_tx.read().await;
        match guard.as_ref() {
            None => ToolResult::error("ERROR: Neovim is not connected. HINT: Open Neovim with the lazyllm.nvim plugin attached and try again."),
            Some(sender) => {
                let cmd = AgentCommand::ExecCommand {
                    command: format!("lua vim.diagnostic.get({})", buffer_nr),
                };
                match sender.send(cmd).await {
                    Ok(()) => ToolResult::success(format!(
                        "Diagnostics requested for buffer {}. The result will be in the next message.",
                        buffer_nr
                    )),
                    Err(e) => ToolResult::error(format!("ERROR: Failed to request diagnostics from Neovim: {}. HINT: Ensure the Neovim plugin is connected and the buffer is valid.", e)),
                }
            }
        }
    }
}
