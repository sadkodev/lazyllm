use crate::domain::llm::ToolDefinition;
use crate::tool_system::tool_trait::Tool;

pub fn build_tools_definitions(tools: &[std::sync::Arc<dyn Tool>]) -> Vec<ToolDefinition> {
    tools.iter().map(|t| ToolDefinition {
        name: t.name().to_string(),
        description: t.description().to_string(),
        parameters: t.input_schema(),
    }).collect()
}
