use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::security::Sandbox;

pub struct FileReadTool;

#[derive(Deserialize)]
struct FileReadInput {
    path: String,
}

#[async_trait]
impl Tool for FileReadTool {
    fn name(&self) -> &str {
        "file_read"
    }

    fn description(&self) -> &str {
        "Reads the content of a file within the project. Only works for files inside the project root."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe // Reading project files is generally safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path to the file from the project root"
                }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileReadInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        // --- The Sandbox Guard ---
        let safe_path = match Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(e) => return ToolResult::error(e.to_string()),
        };

        match fs::read_to_string(&safe_path).await {
            Ok(content) => ToolResult::success(content),
            Err(e) => ToolResult::error(format!("Failed to read file: {}", e)),
        }
    }
}
