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
    #[serde(alias = "max_depth", default = "default_depth")]
    depth: usize,
}

fn default_depth() -> usize {
    2
}

#[async_trait]
impl Tool for FileMapTool {
    fn name(&self) -> &str {
        "map_file"
    }

    fn description(&self) -> &str {
        "Lists all files and directories with their FULL relative paths. Use this to understand the project structure without guessing."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "depth": {
                    "type": "integer",
                    "description": "Maximum recursion depth (default: 2)",
                    "minimum": 1
                }
            }
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: FileMapInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(_) => FileMapInput { depth: 2 },
        };

        let mut entries: Vec<String> = Vec::new();
        let it = WalkDir::new(root_path)
            .max_depth(input.depth)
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
            if let Ok(rel_path) = path.strip_prefix(root_path) {
                let path_str = rel_path.to_string_lossy();
                if path_str.is_empty() { continue; }
                
                if entry.file_type().is_dir() {
                    entries.push(format!("{}/", path_str));
                } else {
                    entries.push(path_str.to_string());
                }
            }
        }

        // Sort entries to make it predictable: root files first, then directories
        entries.sort_by(|a, b| {
            let a_depth = a.split('/').count();
            let b_depth = b.split('/').count();
            if a_depth != b_depth {
                a_depth.cmp(&b_depth)
            } else {
                a.cmp(b)
            }
        });

        if entries.is_empty() {
            ToolResult::success("Project directory is empty.")
        } else {
            ToolResult::success(entries.join("\n"))
        }
    }
}
