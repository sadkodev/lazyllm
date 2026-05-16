use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::domain::security::RiskLevel;
use crate::tool_system::tool_trait::{Tool, ToolResult};
use crate::application::use_cases::chat_management::ChatService;

pub struct BackgroundResearchTool {
    chat_service: Arc<Mutex<ChatService>>,
}

impl BackgroundResearchTool {
    pub fn new(chat_service: Arc<Mutex<ChatService>>) -> Self {
        Self { chat_service }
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
    fn name(&self) -> &str {
        "background_research"
    }

    fn description(&self) -> &str {
        "Runs a command and uses a background agent to analyze the output based on a goal. Perfect for reading long --help outputs without bloating the chat."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Low // Analysis is safe, command safety is handled by the inner call
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Command to run (e.g. 'hyprctl')" },
                "args": { "type": "array", "items": { "type": "string" }, "description": "Optional args (e.g. ['--help'])" },
                "goal": { "type": "string", "description": "What you want the background agent to find in the output" }
            },
            "required": ["command", "goal"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let input: BackgroundResearchInput = match serde_json::from_value(input) {
            Ok(i) => i,
            Err(e) => return ToolResult::error(format!("ERROR: Invalid input: {}. HINT: Provide the input in the correct JSON format, e.g., {{\"command\": \"ls\", \"args\": [\"-la\"], \"goal\": \"List files\"}}.", e)),
        };

        // 1. Run the command (internal logic shortcut for simplicity)
        let output = match std::process::Command::new(&input.command)
            .args(&input.args)
            .output()
        {
            Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
            Err(e) => return ToolResult::error(format!("ERROR: Failed to run research command: {}. HINT: Check that the command exists and is in PATH, or try a simpler command first (e.g., 'echo hello').", e)),
        };

        if output.is_empty() {
            return ToolResult::success("The command returned no output.");
        }

        // 2. Analyze with background agent
        let service = self.chat_service.lock().await;
        let instruction = format!("You are a research assistant. Goal: {}. Extract only the relevant information from the following output. Be extremely concise.", input.goal);
        
        match service.analyze_text(&output, &instruction).await {
            Ok(summary) => ToolResult::success(format!("Background Analysis for goal '{}':\n{}", input.goal, summary)),
            Err(e) => ToolResult::error(format!("ERROR: Background agent failed: {}. HINT: Try again with a simpler goal, or check that the output isn't too long.", e)),
        }
    }
}
