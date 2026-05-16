use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::process::Command;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct RunCommandTool;

#[derive(Deserialize)]
struct RunCommandInput {
    command: String,
    #[serde(default)]
    args: Vec<String>,
}

#[async_trait]
impl Tool for RunCommandTool {
    fn name(&self) -> &str {
        "run_command"
    }

    fn description(&self) -> &str {
        "Executes a shell command in the project root and returns the output (stdout/stderr)."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::High // Executing arbitrary commands is high risk
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The executable to run (e.g., 'ls', 'cargo', 'tree')"
                },
                "args": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "List of arguments for the command"
                }
            },
            "required": ["command", "args"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        if let Some(map) = input.as_object_mut() {
            // Alias: 'cmd' -> 'command'
            if let Some(v) = map.remove("cmd") {
                map.insert("command".to_string(), v);
            }
        }
        input
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: RunCommandInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        // Split command if model put spaces in it (e.g. "ls -la")
        let mut parts = input.command.split_whitespace();
        let cmd_exe = match parts.next() {
            Some(c) => c,
            None => return ToolResult::error("Empty command provided"),
        };
        
        let mut args: Vec<String> = parts.map(|s| s.to_string()).collect();
        args.extend(input.args.clone());

        // --- Guardian Guard ---
        let risk = crate::infrastructure::security::Guardian::classify_command(cmd_exe);
        if risk == crate::domain::security::RiskLevel::Critical || risk == crate::domain::security::RiskLevel::High {
            return ToolResult::error(format!("Command blocked by Guardian: '{}' is too risky (Risk: {:?}).", cmd_exe, risk));
        }

        // Auto-ignore massive dirs if using 'tree'
        if cmd_exe == "tree" && !args.iter().any(|a| a == "-I") {
            args.push("-I".to_string());
            args.push("node_modules|.git|dist|.astro|.cache|__pycache__|*.pyc|.next|build|.env*|.obsidian|target".to_string());
            if !args.iter().any(|a| a == "--dirsfirst") {
                args.push("--dirsfirst".to_string());
            }
        }

        let output = match Command::new(cmd_exe)
            .args(&args)
            .current_dir(root_path)
            .output()
            .await 
        {
            Ok(o) => o,
            Err(e) => return ToolResult::error(format!("Failed to start command: {}", e)),
        };

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            ToolResult::success(stdout.to_string())
        } else {
            ToolResult::error(format!("Command failed ({}):\n{}\n{}", output.status, stdout, stderr))
        }
    }
}
