use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{BackgroundClient, Tool, ToolResult};

pub struct BackgroundResearchTool {
    client: Arc<dyn BackgroundClient>,
}

impl BackgroundResearchTool {
    pub fn new(client: Arc<dyn BackgroundClient>) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
struct BackgroundResearchInput {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    goal: String,
}

#[async_trait]
impl Tool for BackgroundResearchTool {
    fn name(&self) -> &str { "background_research" }

    fn description(&self) -> &str {
        "Runs a command and uses a background agent to analyze the output based on a goal."
    }

    fn risk_level(&self) -> RiskLevel { RiskLevel::Low }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Command to run" },
                "args": { "type": "array", "items": { "type": "string" }, "description": "Optional args" },
                "goal": { "type": "string", "description": "What to find in the output" }
            },
            "required": ["command", "goal"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let input: BackgroundResearchInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("Invalid input: {}", e)),
        };

        let output = match std::process::Command::new(&input.command)
            .args(&input.args)
            .output()
        {
            Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
            Err(e) => return ToolResult::error(format!("Command failed: {}", e)),
        };

        if output.is_empty() {
            return ToolResult::success("The command returned no output.");
        }

        let instruction = format!("Goal: {}. Extract only relevant info from this output.", input.goal);
        match self.client.analyze_text(&output, &instruction).await {
            Ok(summary) => ToolResult::success(format!("Analysis: {}", summary)),
            Err(e) => ToolResult::error(format!("Background agent failed: {}", e)),
        }
    }
}
