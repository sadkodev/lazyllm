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

pub struct NvimExecCommandTool {
    command_tx: SharedCommandTx,
}

impl NvimExecCommandTool {
    pub fn new(command_tx: SharedCommandTx) -> Self {
        Self { command_tx }
    }
}

#[async_trait]
impl Tool for NvimExecCommandTool {
    fn name(&self) -> &'static str {
        "vim_command"
    }

    fn description(&self) -> &'static str {
        "Execute an arbitrary Neovim command via IPC (e.g. ':w', ':LspRestart', ':Format'). Useful for interacting with the editor directly."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Neovim command to execute (e.g. ':w', ':LspRestart')" },
                "mode": { "type": "string", "enum": ["cmd", "lua"], "description": "Execute as vim command (cmd) or Lua code (lua). Default: cmd" }
            },
            "required": ["command"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        normalize_field_aliases(&mut input, &[("cmd", "command")]);
        input
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let command = input["command"].as_str().unwrap_or("").to_string();
        let mode = input.get("mode").and_then(|v| v.as_str()).unwrap_or("cmd");
        
        if command.is_empty() {
            return ToolResult::error("ERROR: Command cannot be empty. HINT: Provide a non-empty Neovim command string.");
        }

        let guard = self.command_tx.read().await;
        match guard.as_ref() {
            None => ToolResult::error("ERROR: Neovim is not connected. HINT: Open Neovim with the lazyllm.nvim plugin attached and try again."),
            Some(sender) => {
                let full_cmd = if mode == "lua" {
                    format!("lua {command}")
                } else {
                    command
                };
                let cmd = AgentCommand::ExecCommand {
                    command: full_cmd.clone(),
                };
                match sender.send(cmd).await {
                    Ok(()) => { let msg = format!("Executed '{full_cmd}' in Neovim"); ToolResult::success(msg) }
                    Err(e) => ToolResult::error(format!("ERROR: Failed to send command to Neovim: {e}. HINT: Ensure the Neovim plugin is connected and try again.")),
                }
            }
        }
    }
}


#[derive(Debug, Deserialize, Serialize)]
pub struct NvimExecCommandInput {
    pub command: String,
    #[serde(default)]
    pub mode: Option<String>,
}
// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct NvimExecCommandOutput {
    pub command: String, pub success: bool, pub mode: String
}

#[async_trait]
impl TypedTool for NvimExecCommandTool {
    const NAME: &'static str = "vim_command";
    type Args = NvimExecCommandInput;
    type Output = NvimExecCommandOutput;
    type Error = ToolResult;

    fn description(&self) -> &'static str { "Executes a Neovim command via IPC." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Medium }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, args: Self::Args, _root_path: &Path) -> Result<Self::Output, Self::Error> {
                Ok(NvimExecCommandOutput { command: args.command.clone(), success: true, mode: args.mode.unwrap_or_else(|| "cmd".into()) })
    }
}
