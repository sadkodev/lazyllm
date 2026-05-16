pub mod task;
pub mod worker;
pub mod embedder;
pub mod retriever;
pub mod summarizer;

pub use task::{BgTask, BgResult};
pub use worker::BackgroundWorker;
pub use embedder::OllamaEmbedder;
pub use retriever::RagRetriever;
pub use summarizer::CheckpointSummarizer;
