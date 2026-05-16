use crate::application::agents::{AgentOutput, AgentRole};
use crate::application::loop_guard::{LoopGuard, LoopCheck};
use crate::application::tool_executor::{ToolExecutor, ToolRequest};
use crate::domain::pipeline::{Pipeline, PipelineStep, StepStatus};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Executes a multi-agent pipeline with dependency resolution and loop detection
pub struct PipelineExecutor {
    tool_executor: Arc<ToolExecutor>,
    loop_guard: Arc<Mutex<LoopGuard>>,
}

impl PipelineExecutor {
    pub fn new(tool_executor: Arc<ToolExecutor>) -> Self {
        Self {
            tool_executor,
            loop_guard: Arc::new(Mutex::new(LoopGuard::default_config())),
        }
    }

    pub fn with_loop_guard(mut self, guard: LoopGuard) -> Self {
        self.loop_guard = Arc::new(Mutex::new(guard));
        self
    }

    /// Execute all steps respecting dependencies and parallelizing where possible
    pub async fn execute(
        &self,
        pipeline: &mut Pipeline,
    ) -> Result<Vec<(usize, AgentOutput)>, String> {
        pipeline.status = crate::domain::pipeline::PipelineStatus::Running;
        let mut results = Vec::new();

        loop {
            let ready = pipeline.get_ready_step_indices();
            if ready.is_empty() {
                if pipeline.is_complete() {
                    pipeline.status = crate::domain::pipeline::PipelineStatus::Completed;
                    break;
                }
                // Deadlock: pending steps but none ready
                pipeline.status = crate::domain::pipeline::PipelineStatus::Failed;
                return Err("Pipeline deadlock: circular dependencies or all steps blocked".to_string());
            }

            // Execute ready steps in parallel
            let mut futures = Vec::new();
            for idx in &ready {
                let step = &mut pipeline.steps[*idx];
                step.status = StepStatus::Running;
                
                let tool_exec = Arc::clone(&self.tool_executor);
                let loop_guard = Arc::clone(&self.loop_guard);
                let step_clone = step.clone();
                
                let future = async move {
                    let output = Self::execute_step(&step_clone, &tool_exec, &loop_guard).await;
                    (*idx, output)
                };
                futures.push(future);
            }

            // Wait for all parallel steps
            let step_results = futures::future::join_all(futures).await;

            for (idx, output) in step_results {
                match output {
                    Ok(agent_output) => {
                        pipeline.mark_step_done(idx, &agent_output.content);
                        results.push((idx, agent_output));
                    }
                    Err(e) => {
                        pipeline.mark_step_failed(idx, &e);
                    }
                }
            }
        }

        Ok(results)
    }

    /// Execute a single pipeline step with tool scoping and loop detection
    async fn execute_step(
        step: &PipelineStep,
        tool_executor: &Arc<ToolExecutor>,
        loop_guard: &Arc<Mutex<LoopGuard>>,
    ) -> Result<AgentOutput, String> {
        let mut output = AgentOutput {
            success: true,
            content: String::new(),
            tool_results: Vec::new(),
            context_updates: std::collections::HashMap::new(),
        };

        for req in &step.tool_requests {
            let tool_input = req.input.to_string();
            
            // Check loop guard before execution
            let mut guard = loop_guard.lock().await;
            let check = guard.register(
                &req.tool_name,
                &tool_input,
                "",
                None,
            );
            drop(guard);
            
            if check.is_loop() {
                output.content.push_str(&check.to_message());
                output.content.push_str("\n\n");
                return Ok(output);
            }

            if let Some(result) = tool_executor.execute_single(
                &req.tool_name,
                req.input.clone(),
                None,
            ).await {
                let is_error = result.is_error;
                output.content.push_str(&format!("Tool '{}' result:\n{}\n\n", req.tool_name, result.output));
                output.tool_results.push((req.tool_name.clone(), result.clone()));
                
                // Register output in loop guard
                let mut guard = loop_guard.lock().await;
                guard.register(
                    &req.tool_name,
                    &tool_input,
                    &result.output,
                    None,
                );
                drop(guard);

                if is_error {
                    output.success = false;
                }
            } else {
                output.content.push_str(&format!("Tool '{}' not found\n\n", req.tool_name));
                output.success = false;
            }
        }

        Ok(output)
    }
}
