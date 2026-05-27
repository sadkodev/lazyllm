use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;
use lazyllm_core::sandbox::Sandbox;

pub struct FileWriteTool;

#[derive(Deserialize, Serialize)]
pub struct FileWriteInput {
    path: String,
    content: String,
}

#[async_trait]
impl Tool for FileWriteTool {
    fn name(&self) -> &str {
        "write_file"
    }

    fn description(&self) -> &str {
        "Writes content to a file within the project. If the file exists, it will be overwritten."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium // Writing files has some risk
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path to the file from the project root"
                },
                "content": {
                    "type": "string",
                    "description": "The content to write to the file"
                }
            },
            "required": ["path", "content"]
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileWriteInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!(
                "ERROR: Invalid input: {}. HINT: Use format: {{\"name\": \"file_write\", \"input\": {{\"path\": \"/path/to/file\", \"content\": \"...\"}}}}",
                e
            )),
        };

        let safe_path = match Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(e) => return ToolResult::error(format!(
                "ERROR: {}. HINT: Provide a path inside the project root.", e
            )),
        };

        // Create parent directories if they don't exist
        if let Some(parent) = safe_path.parent() {
            if let Err(e) = fs::create_dir_all(parent).await {
                return ToolResult::error(format!(
                    "ERROR: Failed to create directories: {}. HINT: Check directory permissions.", e
                ));
            }
        }

        match fs::write(&safe_path, input.content).await {
            Ok(_) => ToolResult::success(format!("Successfully wrote to {}", input.path)),
            Err(e) => ToolResult::error(format!(
                "ERROR: Could not write '{}'. Reason: {}. HINT: Check parent directories exist, or the file is not read-only.",
                input.path, e
            )),
        }
    }
}


// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct FileWriteOutput {
    pub path: String,
    pub success: bool,
    pub message: String,
}

#[async_trait]
impl TypedTool for FileWriteTool {
    const NAME: &'static str = "write_file";
    type Args = FileWriteInput;
    type Output = FileWriteOutput;
    type Error = ToolResult;

    fn description(&self) -> &str { "Writes content to a file within the project." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Medium }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "path": { "type": "string" }, "content": { "type": "string" } }, "required": ["path", "content"] })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        let safe_path = Sandbox::resolve_safe_path(root_path, &args.path)
            .map_err(|e| ToolResult::error(format!("Sandbox error: {}", e)))?;

        if let Some(parent) = safe_path.parent() {
            fs::create_dir_all(parent).await
                .map_err(|e| ToolResult::error(format!("Cannot create dirs: {}", e)))?;
        }

        fs::write(&safe_path, &args.content).await
            .map_err(|e| ToolResult::error(format!("Write failed: {}", e)))?;

        Ok(FileWriteOutput { path: args.path, success: true, message: "File written successfully".into() })
    }
}
