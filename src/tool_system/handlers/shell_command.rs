use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::process::Command;

use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};

pub struct ShellCommandTool;

#[derive(Deserialize)]
struct ShellCommandInput {
    command: String,
    #[serde(default)]
    args: Vec<String>,
}

#[async_trait]
impl Tool for ShellCommandTool {
    fn name(&self) -> &str {
        "shell_command"
    }

    fn description(&self) -> &str {
        "Executes a shell command in the project root and returns the output (stdout/stderr)."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::High
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "Shell command to run. Can include arguments, pipes, redirects. Example: 'grep -r pattern src/'"
                },
                "args": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Additional arguments appended to command. Usually empty []."
                }
            },
            "required": ["command"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        if let Some(map) = input.as_object_mut() {
            if let Some(v) = map.remove("cmd") {
                map.insert("command".to_string(), v);
            }
        }
        input
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: ShellCommandInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!(
                "ERROR: Invalid input: {}. HINT: Use format: {{\"name\": \"shell_command\", \"input\": {{\"command\": \"ls -la\", \"args\": []}}}}",
                e
            )),
        };

        let mut full_cmd = input.command.clone();
        if !input.args.is_empty() {
            full_cmd.push(' ');
            full_cmd.push_str(&input.args.join(" "));
        }

        let cmd_exe = match full_cmd.split_whitespace().next() {
            Some(c) => c.to_string(),
            None => return ToolResult::error(
                "ERROR: Missing command. HINT: Provide a command, e.g. \"command\": \"ls -la\"."
            ),
        };

        let risk = crate::infrastructure::security::Guardian::classify_command(&cmd_exe);
        if risk == RiskLevel::Critical || risk == RiskLevel::High {
            return ToolResult::error(format!(
                "ERROR: Command '{}' blocked for safety (risk: {:?}). HINT: Use shell_command with safer alternatives.",
                cmd_exe, risk
            ));
        }

        // Auto-ignore massive dirs if using 'tree'
        if cmd_exe == "tree" && !full_cmd.contains("-I") {
            full_cmd = format!("{} -I 'node_modules|.git|dist|.astro|.cache|__pycache__|*.pyc|.next|build|.env*|.obsidian|target' --dirsfirst", full_cmd);
        }

        let output = match Command::new("/bin/sh")
            .arg("-c")
            .arg(&full_cmd)
            .current_dir(root_path)
            .output()
            .await
        {
            Ok(o) => o,
            Err(e) => return ToolResult::error(format!(
                "ERROR: Could not start shell. Reason: {}.", e
            )),
        };

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            ToolResult::success(stdout.to_string())
        } else {
            let code = output.status.code().unwrap_or(-1);
            if stdout.is_empty() && stderr.is_empty() {
                ToolResult::error(format!(
                    "ERROR: Command exited with code {}. No output. HINT: The command may not exist, has a syntax error, or lacks permissions. Try running with --help or check the command name.",
                    code
                ))
            } else {
                ToolResult::error(format!(
                    "ERROR: Command exited with code {}. STDOUT:\n{}\nSTDERR:\n{}",
                    code, stdout, stderr
                ))
            }
        }
    }
}
