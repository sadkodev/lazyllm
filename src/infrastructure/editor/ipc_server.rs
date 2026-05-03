use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use futures::StreamExt;
use tokio::io::AsyncWriteExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio_util::codec::FramedRead;

use crate::domain::editor::{AgentCommand, EditorEvent};
use crate::infrastructure::editor::codec::MessagePackCodec;
use crate::infrastructure::editor::state::AgentContext;
use crate::ui::event::AppEvent;

pub type SharedCommandTx = Arc<tokio::sync::RwLock<Option<mpsc::Sender<AgentCommand>>>>;

pub fn create_shared_tx() -> SharedCommandTx {
    Arc::new(tokio::sync::RwLock::new(None))
}

#[derive(Debug)]
pub struct IpcServerHandle {
    pub socket_path: PathBuf,
}

pub struct IpcServer {
    socket_path: PathBuf,
    agent_ctx: AgentContext,
    event_tx: mpsc::Sender<AppEvent>,
    shared_tx: SharedCommandTx,
}

impl IpcServer {
    pub fn new(
        socket_path: PathBuf,
        agent_ctx: AgentContext,
        event_tx: mpsc::Sender<AppEvent>,
        shared_tx: SharedCommandTx,
    ) -> (Self, SharedCommandTx) {
        (
            Self { socket_path, agent_ctx, event_tx, shared_tx: shared_tx.clone() },
            shared_tx,
        )
    }

    pub async fn run(self) -> io::Result<()> {
        let _ = std::fs::remove_file(&self.socket_path);
        let listener = UnixListener::bind(&self.socket_path)?;
        log::info!("IPC server listening on {:?}", self.socket_path);

        loop {
            let (stream, _) = listener.accept().await?;
            log::info!("Neovim client connected");

            let ctx = self.agent_ctx.clone();
            let tx = self.event_tx.clone();
            let shared_tx = self.shared_tx.clone();
            let (per_client_tx, per_client_rx) = mpsc::channel::<AgentCommand>(32);

            // Publish this client's sender so tools can reach it
            {
                let mut active = shared_tx.write().await;
                *active = Some(per_client_tx);
            }

            let (read_half, mut write_half) = stream.into_split();

            // Writer: commands from Rust to Neovim
            tokio::spawn(async move {
                let mut rx = per_client_rx;
                while let Some(cmd) = rx.recv().await {
                    let bytes = match rmp_serde::to_vec(&cmd) {
                        Ok(b) => b,
                        Err(e) => {
                            log::error!("Failed to encode command: {}", e);
                            continue;
                        }
                    };
                    let len = bytes.len() as u32;
                    let mut buf = Vec::with_capacity(4 + bytes.len());
                    buf.extend_from_slice(&len.to_be_bytes());
                    buf.extend_from_slice(&bytes);
                    if let Err(e) = write_half.write_all(&buf).await {
                        log::error!("Failed to send command to nvim: {}", e);
                        break;
                    }
                }
            });

            // Reader: events from Neovim to Rust
            tokio::spawn(async move {
                let mut framed = FramedRead::new(read_half, MessagePackCodec);
                while let Some(result) = framed.next().await {
                    match result {
                        Ok(event) => {
                            process_event(&event, &ctx).await;
                            let _ = tx.send(AppEvent::EditorEvent(event)).await;
                        }
                        Err(e) => {
                            log::error!("IPC read error: {}", e);
                            break;
                        }
                    }
                }
                log::info!("Neovim client disconnected");
            });
        }
    }

    pub fn handle(&self) -> IpcServerHandle {
        IpcServerHandle {
            socket_path: self.socket_path.clone(),
        }
    }
}

async fn process_event(event: &EditorEvent, ctx: &AgentContext) {
    match event {
        EditorEvent::CursorMoved { position, .. } => {
            ctx.user_active(&position.file, position.line).await;
        }
        EditorEvent::TextChanged { file, .. } => {
            ctx.user_active(file, 0).await;
        }
        EditorEvent::CursorHold { position, .. } => {
            ctx.set_idle(&position.file).await;
        }
        EditorEvent::BufWritePost { file, .. } => {
            ctx.set_idle(file).await;
        }
        EditorEvent::BufEnter { file, .. } => {
            ctx.user_active(file, 0).await;
        }
    }
}
