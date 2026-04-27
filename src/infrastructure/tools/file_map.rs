use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use walkdir::WalkDir;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct FileMapTool;

#[derive(Deserialize)]
struct FileMapInput {
    #[serde(default = "default_depth")]
    max_depth: usize,
}

fn default_depth() -> usize {
    3
}

#[async_trait]
impl Tool for FileMapTool {
    fn name(&self) -> &str {
        "map_file"
    }

    fn description(&self) -> &str {
        "Recursively lists files and directories in the project up to a specified depth."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "max_depth": {
                    "type": "integer",
                    "description": "Maximum recursion depth (default: 3)",
                    "minimum": 1
                }
            }
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileMapInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(_) => FileMapInput { max_depth: 3 },
        };

        let mut output = String::new();
        let it = WalkDir::new(root_path)
            .max_depth(input.max_depth)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                let ignore = [
                    "node_modules", ".git", "dist", ".astro", ".cache", 
                    "__pycache__", ".next", "build", ".obsidian", "target", ".fingerprint"
                ];
                !ignore.contains(&name.as_ref()) && !name.starts_with(".env") && !name.ends_with(".pyc")
            })
            .filter_map(|e| e.ok());

        for entry in it {
            let path = entry.path();
            let rel_path = path.strip_prefix(root_path).unwrap_or(path);
            
            if rel_path.to_string_lossy().is_empty() {
                continue;
            }

            let depth = entry.depth();
            let indent = "  ".repeat(depth.saturating_sub(1));
            let file_name = entry.file_name().to_string_lossy();
            
            if entry.file_type().is_dir() {
                output.push_str(&format!("{}{} /\n", indent, file_name));
            } else {
                output.push_str(&format!("{}{}\n", indent, file_name));
            }
        }

        if output.is_empty() {
            ToolResult::success("Project directory is empty.")
        } else {
            ToolResult::success(output)
        }
    }
}
