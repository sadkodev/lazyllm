use crate::background::task::BgTask;
use crate::background::embedder::OllamaEmbedder;
use crate::background::retriever::RagRetriever;
use crate::background::summarizer::CheckpointSummarizer;
use lazyllm_llm::provider::LlmProvider;
use lazyllm_storage::types::VectorStore;
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};
use tracing::{info, error};

pub struct BackgroundWorker {
    rx: mpsc::Receiver<BgTask>,
    provider: Arc<Mutex<Box<dyn LlmProvider + Send + Sync>>>,
    embedder: OllamaEmbedder,
    #[allow(dead_code)]
    retriever: RagRetriever,
    summarizer: CheckpointSummarizer,
    vector_store: Option<Arc<Mutex<dyn VectorStore>>>,
}

impl BackgroundWorker {
    #[must_use]
    pub fn new(
        rx: mpsc::Receiver<BgTask>,
        provider: Box<dyn LlmProvider + Send + Sync>,
        vector_store: Option<Arc<Mutex<dyn VectorStore>>>,
    ) -> Self {
        Self {
            rx,
            provider: Arc::new(Mutex::new(provider)),
            embedder: OllamaEmbedder::new(),
            retriever: RagRetriever::new(),
            summarizer: CheckpointSummarizer::new(),
            vector_store,
        }
    }

    pub async fn run(mut self) {
        info!("BACKGROUND_WORKER | started");
        while let Some(task) = self.rx.recv().await {
            match task {
                BgTask::IndexMessage { session_id, workspace, role, content, message_index } => {
                    if let Some(ref store) = self.vector_store {
                        let id = format!("{session_id}_{message_index}");
                        let meta = format!("{{\"workspace\":\"{workspace}\",\"role\":\"{role:?}\"}}");
                        let embedding = self.embedder.placeholder_embedding(&content);
                        let mut guard = store.lock().await;
                        if let Err(e) = guard.insert(&id, &content, embedding, &meta) {
                            error!("RAG_INDEX_ERR | {}", e);
                        } else {
                            info!("RAG_INDEXED | {} | chars={}", id, content.len());
                        }
                    }
                }
                BgTask::Checkpoint { session_id, workspace: _, messages, checkpoint_index } => {
                    let summary = self.summarizer.summarize(&messages, &self.provider).await;
                    info!("CHECKPOINT_BG | {} | idx={} | summary_len={}", session_id, checkpoint_index, summary.len());
                }
                BgTask::UpdateProfile { workspace, conversation_snippet } => {
                    info!("PROFILE_BG | workspace={} | snippet_len={}", workspace, conversation_snippet.len());
                }
            }
        }
        info!("BACKGROUND_WORKER | stopped");
    }
}
