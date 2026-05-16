use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::editor::AgentCommand;
use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};
use crate::infrastructure::editor::ipc_server::SharedCommandTx;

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
    fn name(&self) -> &str {
        "nvim_exec_command"
    }

    fn description(&self) -> &str {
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
        if let Some(map) = input.as_object_mut() {
            if let Some(v) = map.remove("cmd") { map.insert("command".to_string(), v); }
        }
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
                    format!("lua {}", command)
                } else {
                    command
                };
                let cmd = AgentCommand::ExecCommand {
                    command: full_cmd.clone(),
                };
                match sender.send(cmd).await {
                    Ok(()) => { let msg = format!("Executed '{}' in Neovim", &full_cmd); ToolResult::success(msg) }
                    Err(e) => ToolResult::error(format!("ERROR: Failed to send command to Neovim: {}. HINT: Ensure the Neovim plugin is connected and try again.", e)),
                }
            }
        }
    }
}
