use crate::application::agents::{AgentPipeline, AgentRole};
use crate::domain::pipeline::Pipeline;

/// Routes user messages to appropriate agent pipelines
pub struct AgentRouter;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineType {
    Chat,
    PlanExploreBuildCritic,
    ExploreOnly,
}

impl AgentRouter {
    pub fn new() -> Self {
        Self
    }

    /// Analyze user message and determine the best pipeline
    pub fn route(&self,
        user_message: &str,
        _current_context: &str,
    ) -> PipelineType {
        let msg = user_message.to_lowercase();
        
        // Explicit plan command
        if msg.starts_with("/plan") || msg.starts_with("[plan]") {
            return PipelineType::PlanExploreBuildCritic;
        }
        
        // Explicit explore command
        if msg.starts_with("/explore") || msg.starts_with("[explore]") {
            return PipelineType::ExploreOnly;
        }
        
        // Keywords indicating implementation tasks
        let build_keywords = [
            "implementa", "crea", "refactoriza", "build", "write", "code",
            "function", "class", "module", "add", "fix", "update",
        ];
        
        // Keywords indicating exploration
        let explore_keywords = [
            "explica", "qué hace", "documenta", "explore", "find",
            "search", "where", "how does", "what is",
        ];
        
        let is_build = build_keywords.iter().any(|kw| msg.contains(kw));
        let is_explore = explore_keywords.iter().any(|kw| msg.contains(kw));
        
        if is_build {
            return PipelineType::PlanExploreBuildCritic;
        }
        
        if is_explore {
            return PipelineType::ExploreOnly;
        }
        
        PipelineType::Chat
    }

    /// Build a full pipeline configuration for a given type
    pub fn build_pipeline(
        &self,
        pipeline_type: PipelineType,
        goal: &str,
    ) -> AgentPipeline {
        match pipeline_type {
            PipelineType::Chat => {
                AgentPipeline::new("chat")
                    .add_step(AgentRole::new("chat", "Chat")
                        .with_prompt("You are a helpful coding assistant."))
            }
            PipelineType::ExploreOnly => {
                AgentPipeline::new("explore")
                    .add_step(AgentRole::new("explore", "Explore")
                        .with_prompt("You are a codebase explorer. Find relevant files and explain code structure.")
                        .with_tools(vec!["shell_command".to_string()]))
            }
            PipelineType::PlanExploreBuildCritic => {
                AgentPipeline::new("full_pipeline")
                    .add_step(AgentRole::new("plan", "Plan")
                        .with_prompt("You are a planning orchestrator. Break down tasks into concrete steps.")
                        .with_max_depth(3))
                    .add_step(AgentRole::new("explore", "Explore")
                        .with_prompt("You are a codebase explorer. Gather context before building.")
                        .with_tools(vec!["shell_command".to_string()])
                        .with_max_depth(5))
                    .add_step(AgentRole::new("build", "Build")
                        .with_prompt("You are a code builder. Implement changes based on the plan and context.")
                        .with_tools(vec!["shell_command".to_string(), "file_write".to_string(), "file_replace".to_string(), "nvim_replace_lines".to_string(), "nvim_insert".to_string()])
                        .with_max_depth(8))
                    .add_step(AgentRole::new("critic", "Critic")
                        .with_prompt("You are a code critic. Validate the implementation against the original goal.")
                        .with_max_depth(2))
            }
        }
    }
}

impl Default for AgentRouter {
    fn default() -> Self {
        Self::new()
    }
}
