use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use tokio::fs;

use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};
use lazyllm_core::typed_tool::TypedTool;

pub struct FileReplaceTool;

#[derive(Deserialize, Serialize)]
pub struct FileReplaceInput {
    path: String,
    old_string: String,
    new_string: String,
}

#[async_trait]
impl Tool for FileReplaceTool {
    fn name(&self) -> &'static str {
        "replace_in_file"
    }

    fn description(&self) -> &'static str {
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
            Err(_) => return ToolResult::error("ERROR: Invalid input. HINT: Use format: {\"name\": \"file_replace\", \"input\": {\"path\": \"...\", \"old_string\": \"...\", \"new_string\": \"...\"}}".to_string()),
        };

        let safe_path = match lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &input.path) {
            Ok(p) => p,
            Err(_) => return ToolResult::error(format!("ERROR: Security error resolving path '{}'. HINT: Ensure the path is within the allowed workspace.", input.path)),
        };

        let content = match fs::read_to_string(&safe_path).await {
            Ok(c) => c,
            Err(e) => return ToolResult::error(format!("ERROR: Could not read '{}'. Reason: {}. HINT: Check if the file exists and is readable.", input.path, e)),
        };

        if !content.contains(&input.old_string) {
            return ToolResult::error(format!("ERROR: old_string not found in '{}'. HINT: Use shell_command with 'grep' or 'rg' to find the exact text. Ensure spaces, tabs, and newlines match exactly.", input.path));
        }

        // Count occurrences for safety
        let count = content.matches(&input.old_string).count();
        if count > 1 {
            return ToolResult::error(format!("ERROR: old_string appears {} times in '{}'. HINT: Add more surrounding context to old_string to make the match unique.", count, input.path));
        }

        let new_content = content.replace(&input.old_string, &input.new_string);
        
        match fs::write(&safe_path, new_content).await {
            Ok(()) => ToolResult::success(format!("Successfully replaced text in {}. 1 occurrence updated.", input.path)),
            Err(e) => ToolResult::error(format!("ERROR: Could not write '{}'. Reason: {}. HINT: Check if the file exists and is writable.", input.path, e)),
        }
    }
}

// ── TypedTool implementation ──

#[derive(Debug, Serialize)]
pub struct FileReplaceOutput {
    pub path: String, pub success: bool, pub message: String
}

#[async_trait]
impl TypedTool for FileReplaceTool {
    const NAME: &'static str = "replace_in_file";
    type Args = FileReplaceInput;
    type Output = FileReplaceOutput;
    type Error = ToolResult;

    fn description(&self) -> &'static str { "Surgically replaces a specific string in a file." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Medium }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        let safe_path = lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &args.path)
            .map_err(|e| ToolResult::error(format!("ERROR: {e}")))?;
        let content = tokio::fs::read_to_string(&safe_path).await.map_err(|e| ToolResult::error(format!("Read error: {e}")))?;
        if !content.contains(&args.old_string) {
            return Err(ToolResult::error("old_string not found in file"));
        }
        let new_content = content.replace(&args.old_string, &args.new_string);
        tokio::fs::write(&safe_path, new_content).await.map_err(|e| ToolResult::error(format!("Write error: {e}")))?;
        Ok(FileReplaceOutput { path: args.path.clone(), success: true, message: "Replaced text".into() })
    }
}
