use crate::security::RiskLevel;
use async_trait::async_trait;
use serde_json::Value;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub is_error: bool,
    pub output: String,
}

const MAX_OUTPUT: usize = 100_000;

fn truncate_output(s: &mut String) {
    if s.len() > MAX_OUTPUT {
        let mut new_len = MAX_OUTPUT;
        while new_len > 0 && !s.is_char_boundary(new_len) {
            new_len -= 1;
        }
        s.truncate(new_len);
        s.push_str("\n\n[TRUNCATED: Output too long...]");
    }
}

fn format_output(stdout: &str, stderr: &str, exit_code: Option<i32>, is_error: bool) -> String {
    let mut out = String::new();
    if let Some(code) = exit_code {
        out.push_str(&format!("exit_code={}\n", code));
    }
    out.push_str(&format!("stdout_bytes={}\n", stdout.len()));
    out.push_str(&format!("stderr_bytes={}\n", stderr.len()));
    if !stdout.is_empty() {
        out.push_str("--- stdout ---\n");
        out.push_str(stdout);
        out.push('\n');
    }
    if !stderr.is_empty() {
        out.push_str("--- stderr ---\n");
        out.push_str(stderr);
        out.push('\n');
    }
    if stdout.is_empty() && stderr.is_empty() && is_error {
        out.push_str("(no output)\n");
    }
    out
}

impl ToolResult {
    pub fn success(output: impl Into<String>) -> Self {
        let stdout = output.into();
        let mut stdout_truncated = stdout.clone();
        truncate_output(&mut stdout_truncated);
        let output_field = if stdout.is_empty() {
            format_output(&stdout_truncated, "", Some(0), false)
        } else {
            stdout_truncated.clone()
        };
        Self {
            stdout: stdout_truncated,
            stderr: String::new(),
            exit_code: Some(0),
            duration_ms: None,
            is_error: false,
            output: output_field,
        }
    }

    pub fn success_with_streams(stdout: impl Into<String>, stderr: impl Into<String>, exit_code: i32, duration_ms: u64) -> Self {
        let mut stdout = stdout.into();
        let mut stderr = stderr.into();
        truncate_output(&mut stdout);
        truncate_output(&mut stderr);
        let formatted = format_output(&stdout, &stderr, Some(exit_code), false);
        Self {
            stdout: stdout.clone(),
            stderr,
            exit_code: Some(exit_code),
            duration_ms: Some(duration_ms),
            is_error: false,
            output: formatted,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        let msg = message.into();
        Self {
            stdout: String::new(),
            stderr: msg.clone(),
            exit_code: None,
            duration_ms: None,
            is_error: true,
            output: msg,
        }
    }

    pub fn error_with_streams(stdout: impl Into<String>, stderr: impl Into<String>, exit_code: i32, duration_ms: u64) -> Self {
        let mut stdout = stdout.into();
        let mut stderr = stderr.into();
        truncate_output(&mut stdout);
        truncate_output(&mut stderr);
        let formatted = format_output(&stdout, &stderr, Some(exit_code), true);
        Self {
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            exit_code: Some(exit_code),
            duration_ms: Some(duration_ms),
            is_error: true,
            output: formatted,
        }
    }
}

impl fmt::Display for ToolResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.output)
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn risk_level(&self) -> RiskLevel;
    fn input_schema(&self) -> Value;
    fn validate_input(&self, input: &Value) -> Result<(), String> {
        let schema = self.input_schema();
        let required = schema.get("required")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut missing = Vec::new();
        for field in &required {
            if input.get(field).is_none() { missing.push(field.to_string()); }
        }
        if missing.is_empty() { Ok(()) } else { Err(format!("Missing required fields: {}", missing.join(", "))) }
    }
    fn normalize_input(&self, input: Value) -> Value { input }
    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult;
}

impl fmt::Debug for dyn Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tool {{ name: {} }}", self.name())
    }
}
