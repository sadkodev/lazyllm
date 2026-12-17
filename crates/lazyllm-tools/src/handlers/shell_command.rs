use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tracing::info;

use lazyllm_core::security::RiskLevel;
use lazyllm_core::guardian::Guardian;
use lazyllm_core::shell_resolver;
use lazyllm_core::shell_classify;
use lazyllm_core::tool::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;
use crate::field_aliases::normalize_field_aliases;

pub struct ShellCommandTool;

#[derive(Deserialize, Serialize)]
pub struct ShellCommandInput {
    command: String,
    #[serde(default)]
    stdin: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    args: Vec<String>,
}

#[async_trait]
impl Tool for ShellCommandTool {
    fn name(&self) -> &'static str { "shell_command" }

    fn description(&self) -> &'static str {
        "Executes a shell command in the project root. Supports pipes (|), redirects (>, <, >>), operators (&&, ||, ;), and stdin. Returns structured output with exit_code, stdout, and stderr separated."
    }

    fn risk_level(&self) -> RiskLevel { RiskLevel::High }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "Shell command to run. Supports pipes (grep -rn TODO . | wc -l), redirects (echo hi > file.txt), operators (cmd1 && cmd2), and all standard shell syntax."
                },
                "stdin": {
                    "type": "string",
                    "description": "Optional data to pipe to the command's stdin. Example: {\"stdin\": \"hello world\"} with command \"sed 's/h/H/'\" pipes 'hello world' into sed."
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": "Optional timeout in seconds. Default 30."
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
                "ERROR: Invalid input: {e}. HINT: Use format: {{\"command\": \"ls -la\", \"stdin\": \"optional\", \"args\": []}}"
            )),
        };

        info!("SHELL_CMD_INPUT | command={}", input.command);

        let mut full_command = input.command.clone();
        if !input.args.is_empty() {
            full_command.push(' ');
            full_command.push_str(&input.args.join(" "));
        }

        let base_cmd = shell_classify::base_command_token(&full_command)
            .unwrap_or_else(|| {
                full_command.split_whitespace().next().unwrap_or("").to_string()
            });

        if let Some(path) = lazyllm_core::shell_scope::workspace_escape(&full_command, root_path) {
            tracing::warn!("SHELL_SCOPE_BLOCK | path={} | command={}", path, &full_command[..full_command.ceil_char_boundary(200.min(full_command.len()))]);
            return ToolResult::error(format!(
                "BLOCKED: `{path}` is outside the workspace. Shell commands may only access files inside the project directory."
            ));
        }

        let risk = Guardian::classify_command(&full_command);
        if risk == RiskLevel::Critical || risk == RiskLevel::High {
            return ToolResult::error(format!(
                "ERROR: Command '{base_cmd}' blocked for safety (risk: {risk:?}). HINT: Use safer alternatives."
            ));
        }

        if base_cmd == "tree" && !full_command.contains("-L") {
            full_command = format!("{full_command} -L 3 -I 'target|.git|node_modules|dist|build|.next|.astro|__pycache__|.cache|.env*' --dirsfirst");
        }

        info!("SHELL_CMD_RESOLVED | base={} risk={:?} full={}", base_cmd, risk, &full_command[..full_command.len().min(200)]);

        let invocation = match if input.stdin.is_some() {
            shell_resolver::resolve_with_stdin(&full_command, input.stdin.as_ref().unwrap())
        } else {
            shell_resolver::resolve(&full_command)
        } {
            Ok(inv) => inv,
            Err(e) => return ToolResult::error(format!("ERROR: Command resolution failed: {e}")),
        };

        if invocation.use_shell {
            info!("SHELL_CMD_MODE | sh -c (pipes/operators detected)");
        } else {
            info!("SHELL_CMD_MODE | exec form (safe, no shell)");
        }

        let timeout_secs = input.timeout_secs.unwrap_or(30);

        let mut cmd = Command::new(&invocation.argv[0]);
        if invocation.argv.len() > 1 {
            cmd.args(&invocation.argv[1..]);
        }
        cmd.current_dir(root_path);
        // Run in its own process group and kill on drop, so a timeout (ours or
        // the executor's outer one) never leaves the command — or the
        // grandchildren of a `sh -c` pipeline — running in the background.
        cmd.kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        cmd.stdin(if invocation.stdin_script.is_some() { Stdio::piped() } else { Stdio::null() });
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let start = std::time::Instant::now();

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return ToolResult::error(format!(
                "ERROR: Could not start '{}'. Reason: {}.",
                invocation.argv[0], e
            )),
        };
        let mut group_guard = ProcessGroupGuard::new(child.id());

        if let Some(stdin_data) = &invocation.stdin_script
            && let Some(mut stdin_pipe) = child.stdin.take()
                && let Err(e) = stdin_pipe.write_all(stdin_data.as_bytes()).await {
                    return ToolResult::error(format!("ERROR: Failed to write stdin: {e}"));
                }

        let result = match tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs),
            child.wait_with_output(),
        ).await {
            Ok(Ok(output)) => {
                group_guard.disarm();
                output
            }
            Ok(Err(e)) => return ToolResult::error(format!(
                "ERROR: Command failed: {e}"
            )),
            Err(_) => return ToolResult::error(format!(
                "ERROR: Command timed out after {timeout_secs}s (process killed)"
            )),
        };

        let duration_ms = start.elapsed().as_millis() as u64;
        let exit_code = result.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&result.stdout).to_string();
        let stderr = String::from_utf8_lossy(&result.stderr).to_string();

        info!(
            "SHELL_CMD_DONE | exit={} | stdout={}b | stderr={}b | dur={}ms | shell={}",
            exit_code, stdout.len(), stderr.len(), duration_ms, invocation.use_shell
        );

        if result.status.success() {
            ToolResult::success_with_streams(stdout, stderr, exit_code, duration_ms)
        } else if stdout.is_empty() && stderr.is_empty() {
            ToolResult::error(format!(
                "exit_code={exit_code}\nstdout_bytes=0\nstderr_bytes=0\n--- stderr ---\n(no output — command may not exist or has a syntax error)"
            ))
        } else {
            ToolResult::error_with_streams(stdout, stderr, exit_code, duration_ms)
        }
    }
}

/// Kills the spawned command's whole process group when dropped, unless
/// disarmed after the command finished normally. Covers both our own timeout
/// and the executor's outer timeout (which drops this future).
struct ProcessGroupGuard(Option<u32>);

impl ProcessGroupGuard {
    fn new(pid: Option<u32>) -> Self {
        Self(pid)
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0.take()
            && let Ok(pgid) = i32::try_from(pid)
        {
            // SAFETY: killpg only sends a signal; the group was created by us
            // via `process_group(0)`, so pgid == the child's pid.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
}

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

    fn description(&self) -> &'static str { "Executes a shell command. Returns stdout, stderr, and exit code." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::High }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "command": { "type": "string" } }, "required": ["command"] })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        let input_val = serde_json::to_value(&args).unwrap_or(json!({}));
        let result = Tool::execute(self, input_val, root_path).await;
        Ok(ShellCommandOutput {
            success: !result.is_error,
            stdout: result.stdout,
            stderr: result.stderr,
            exit_code: result.exit_code.unwrap_or(-1),
        })
    }
}
