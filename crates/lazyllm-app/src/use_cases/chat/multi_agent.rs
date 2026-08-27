//! Multi-agent coordinator.
//!
//! Holds the `AgentRouter` used to classify incoming messages into a
//! `PipelineType` and the optional `PipelineExecutor` activated by the
//! `experimental_multi_agent` flag.

use crate::agent_router::{AgentRouter, PipelineType};
use crate::pipeline_executor::PipelineExecutor;

pub struct MultiAgentCoordinator {
    router: AgentRouter,
    pipeline: Option<PipelineExecutor>,
    enabled: bool,
}

impl MultiAgentCoordinator {
    #[must_use]
    pub fn new() -> Self {
        Self {
            router: AgentRouter::new(),
            pipeline: None,
            enabled: false,
        }
    }

    pub fn enable(&mut self, experimental: bool, tool_executor_arc: std::sync::Arc<crate::tool_executor::ToolExecutor>) {
        self.enabled = experimental;
        if experimental {
            let pipeline_exec = PipelineExecutor::new(tool_executor_arc);
            self.pipeline = Some(pipeline_exec);
            tracing::info!("MULTI_AGENT | enabled with PipelineExecutor");
        } else {
            self.pipeline = None;
        }
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[must_use]
    pub fn route_message(&self, user_message: &str) -> PipelineType {
        self.router.route(user_message, "")
    }

    #[must_use]
    pub fn router(&self) -> &AgentRouter {
        &self.router
    }
}

impl Default for MultiAgentCoordinator {
    fn default() -> Self {
        Self::new()
    }
}
