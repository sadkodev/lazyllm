use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::security::Sandbox;

pub struct FileDeleteTool;

#[derive(Deserialize)]
struct FileDeleteInput {
    path: String,
}

#[async_trait]
impl Tool for FileDeleteTool {
    fn name(&self) -> &str {
        "file_delete"
    }

    fn description(&self) -> &str {
        "Permanently deletes a file within the project. Use with caution."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path to the file to delete"
                }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileDeleteInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        let safe_path = match Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(e) => return ToolResult::error(e.to_string()),
        };

        if !safe_path.exists() {
            return ToolResult::error(format!("File '{}' does not exist.", input.path));
        }

        match fs::remove_file(&safe_path).await {
            Ok(_) => ToolResult::success(format!("Successfully deleted {}", input.path)),
            Err(e) => ToolResult::error(format!("Failed to delete file: {}", e)),
        }
    }
}
