use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

use lazyllm_core::security::RiskLevel;
use lazyllm_core::typed_tool::{TypedTool, ToolDyn};
use crate::tool_trait::{Tool, ToolResult};
use crate::field_aliases::normalize_field_aliases;

pub struct ReadFileTool;

const READ_FILE_MAX_CHARS: usize = 4000;

// ── Legacy Tool impl ──

#[async_trait]
impl Tool for ReadFileTool {
    fn name(&self) -> &str { "read_file" }

    fn description(&self) -> &str {
        "Read a file from disk and return its contents. Use this instead of shell_command (cat) when you need to read a file. Truncates output at 4KB. Supports path aliases: @file or file paths relative to project root."
    }

    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }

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
        normalize_field_aliases(&mut input, &[("path", "file"), ("filepath", "file"), ("filename", "file")]);
        input
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let file = input.get("file").and_then(|v| v.as_str()).map(String::from).unwrap_or_default();
        if file.is_empty() {
            return ToolResult::error("ERROR: Missing 'file' parameter. HINT: Provide a file path, e.g. {\"file\": \"src/main.rs\"}");
        }
        let safe_path = match lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &file) {
            Ok(p) => p,
            Err(reason) => return ToolResult::error(format!("ERROR: Cannot read '{}': {}. HINT: Ensure the path is within the project directory.", file, reason)),
        };
        match tokio::fs::read_to_string(&safe_path).await {
            Ok(content) => {
                if content.len() <= READ_FILE_MAX_CHARS {
                    ToolResult::success(format!("Content of {}:\n{}", file, content))
                } else {
                    let truncated = &content[..content.ceil_char_boundary(READ_FILE_MAX_CHARS)];
                    let remaining = content.len().saturating_sub(READ_FILE_MAX_CHARS);
                    ToolResult::success(format!("Content of {} (truncated, {} chars omitted):\n{}\n[...{} more chars]", file, remaining, truncated, remaining))
                }
            }
            Err(e) => ToolResult::error(format!("ERROR: Failed to read '{}': {}. HINT: Verify the file path exists and is accessible.", file, e)),
        }
    }
}

// ── TypedTool implementation (Rig-style type-safe tool) ──

#[derive(Debug, Serialize, Deserialize)]
pub struct ReadFileArgs {
    pub file: String,
}

/// Error type for the typed read_file tool.
#[derive(Debug, thiserror::Error)]
pub enum ReadFileError {
    #[error("Missing file parameter")]
    MissingFile,
    #[error("Path sandbox error: {0}")]
    Sandbox(String),
    #[error("IO error: {0}")]
    Io(String),
}

/// Structured output from read_file.
#[derive(Debug, Serialize)]
pub struct ReadFileOutput {
    pub file: String,
    pub content: String,
    pub truncated: bool,
    pub omitted_chars: usize,
}

#[async_trait]
impl TypedTool for ReadFileTool {
    const NAME: &'static str = "read_file";
    type Args = ReadFileArgs;
    type Output = ReadFileOutput;
    type Error = ReadFileError;

    fn description(&self) -> &str { "Read a file from disk and return its contents." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }

    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "file": { "type": "string" } }, "required": ["file"] })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        if args.file.is_empty() {
            return Err(ReadFileError::MissingFile);
        }
        let safe_path = lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &args.file)
            .map_err(|e| ReadFileError::Sandbox(e.to_string()))?;
        let content = tokio::fs::read_to_string(&safe_path)
            .await
            .map_err(|e| ReadFileError::Io(e.to_string()))?;
        let truncated = content.len() > READ_FILE_MAX_CHARS;
        let (display, omitted) = if truncated {
            let cut = &content[..content.ceil_char_boundary(READ_FILE_MAX_CHARS)];
            (cut.to_string(), content.len() - READ_FILE_MAX_CHARS)
        } else {
            (content.clone(), 0)
        };
        Ok(ReadFileOutput { file: args.file, content: display, truncated, omitted_chars: omitted })
    }
}
