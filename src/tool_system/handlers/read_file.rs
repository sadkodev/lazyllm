use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};

pub struct ReadFileTool;

const READ_FILE_MAX_CHARS: usize = 4000;

#[async_trait]
impl Tool for ReadFileTool {
    fn name(&self) -> &str {
        "read_file"
    }

    fn description(&self) -> &str {
        "Read a file from disk and return its contents. Use this instead of shell_command (cat) when you need to read a file. Truncates output at 4KB. Supports path aliases: @file or file paths relative to project root."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Path to the file to read. Can be absolute or relative to the project root." }
            },
            "required": ["file"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        if let Some(map) = input.as_object_mut() {
            if let Some(v) = map.remove("path") { map.insert("file".to_string(), v); }
            if let Some(v) = map.remove("filepath") { map.insert("file".to_string(), v); }
            if let Some(v) = map.remove("filename") { map.insert("file".to_string(), v); }
        }
        input
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let file = input.get("file")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_default();

        if file.is_empty() {
            return ToolResult::error("ERROR: Missing 'file' parameter. HINT: Provide a file path, e.g. {\"file\": \"src/main.rs\"}");
        }

        let safe_path = match crate::infrastructure::security::Sandbox::resolve_safe_path(root_path, &file) {
            Ok(p) => p,
            Err(reason) => return ToolResult::error(format!(
                "ERROR: Cannot read '{}': {}. HINT: Ensure the path is within the project directory.",
                file, reason
            )),
        };

        match tokio::fs::read_to_string(&safe_path).await {
            Ok(content) => {
                if content.len() <= READ_FILE_MAX_CHARS {
                    ToolResult::success(format!("Content of {}:\n{}", file, content))
                } else {
                    let truncated = &content[..content.ceil_char_boundary(READ_FILE_MAX_CHARS)];
                    let remaining = content.len().saturating_sub(READ_FILE_MAX_CHARS);
                    ToolResult::success(format!(
                        "Content of {} (truncated, {} chars omitted):\n{}\n[...{} more chars]",
                        file, remaining, truncated, remaining
                    ))
                }
            }
            Err(e) => ToolResult::error(format!(
                "ERROR: Failed to read '{}': {}. HINT: Verify the file path exists and is accessible.",
                file, e
            )),
        }
    }
}
