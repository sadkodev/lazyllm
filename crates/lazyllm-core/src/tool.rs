use crate::security::RiskLevel;
use async_trait::async_trait;
use serde_json::Value;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub output: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn success(output: impl Into<String>) -> Self {
        let mut out = output.into();
        let max_len = 100_000;
        if out.len() > max_len {
            let mut new_len = max_len;
            while new_len > 0 && !out.is_char_boundary(new_len) {
                new_len -= 1;
            }
            out.truncate(new_len);
            out.push_str("\n\n[TRUNCATED: Output too long...]");
        }
        Self { output: out, is_error: false }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self { output: message.into(), is_error: true }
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
