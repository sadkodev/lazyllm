//! Plan manager.
//!
//! Owns the active `Plan` and exposes the `plan()` + `execute_plan()`
//! operations that wrap an LLM call (via `LlmCoordinator`) to generate and
//! run plans.

use lazyllm_core::plan::Plan;
use tracing::info;

use crate::tool_executor::ToolExecutor;

use crate::use_cases::chat::error::ChatServiceError;
use crate::use_cases::chat::llm_coordinator::LlmCoordinator;
use lazyllm_core::message::MessageRole;

pub struct PlanManager {
    current_plan: Option<Plan>,
}

impl PlanManager {
    pub fn new() -> Self {
        Self { current_plan: None }
    }

    pub fn set(&mut self, plan: Plan) {
        self.current_plan = Some(plan);
    }

    pub fn get(&self) -> Option<&Plan> {
        self.current_plan.as_ref()
    }

    pub fn clear(&mut self) {
        self.current_plan = None;
    }

    /// Ask the LLM to produce a structured execution plan for `goal`.
    pub async fn generate(
        &self,
        llm: &LlmCoordinator,
        tool_executor: &ToolExecutor,
        goal: &str,
    ) -> Result<Plan, ChatServiceError> {
        use futures::StreamExt;

        let tool_names: Vec<String> = tool_executor.tool_names();
        let tools_desc = tool_names.join("\n- ");
        let planning_prompt = format!(
            r#"You are an AI orchestrator. The user wants to achieve this goal:

"{goal}"

Available tools:
- {tools}

Create a concrete execution plan. Output ONLY a JSON object in this exact format (no markdown, no explanation):

{{"thought_process": "your reasoning here", "steps": [{{"id": "1", "description": "what to do", "tool": "tool_name or null", "reasoning": "why this step"}}]}}

Rules:
- Each step must be concrete and verifiable.
- Only use tool names from the available list.
- If no tool is needed, use "tool": null.
- "depends_on" is an array of step IDs that must finish before this step runs. Use [] if independent.
- Keep the plan to 3-7 steps.
- thought_process must explain the strategy.
"#,
            goal = goal,
            tools = tools_desc
        );

        let request = lazyllm_core::llm::LlmRequest {
            messages: vec![lazyllm_core::llm::LlmMessage {
                role: MessageRole::System,
                content: planning_prompt,
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            }],
            max_tokens: 2048,
            temperature: 0.2,
            tools: None,
            tool_choice: None,
            thinking: true,
        };

        let mut stream = llm
            .provider()
            .generate_response_stream(&request)
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;

        let mut output = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
            }
        }

        let json_start = output.find('{').unwrap_or(0);
        let json_end = output.rfind('}').unwrap_or(output.len().saturating_sub(1));
        if json_start > json_end {
            return Err(ChatServiceError::DomainError(
                "Plan response contained no JSON".to_string(),
            ));
        }
        let clean_json = &output[json_start..=json_end];

        #[derive(serde::Deserialize)]
        struct RawPlan {
            thought_process: String,
            steps: Vec<RawStep>,
        }
        #[derive(serde::Deserialize)]
        struct RawStep {
            id: String,
            description: String,
            #[serde(default)]
            tool: Option<String>,
            reasoning: String,
            #[serde(default)]
            depends_on: Vec<String>,
        }

        let raw: RawPlan = serde_json::from_str(clean_json)
            .map_err(|e| ChatServiceError::DomainError(format!("Plan parse error: {}", e)))?;

        let mut plan = Plan::new(goal.to_string(), raw.thought_process);
        for s in raw.steps {
            plan.add_step(s.id, s.description, s.tool, s.reasoning, s.depends_on);
        }
        plan.finalized = true;

        Ok(plan)
    }

    /// Run every step of the active plan sequentially. Returns one result
    /// string per step. Steps that name a tool are dispatched via the
    /// tool executor; steps without a tool are sent back to the LLM.
    pub async fn execute(
        &self,
        llm: &LlmCoordinator,
        tool_executor: &ToolExecutor,
    ) -> Result<Vec<(String, String)>, ChatServiceError> {
        use futures::StreamExt;

        let mut results = Vec::new();

        let plan = self
            .current_plan
            .as_ref()
            .ok_or_else(|| ChatServiceError::DomainError("No active plan".to_string()))?;

        let steps_to_run: Vec<lazyllm_core::plan::PlanStep> = plan.steps.clone();

        for step in steps_to_run {
            let step_id = step.id.clone();
            if let Some(tool_name) = &step.tool {
                if let Some(result) = tool_executor
                    .execute_single(
                        tool_name,
                        serde_json::json!({"file": step.description.clone()}),
                        None,
                    )
                    .await
                {
                    let outcome = if result.is_error {
                        format!("✗ {}: {}", tool_name, result.output)
                    } else {
                        format!("✓ {}: {}", tool_name, result.output)
                    };
                    results.push((step_id, outcome));
                } else {
                    results.push((step_id, format!("✗ Tool '{}' not found", tool_name)));
                }
            } else {
                let sub_prompt = format!(
                    "Sub-task: {}\nReasoning: {}\n\nComplete this sub-task concisely.",
                    step.description, step.reasoning
                );
                let sub_request = lazyllm_core::llm::LlmRequest {
                    messages: vec![lazyllm_core::llm::LlmMessage {
                        role: MessageRole::System,
                        content: sub_prompt,
                        tool_call_id: None,
                        tool_name: None,
                        tool_calls: None,
                    }],
                    max_tokens: 1024,
                    temperature: 0.3,
                    tools: None,
                    tool_choice: None,
                    thinking: true,
                };
                let mut sub_stream = llm
                    .provider()
                    .generate_response_stream(&sub_request)
                    .await
                    .map_err(|e| ChatServiceError::ProviderError(e.to_string()))?;
                let mut sub_output = String::new();
                while let Some(chunk_res) = sub_stream.next().await {
                    if let Ok(chunk) = chunk_res {
                        sub_output.push_str(&chunk.content);
                    }
                }
                results.push((step_id, format!("✓ {}", sub_output)));
            }
        }

        info!("PLAN_EXECUTE | steps={} results={}", results.len(), results.len());
        Ok(results)
    }
}

impl Default for PlanManager {
    fn default() -> Self {
        Self::new()
    }
}
