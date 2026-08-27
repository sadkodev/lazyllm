//! Retrieval-augmented generation (RAG) service.
//!
//! Owns the `RagRetriever`, the optional `VectorStore` backend, and the
//! `OllamaEmbedder` used to embed queries. Provides:
//! - `attach_vector_store`: install a vector store backend.
//! - `enabled`: cheap check whether RAG is configured.
//! - `retrieve`: run a query and return relevant past messages.

use std::sync::Arc;

use tokio::sync::Mutex;

use crate::background::embedder::OllamaEmbedder;
use crate::background::retriever::RagRetriever;
use lazyllm_storage::types::VectorStore;

pub struct RagService {
    retriever: RagRetriever,
    vector_store: Option<Arc<Mutex<dyn VectorStore>>>,
    embedder: OllamaEmbedder,
}

impl RagService {
    #[must_use]
    pub fn new() -> Self {
        Self {
            retriever: RagRetriever::new(),
            vector_store: None,
            embedder: OllamaEmbedder::new(),
        }
    }

    pub fn attach_vector_store(&mut self, store: Arc<Mutex<dyn VectorStore>>) {
        self.vector_store = Some(store);
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.vector_store.is_some()
    }

    #[must_use]
    pub fn retriever(&self) -> &RagRetriever {
        &self.retriever
    }

    #[must_use]
    pub fn embedder(&self) -> &OllamaEmbedder {
        &self.embedder
    }

    #[must_use]
    pub fn vector_store(&self) -> Option<&Arc<Mutex<dyn VectorStore>>> {
        self.vector_store.as_ref()
    }
}

impl Default for RagService {
    fn default() -> Self {
        Self::new()
    }
}
