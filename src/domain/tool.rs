use crate::domain::security::RiskLevel;
use async_trait::async_trait;
use serde_json::Value;
use std::fmt;

/// Result of a tool execution.
pub struct ToolResult {
    pub output: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn success(output: impl Into<String>) -> Self {
        let mut out = output.into();
        let max_len = 10000; // Limit to 10k chars for safety
        if out.len() > max_len {
            // Find a safe UTF-8 character boundary
            let mut new_len = max_len;
            while new_len > 0 && !out.is_char_boundary(new_len) {
                new_len -= 1;
            }
            out.truncate(new_len);
            out.push_str("\n\n[TRUNCATED: Output too long...]");
        }
        Self {
            output: out,
            is_error: false,
        }
    }
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            output: message.into(),
            is_error: true,
        }
    }
}

/// The base trait for all lazyllm tools.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Unique identifier for the tool (e.g., "file_read").
    fn name(&self) -> &str;

    /// Human-readable description for the LLM to understand when to use it.
    fn description(&self) -> &str;

    /// The risk level associated with this tool.
    fn risk_level(&self) -> RiskLevel;

    /// JSON Schema of the expected input.
    fn input_schema(&self) -> Value;

    /// Validate that required fields are present. Returns Ok(()) or Err with missing fields.
    fn validate_input(&self, input: &Value) -> Result<(), String> {
        let schema = self.input_schema();
        let required = schema.get("required")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>())
            .unwrap_or_default();
        
        let mut missing = Vec::new();
        for field in &required {
            if input.get(field).is_none() {
                missing.push(field.to_string());
            }
        }
        
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!("Missing required fields: {}", missing.join(", ")))
        }
    }

    /// Normalize input aliases (e.g., startLine → start_line). Default: no-op.
    fn normalize_input(&self, input: Value) -> Value {
        input
    }

    /// Executes the tool with the given JSON input.
    async fn execute(&self, input: Value, root_path: &std::path::Path) -> ToolResult;
}

impl fmt::Debug for dyn Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tool {{ name: {} }}", self.name())
    }
}
