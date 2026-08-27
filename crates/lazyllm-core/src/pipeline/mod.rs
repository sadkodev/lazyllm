use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Status of an individual pipeline step
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

/// A single executable step in a pipeline
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineStep {
    pub id: String,
    pub name: String,
    pub description: String,
    pub agent_id: String,
    pub tool_requests: Vec<ToolRequest>,
    pub depends_on: Vec<String>,
    pub status: StepStatus,
    pub result: Option<String>,
    pub output_embedding: Option<Vec<f32>>,
}

/// A full multi-agent pipeline
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pipeline {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub steps: Vec<PipelineStep>,
    pub context_variables: HashMap<String, String>,
    pub status: PipelineStatus,
    pub current_step_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PipelineStatus {
    Pending,
    Running,
    Paused,
    Completed,
    Failed,
}

impl Pipeline {
    pub fn new(id: impl Into<String>, name: impl Into<String>, goal: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            goal: goal.into(),
            steps: Vec::new(),
            context_variables: HashMap::new(),
            status: PipelineStatus::Pending,
            current_step_index: 0,
        }
    }

    pub fn add_step(&mut self, step: PipelineStep) {
        self.steps.push(step);
    }

    /// Get indices of steps whose dependencies are all satisfied
    #[must_use]
    pub fn get_ready_step_indices(&self) -> Vec<usize> {
        let completed_ids: std::collections::HashSet<String> = self
            .steps
            .iter()
            .filter(|s| {
                matches!(
                    s.status,
                    StepStatus::Done | StepStatus::Failed | StepStatus::Skipped
                )
            })
            .map(|s| s.id.clone())
            .collect();

        self.steps
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.status == StepStatus::Pending
                    && s.depends_on.iter().all(|dep| completed_ids.contains(dep))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn mark_step_done(&mut self, index: usize, result: impl Into<String>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = StepStatus::Done;
            step.result = Some(result.into());
        }
    }

    pub fn mark_step_failed(&mut self, index: usize, error: impl Into<String>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = StepStatus::Failed;
            step.result = Some(error.into());
        }
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.steps.iter().all(|s| {
            matches!(
                s.status,
                StepStatus::Done | StepStatus::Failed | StepStatus::Skipped
            )
        })
    }

    #[must_use]
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    #[must_use]
    pub fn completed_count(&self) -> usize {
        self.steps.iter().filter(|s| s.status == StepStatus::Done).count()
    }

    #[must_use]
    pub fn failed_count(&self) -> usize {
        self.steps.iter().filter(|s| s.status == StepStatus::Failed).count()
    }

    /// Convert Plan to Pipeline (for backward compat)
    #[must_use]
    pub fn from_plan(plan: &crate::plan::Plan) -> Self {
        let mut pipeline = Self::new(
            format!("plan_{}", chrono::Utc::now().timestamp()),
            plan.goal.clone(),
            plan.goal.clone(),
        );
        for (i, step) in plan.steps.iter().enumerate() {
            let agent_id = step.tool.clone().unwrap_or_else(|| "chat".to_string());
            pipeline.add_step(PipelineStep {
                id: step.id.clone(),
                name: format!("Step {}", i + 1),
                description: step.description.clone(),
                agent_id,
                tool_requests: Vec::new(),
                depends_on: step.depends_on.clone(),
                status: StepStatus::Pending,
                result: None,
                output_embedding: None,
            });
        }
        pipeline
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRequest {
    pub tool_name: String,
    pub input: serde_json::Value,
}
