/// Embedding generator using Ollama nomic-embed-text.
/// For now, uses a simple hash-based placeholder so the architecture compiles
/// without requiring the embedding model to be downloaded.
pub struct OllamaEmbedder;

impl Default for OllamaEmbedder {
    fn default() -> Self {
        Self::new()
    }
}

impl OllamaEmbedder {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Placeholder: creates a deterministic 384-dim embedding from text hash.
    /// Replace with real nomic-embed-text call when available.
    #[must_use]
    pub fn placeholder_embedding(&self, text: &str) -> Vec<f32> {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let seed = hasher.finish();
        let mut vec = Vec::with_capacity(384);
        for i in 0..384 {
            let val = ((seed.wrapping_add(i as u64 * 31)) % 1000) as f32 / 1000.0;
            vec.push(val);
        }
        vec
    }
}
