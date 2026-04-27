use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::security::Sandbox;

pub struct FileWriteTool;

#[derive(Deserialize)]
struct FileWriteInput {
    path: String,
    content: String,
}

#[async_trait]
impl Tool for FileWriteTool {
    fn name(&self) -> &str {
        "file_write"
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
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        let safe_path = match Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(e) => return ToolResult::error(e.to_string()),
        };

        // Create parent directories if they don't exist
        if let Some(parent) = safe_path.parent() {
            if let Err(e) = fs::create_dir_all(parent).await {
                return ToolResult::error(format!("Failed to create directories: {}", e));
            }
        }

        match fs::write(&safe_path, input.content).await {
            Ok(_) => ToolResult::success(format!("Successfully wrote to {}", input.path)),
            Err(e) => ToolResult::error(format!("Failed to write file: {}", e)),
        }
    }
}
