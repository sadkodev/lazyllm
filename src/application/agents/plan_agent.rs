use crate::application::agents::AgentOutput;
use crate::application::ports::llm_provider::LlmProvider;
use crate::domain::llm::{LlmMessage, LlmRequest};
use crate::domain::message::MessageRole;
use crate::domain::plan::Plan;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Agent specialized in task decomposition and planning
pub struct PlanAgent;

impl PlanAgent {
    pub async fn create_plan(
        goal: &str,
        available_tools: &[Vec<String>],
        provider: Arc<Mutex<Box<dyn LlmProvider + Send + Sync>>>,
    ) -> Result<Plan, String> {
        let tools_desc = available_tools.iter().flatten().cloned().collect::<Vec<_>>().join("\n- ");
        let planning_prompt = format!(
            r#"You are an AI orchestrator. The user wants to achieve this goal:

"{}"

Available tools:
- {}

Create a concrete execution plan. Output ONLY a JSON object in this exact format (no markdown, no explanation):

{{"thought_process": "your reasoning here", "steps": [{{"id": "1", "description": "what to do", "tool": "tool_name or null", "reasoning": "why this step", "depends_on": []}}]}}

Rules:
- Each step must be concrete and verifiable.
- Only use tool names from the available list.
- If no tool is needed, use "tool": null.
- "depends_on" is an array of step IDs that must finish before this step runs. Use [] if independent.
- Keep the plan to 3-7 steps.
- thought_process must explain the strategy.
"#,
            goal, tools_desc
        );

        let request = LlmRequest {
            messages: vec![LlmMessage {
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
        if json_start > json_end {
            return Err("Plan response contained no JSON".to_string());
        }
        let clean_json = &output[json_start..=json_end];

        #[derive(serde::Deserialize)]
        struct RawPlan { thought_process: String, steps: Vec<RawStep> }
        #[derive(serde::Deserialize)]
        struct RawStep { id: String, description: String, #[serde(default)] tool: Option<String>, reasoning: String, #[serde(default)] depends_on: Vec<String> }

        let raw: RawPlan = serde_json::from_str(clean_json)
            .map_err(|e| format!("Plan parse error: {}", e))?;

        let mut plan = Plan::new(goal.to_string(), raw.thought_process);
        for s in raw.steps {
            plan.add_step(s.id, s.description, s.tool, s.reasoning, s.depends_on);
        }
        plan.finalized = true;

        Ok(plan)
    }
}
