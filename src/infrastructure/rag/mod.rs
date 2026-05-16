pub trait VectorStore: Send + Sync {
    /// Insert a vector with its document text and metadata.
    fn insert(
        &mut self,
        id: &str,
        text: &str,
        embedding: Vec<f32>,
        metadata: &str,
    ) -> Result<(), String>;

    /// Search for the top-k most similar vectors to the given query embedding.
    fn search(
        &self,
        query_embedding: &[f32],
        k: usize,
    ) -> Result<Vec<SearchResult>, String>;

    /// Remove all vectors for a given workspace.
    fn clear_workspace(&mut self, workspace: &str) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub id: String,
    pub text: String,
    pub metadata: String,
    pub score: f32,
}

pub mod sqlite_vec_impl;
pub use sqlite_vec_impl::SqliteVecStore;
