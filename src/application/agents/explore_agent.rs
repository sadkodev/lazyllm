use crate::application::agents::{AgentOutput, AgentRole};
use crate::application::tool_executor::ToolExecutor;
use std::collections::HashMap;

/// Agent specialized in codebase exploration and context gathering
pub struct ExploreAgent;

impl ExploreAgent {
    pub async fn explore(
        goal: &str,
        role: &AgentRole,
        tool_executor: &ToolExecutor,
        _workspace_path: &std::path::Path,
    ) -> Result<AgentOutput, String> {
        let mut output = AgentOutput {
            success: true,
            content: String::new(),
            tool_results: Vec::new(),
            context_updates: HashMap::new(),
        };

        // Step 1: Get file listing of workspace
        if let Some(result) = tool_executor.execute_single(
            "shell_command",
            serde_json::json!({"command": "find", "args": [".", "-type", "f", "-not", "-path", "*/node_modules/*", "-not", "-path", "*/.git/*", "-not", "-path", "*/target/*"]}),
            None,
        ).await {
            output.content.push_str(&format!("## Workspace Structure\n{}\n\n", result.output));
            output.tool_results.push(("shell_command".to_string(), result));
        }

        // Step 2: Search for relevant files based on goal keywords
        let keywords: Vec<String> = goal.split_whitespace()
            .filter(|w| w.len() > 3)
            .take(5)
            .map(|w| w.to_string())
            .collect();
        
        for keyword in keywords {
            if let Some(result) = tool_executor.execute_single(
                "shell_command",
                serde_json::json!({"command": "rg", "args": [keyword.clone(), "--type-add", "rust:*.rs", "-l"]}),
                None,
            ).await {
                if !result.is_error && !result.output.is_empty() {
                    output.content.push_str(&format!("## Search for '{}'\n{}...\n\n", 
                        keyword, 
                        result.output.chars().take(500).collect::<String>()));
                    output.tool_results.push((format!("search_{}", keyword), result));
                }
            }
        }

        output.context_updates.insert(
            "explore_summary".to_string(),
            output.content.chars().take(1000).collect::<String>(),
        );

        Ok(output)
    }
}
