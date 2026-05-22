use lazyllm_core::plan::Plan;
use lazyllm_llm::provider::LlmProvider;
use lazyllm_core::llm::{LlmMessage, LlmRequest};
use lazyllm_core::message::MessageRole;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Replanning agent that regenerates remaining steps when a step fails
pub struct ReplannerAgent;

impl ReplannerAgent {
    pub async fn replan(
        goal: &str,
        failed_step_id: &str,
        failed_reason: &str,
        remaining_steps: &[lazyllm_core::plan::PlanStep],
        available_tools: &[Vec<String>],
        provider: Arc<Mutex<Box<dyn LlmProvider + Send + Sync>>>,
    ) -> Result<Plan, String> {
        let tools_desc = available_tools.iter().flatten().cloned().collect::<Vec<_>>().join("\n- ");
        let remaining_desc = remaining_steps.iter()
            .map(|s| format!("- {}: {} (depends_on: {:?})", s.id, s.description, s.depends_on))
            .collect::<Vec<_>>()
            .join("\n");

        let prompt = format!(
            r#"You are an AI orchestrator. The plan hit an issue and needs adjustment.

Original Goal: {}
Failed Step: {}
Failure Reason: {}

Remaining steps:
{}

Available tools:
- {}

Create a REPLANNED execution plan. Output ONLY a JSON object:
{{"thought_process": "reasoning", "steps": [{{"id": "1", "description": "...", "tool": "tool_name or null", "reasoning": "...", "depends_on": []}}]}}

Rules:
- Avoid the approach that caused the failure.
- Adjust dependencies accordingly.
- Keep concise (3-7 steps).
"#,
            goal, failed_step_id, failed_reason, remaining_desc, tools_desc
        );

        let request = LlmRequest {
            messages: vec![LlmMessage {
                role: MessageRole::System,
                content: prompt,
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            }],
            max_tokens: 2048,
            temperature: 0.3,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let mut stream = provider.lock().await.generate_response_stream(&request).await
            .map_err(|e| format!("Provider error: {}", e))?;

        let mut output = String::new();
        use futures::StreamExt;
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
            }
        }

        let json_start = output.find('{').unwrap_or(0);
        let json_end = output.rfind('}').unwrap_or(output.len().saturating_sub(1));
        let clean_json = &output[json_start..=json_end];

        #[derive(serde::Deserialize)]
        struct RawPlan { thought_process: String, steps: Vec<RawStep> }
        #[derive(serde::Deserialize)]
        struct RawStep { id: String, description: String, #[serde(default)] tool: Option<String>, reasoning: String, #[serde(default)] depends_on: Vec<String> }

        let raw: RawPlan = serde_json::from_str(clean_json)
            .map_err(|e| format!("Replan parse error: {}", e))?;

        let mut plan = Plan::new(goal.to_string(), raw.thought_process);
        for s in raw.steps {
            plan.add_step(s.id, s.description, s.tool, s.reasoning, s.depends_on);
        }
        plan.finalized = true;

        Ok(plan)
    }
}
