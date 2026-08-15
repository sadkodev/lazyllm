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

        // Use shlex to properly split the command string into arguments,
        // handling single and double quotes. This fixes tree -I 'pattern|pattern'
        // where split_whitespace would keep the quotes as part of the argument.
        tracing::info!("SHELL_CMD_INPUT | command={}", input.command);
        let mut parts: Vec<String> = match shlex::split(&input.command) {
            Some(p) if !p.is_empty() => p,
            _ => return ToolResult::error(
                "ERROR: Missing or invalid command. HINT: Provide a command, e.g. \"command\": \"ls -la\"."
            ),
        };
        tracing::info!("SHELL_CMD_PARTS | {:?}", parts);
        let cmd_exe = parts[0].clone();

        // Add reasonable defaults for tree if not provided.
        // Prevents massive output (13208+ files) that truncates at 100K chars.
        if cmd_exe == "tree" {
            let has_L = parts.iter().any(|p| p == "-L" || p.starts_with("-L"));
            let has_I = parts.iter().any(|p| p == "-I" || p.starts_with("-I"));
            if !has_L {
                parts.push("-L".to_string());
                parts.push("3".to_string());
            }
            if !has_I {
                parts.push("-I".to_string());
                parts.push("target|.git|node_modules|dist|build|.next|.astro|__pycache__|.cache|.env*".to_string());
            }
        }

        let risk = lazyllm_core::guardian::Guardian::classify_command(&cmd_exe);
        if risk == RiskLevel::Critical || risk == RiskLevel::High {
            return ToolResult::error(format!(
                "ERROR: Command '{}' blocked for safety (risk: {:?}). HINT: Use shell_command with safer alternatives.",
                cmd_exe, risk
            ));
        }

        let mut cmd_args: Vec<String> = parts[1..].to_vec();
        cmd_args.extend(input.args.iter().cloned());

        tracing::info!("SHELL_CMD_FINAL | cmd_exe={} args={:?} root_path={}", cmd_exe, cmd_args, root_path.display());
        let cmd_args_refs: Vec<&str> = cmd_args.iter().map(|s| s.as_str()).collect();
        let output = match Command::new(&cmd_exe)
            .args(&cmd_args_refs)
            .current_dir(root_path)
            .output()
            .await
        {
            Ok(o) => o,
            Err(e) => return ToolResult::error(format!(
                "ERROR: Could not start '{}'. Reason: {}.", cmd_exe, e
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
    type Error = ToolResult; // Reuse ToolResult for TypedTool error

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
