use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use grep_searcher::Searcher;
use grep_searcher::sinks::UTF8;
use grep_regex::RegexMatcher;
use walkdir::WalkDir;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};

pub struct GrepSearchTool;

#[derive(Deserialize)]
struct GrepSearchInput {
    pattern: String,
    #[serde(default)]
    include_pattern: Option<String>,
}

#[async_trait]
impl Tool for GrepSearchTool {
    fn name(&self) -> &str {
        "grep_search"
    }

    fn description(&self) -> &str {
        "Searches for a regex pattern in file contents throughout the project. Use this to find where functions, variables or strings are defined."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Regex pattern to search for" },
                "include_pattern": { "type": "string", "description": "Optional glob to filter files (e.g. *.rs)" }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let input: GrepSearchInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        let matcher = match RegexMatcher::new(&input.pattern) {
            Ok(m) => m,
            Err(e) => return ToolResult::error(format!("Invalid regex: {}", e)),
        };

        let mut searcher = Searcher::new();
        let mut results = Vec::new();
        let mut match_count = 0;

        for entry in WalkDir::new(root_path)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                !["node_modules", ".git", "target", "dist", ".lazyllm"].contains(&name.as_ref())
            })
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() { continue; }
            
            // Filter by glob if provided
            if let Some(ref glob) = input.include_pattern {
                let name = entry.file_name().to_string_lossy();
                if !name.contains(&glob.replace("*", "")) { continue; }
            }

            let path = entry.path().to_owned();
            let rel_path = path.strip_prefix(root_path).unwrap_or(&path).to_string_lossy().to_string();

            let _ = searcher.search_path(&matcher, &path, UTF8(|line_num, line| {
                match_count += 1;
                if results.len() < 50 { // Limit output
                    results.push(format!("{}:{}: {}", rel_path, line_num, line.trim()));
                }
                Ok(true)
            }));

            if results.len() >= 50 { break; }
        }

        if results.is_empty() {
            ToolResult::success(format!("No matches found for pattern: {}", input.pattern))
        } else {
            let mut output = results.join("\n");
            if match_count > 50 {
                output.push_str(&format!("\n\n... and {} more matches hidden.", match_count - 50));
            }
            ToolResult::success(output)
        }
    }
}
