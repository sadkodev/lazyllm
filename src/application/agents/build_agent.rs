use crate::application::agents::{AgentOutput, AgentRole};
use crate::application::tool_executor::ToolExecutor;
use std::collections::HashMap;

/// Agent specialized in code editing and building
pub struct BuildAgent;

impl BuildAgent {
    pub async fn build(
        goal: &str,
        plan_step: &str,
        role: &AgentRole,
        tool_executor: &ToolExecutor,
    ) -> Result<AgentOutput, String> {
        let mut output = AgentOutput {
            success: true,
            content: String::new(),
            tool_results: Vec::new(),
            context_updates: HashMap::new(),
        };

        // Build agent can use editor tools or file write tools
        output.content = format!(
            "## Build Execution\nGoal: {}\nStep: {}\n\nUsing tools: {:?}\n",
            goal, plan_step, role.allowed_tools
        );

        output.context_updates.insert(
            "build_completed".to_string(),
            "true".to_string(),
        );

        Ok(output)
    }
}
