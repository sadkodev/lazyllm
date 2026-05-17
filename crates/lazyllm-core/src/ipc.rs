use std::sync::Arc;
use tokio::sync::mpsc;
use crate::editor::AgentCommand;

pub type SharedCommandTx = Arc<tokio::sync::RwLock<Option<mpsc::Sender<AgentCommand>>>>;
