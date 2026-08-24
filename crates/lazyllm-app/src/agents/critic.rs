use lazyllm_llm::provider::LlmProvider;
use lazyllm_core::llm::{LlmMessage, LlmRequest};
use lazyllm_core::message::MessageRole;

/// Validation result from critic
#[derive(Debug, Clone)]
pub struct ValidationResult {
    pub passed: bool,
    pub feedback: String,
}

/// Agent that validates if a step output meets expectations
pub struct CriticAgent;

impl CriticAgent {
    pub async fn validate(
        step_description: &str,
        step_output: &str,
        provider: &dyn LlmProvider,
    ) -> Result<ValidationResult, String> {
        let prompt = format!(
            r#"You are a code review critic. Evaluate if the following output satisfies the step description.

Step Description: {}
Output:
---
{}
---

Answer ONLY with a JSON object:
{{"passed": true/false, "feedback": "brief reason"}}

Rules:
- passed=true if the output clearly addresses the step description.
- passed=false if incomplete, incorrect, or off-topic.
- feedback must be under 100 chars.
"#,
            step_description,
            step_output.chars().take(800).collect::<String>()
        );

        let request = LlmRequest {
            messages: vec![LlmMessage {
                role: MessageRole::System,
                content: prompt,
                tool_call_id: None,
                tool_name: None,
                tool_calls: None,
            }],
            max_tokens: 512,
            temperature: 0.1,
            tools: None,
            tool_choice: None,
        thinking: false,
        };

        let stream = provider.generate_response_stream(&request).await
            .map_err(|e| format!("Provider error: {}", e))?;

        let mut output = String::new();
        use futures::StreamExt;
        let mut stream = Box::pin(stream);
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                output.push_str(&chunk.content);
            }
        }

        // Strip thinking blocks — some models (qwen3) emit <think>...</think>
        // that consume all tokens without producing visible content.
        let output = lazyllm_core::text_utils::strip_thinking_blocks(&output).0;

        if output.trim().is_empty() {
            return Err("Critic produced empty output".to_string());
        }

        let json_start = output.find('{').unwrap_or(0);
        let json_end = output.rfind('}').unwrap_or(output.len().saturating_sub(1));
        if json_start >= json_end || json_end >= output.len() {
            return Err(format!("Critic output has no valid JSON: {}", output.chars().take(200).collect::<String>()));
        }
        let clean_json = &output[json_start..=json_end];

        #[derive(serde::Deserialize)]
        struct RawValidation { passed: bool, feedback: String }

        let raw: RawValidation = serde_json::from_str(clean_json)
            .map_err(|e| format!("Validation parse error: {} | raw: {}", e, clean_json))?;

        Ok(ValidationResult {
            passed: raw.passed,
            feedback: raw.feedback,
        })
    }
}
