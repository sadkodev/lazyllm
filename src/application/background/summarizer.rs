use crate::application::ports::llm_provider::LlmProvider;
use crate::domain::message::MessageRole;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::info;

pub struct CheckpointSummarizer;

impl CheckpointSummarizer {
    pub fn new() -> Self {
        Self
    }

    pub async fn summarize(
        &self,
        messages: &[(MessageRole, String)],
        _provider: &Arc<Mutex<Box<dyn LlmProvider + Send + Sync>>>,
    ) -> String {
        // TODO: Call LLM with a summarization prompt. For now, return a concatenation.
        let lines: Vec<String> = messages.iter()
            .map(|(role, content)| {
                let label = match role {
                    MessageRole::User => "User",
                    MessageRole::Assistant => "Assistant",
                    MessageRole::System => "System",
                    MessageRole::Tool => "Tool",
                };
                format!("{}: {}", label, &content[..content.len().min(200)])
            })
            .collect();
        let summary = lines.join("\n");
        info!("SUMMARY | chars={} | msgs={}", summary.len(), messages.len());
        summary
    }
}
