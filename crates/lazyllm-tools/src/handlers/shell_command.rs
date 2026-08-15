use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use tokio::process::Command;

use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;
use crate::field_aliases::normalize_field_aliases;

pub struct ShellCommandTool;

#[derive(Deserialize, Serialize)]
pub struct ShellCommandInput {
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
        normalize_field_aliases(&mut input, &[("cmd", "command")]);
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

        // Build the full command string
        let mut full_cmd = input.command.clone();
        if !input.args.is_empty() {
            full_cmd.push(' ');
            full_cmd.push_str(&input.args.join(" "));
        }

        tracing::info!("SHELL_CMD_INPUT | command={}", full_cmd);

        // Classify risk using the command's first word
        let cmd_exe = full_cmd.split_whitespace().next().unwrap_or("").to_string();
        if cmd_exe.is_empty() {
            return ToolResult::error(
                "ERROR: Missing command. HINT: Provide a command, e.g. \"command\": \"ls -la\"."
            );
        }

        let risk = lazyllm_core::guardian::Guardian::classify_command(&cmd_exe);
        if risk == RiskLevel::Critical || risk == RiskLevel::High {
            return ToolResult::error(format!(
                "ERROR: Command '{}' blocked for safety (risk: {:?}). HINT: Use shell_command with safer alternatives.",
                cmd_exe, risk
            ));
        }

        // Add reasonable defaults for tree
        let mut effective_cmd = full_cmd.clone();
        if cmd_exe == "tree" {
            let has_L = effective_cmd.contains(" -L ") || effective_cmd.ends_with(" -L") || effective_cmd.contains(" -L3") || effective_cmd.contains(" -L=");
            let has_I = effective_cmd.contains(" -I ");
            if !has_L {
                effective_cmd.push_str(" -L 3");
            }
            if !has_I {
                effective_cmd.push_str(" -I 'target|.git|node_modules|dist|build|.next|.astro|__pycache__|.cache|.env*'");
            }
            effective_cmd.push_str(" --dirsfirst");
        }

        tracing::info!("SHELL_CMD_FINAL | effective_cmd={}", effective_cmd);

        // Use /bin/sh -c to support shell operators (&&, ||, |, >, ;)
        // The Guardian blocks dangerous commands (rm -rf, sudo, etc.)
        // so running through sh is safe.
        let output = match Command::new("/bin/sh")
            .arg("-c")
            .arg(&effective_cmd)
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


// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct ShellCommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

#[async_trait]
impl TypedTool for ShellCommandTool {
    const NAME: &'static str = "shell_command";
    type Args = ShellCommandInput;
    type Output = ShellCommandOutput;
    type Error = ToolResult;

    fn description(&self) -> &str { "Executes a shell command in the project root. Returns stdout, stderr, and exit code." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::High }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "command": { "type": "string" } }, "required": ["command"] })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        use tokio::process::Command;
        let parts: Vec<&str> = args.command.split_whitespace().collect();
        let (cmd, rest_args) = if parts.is_empty() {
            return Err(ToolResult::error("ERROR: Empty command".to_string()));
        } else {
            (parts[0], &parts[1..])
        };

        let mut full_args: Vec<&str> = rest_args.to_vec();
        full_args.extend(args.args.iter().map(|s| s.as_str()));

        let output = Command::new(cmd)
            .args(&full_args)
            .current_dir(root_path)
            .output()
            .await
            .map_err(|e| ToolResult::error(format!("ERROR: Command '{}' not found or failed: {}", cmd, e)))?;

        Ok(ShellCommandOutput {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            exit_code: output.status.code().unwrap_or(-1),
        })
    }
}
