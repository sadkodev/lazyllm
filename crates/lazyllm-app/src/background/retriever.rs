use lazyllm_storage::types::{SearchResult, VectorStore};
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct RagRetriever;

impl Default for RagRetriever {
    fn default() -> Self {
        Self::new()
    }
}

impl RagRetriever {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Retrieve top-k relevant context for a query.
    pub async fn retrieve(
        &self,
        query: &str,
        store: &Arc<Mutex<dyn VectorStore>>,
        embedder: &crate::background::embedder::OllamaEmbedder,
        k: usize,
    ) -> Result<Vec<SearchResult>, String> {
        let embedding = embedder.placeholder_embedding(query);
        let guard = store.lock().await;
        guard.search(&embedding, k)
    }
}
