use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct FileReplaceTool;

#[derive(Deserialize)]
struct FileReplaceInput {
    path: String,
    old_string: String,
    new_string: String,
}

#[async_trait]
impl Tool for FileReplaceTool {
    fn name(&self) -> &str {
        "file_replace"
    }

    fn description(&self) -> &str {
        "Surgically replaces a specific string or block of code within a file. This is safer than writing the whole file. Ensure old_string matches EXACTLY including indentation."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium // Modifying files is medium risk
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Relative path to the file" },
                "old_string": { "type": "string", "description": "The exact literal text to find and replace" },
                "new_string": { "type": "string", "description": "The new text to put in place of old_string" }
            },
            "required": ["path", "old_string", "new_string"]
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileReplaceInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        let safe_path = match crate::infrastructure::security::Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(e) => return ToolResult::error(format!("Security error: {}", e)),
        };

        let content = match fs::read_to_string(&safe_path).await {
            Ok(c) => c,
            Err(e) => return ToolResult::error(format!("Failed to read file: {}", e)),
        };

        if !content.contains(&input.old_string) {
            return ToolResult::error("The text to replace (old_string) was not found in the file. Ensure it matches exactly including spaces and newlines.");
        }

        // Count occurrences for safety
        let count = content.matches(&input.old_string).count();
        if count > 1 {
            return ToolResult::error(format!("Found {} occurrences of the old_string. For safety, please provide more context to make the replacement unique.", count));
        }

        let new_content = content.replace(&input.old_string, &input.new_string);
        
        match fs::write(&safe_path, new_content).await {
            Ok(_) => ToolResult::success(format!("Successfully replaced text in {}. 1 occurrence updated.", input.path)),
            Err(e) => ToolResult::error(format!("Failed to write changes: {}", e)),
        }
    }
}
