use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Status of a plan step
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

/// A single step in an execution plan
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub description: String,
    pub tool: Option<String>,
    pub reasoning: String,
    pub status: StepStatus,
    pub result: Option<String>,
    /// Step IDs that must complete before this step can run.
    #[serde(default)]
    pub depends_on: Vec<String>,
}

/// A structured plan created by the agent before acting
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub goal: String,
    pub thought_process: String,
    pub steps: Vec<PlanStep>,
    pub current_step: usize,
    pub context_variables: HashMap<String, String>,
    pub finalized: bool,
}

impl Plan {
    pub fn new(goal: impl Into<String>, thought_process: impl Into<String>) -> Self {
        Self {
            goal: goal.into(),
            thought_process: thought_process.into(),
            steps: Vec::new(),
            current_step: 0,
            context_variables: HashMap::new(),
            finalized: false,
        }
    }

    pub fn add_step(
        &mut self,
        id: impl Into<String>,
        description: impl Into<String>,
        tool: Option<String>,
        reasoning: impl Into<String>,
        depends_on: Vec<String>,
    ) {
        self.steps.push(PlanStep {
            id: id.into(),
            description: description.into(),
            tool,
            reasoning: reasoning.into(),
            status: StepStatus::Pending,
            result: None,
            depends_on,
        });
    }

    pub fn next_step(&mut self) -> Option<&mut PlanStep> {
        if self.current_step < self.steps.len() {
            let idx = self.current_step;
            self.current_step += 1;
            self.steps.get_mut(idx)
        } else {
            None
        }
    }

    pub fn current_step_mut(&mut self) -> Option<&mut PlanStep> {
        if self.current_step == 0 {
            None
        } else {
            self.steps.get_mut(self.current_step - 1)
        }
    }

    pub fn mark_done(&mut self, result: impl Into<String>) {
        if let Some(step) = self.current_step_mut() {
            step.status = StepStatus::Done;
            step.result = Some(result.into());
        }
    }

    pub fn mark_failed(&mut self, error: impl Into<String>) {
        if let Some(step) = self.current_step_mut() {
            step.status = StepStatus::Failed;
            step.result = Some(error.into());
        }
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.current_step >= self.steps.len()
    }

    /// Return indices of steps whose dependencies are all satisfied
    /// (Done, Failed, or Skipped) and are still Pending.
    #[must_use]
    pub fn get_ready_step_indices(&self) -> Vec<usize> {
        let completed_ids: std::collections::HashSet<String> = self
            .steps
            .iter()
            .filter(|s| matches!(s.status, StepStatus::Done | StepStatus::Failed | StepStatus::Skipped))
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

    /// Mark a specific step as Done by index.
    pub fn mark_step_done(&mut self, index: usize, result: impl Into<String>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = StepStatus::Done;
            step.result = Some(result.into());
        }
    }

    /// Mark a specific step as Failed by index.
    pub fn mark_step_failed(&mut self, index: usize, error: impl Into<String>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = StepStatus::Failed;
            step.result = Some(error.into());
        }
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

    /// Format plan as human-readable markdown for display
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut md = format!("### Plan: {}\n\n", self.goal);
        md.push_str("**Thinking:**\n");
        md.push_str(&self.thought_process);
        md.push_str("\n\n**Steps:**\n");
        for (i, step) in self.steps.iter().enumerate() {
            let icon = match step.status {
                StepStatus::Pending => "○",
                StepStatus::Running => "●",
                StepStatus::Done => "✓",
                StepStatus::Failed => "✗",
                StepStatus::Skipped => "⊘",
            };
            md.push_str(&format!(
                "{} **{}.** {} — _{}_\n",
                icon,
                i + 1,
                step.description,
                step.reasoning
            ));
        }
        md
    }

    /// Format a compact one-line summary
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "[Plan] {} steps | {} done | {} failed | current: {}/{}",
            self.step_count(),
            self.completed_count(),
            self.failed_count(),
            self.current_step,
            self.step_count()
        )
    }
}
