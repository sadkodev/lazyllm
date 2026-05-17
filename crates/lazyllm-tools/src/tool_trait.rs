// Re-export Tool trait + ToolResult from lazyllm-core
pub use lazyllm_core::tool::{Tool, ToolResult};

#[async_trait::async_trait]
pub trait BackgroundClient: Send + Sync {
    async fn analyze_text(&self, text: &str, instruction: &str) -> Result<String, String>;
}
