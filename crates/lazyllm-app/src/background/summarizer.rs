use lazyllm_llm::provider::LlmProvider;
use lazyllm_core::message::MessageRole;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::info;

pub struct CheckpointSummarizer;

impl Default for CheckpointSummarizer {
    fn default() -> Self {
        Self::new()
    }
}

impl CheckpointSummarizer {
    #[must_use]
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
