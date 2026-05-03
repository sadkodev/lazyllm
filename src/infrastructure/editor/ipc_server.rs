use std::io;
use std::path::PathBuf;
use futures::StreamExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio_util::codec::FramedRead;

use crate::domain::editor::{AgentCommand, EditorEvent};
use crate::infrastructure::editor::codec::MessagePackCodec;
use crate::infrastructure::editor::state::AgentContext;
use crate::ui::event::AppEvent;

/// Handle to the IPC server, exposed to TUI for cleanup.
#[derive(Debug)]
pub struct IpcServerHandle {
    pub socket_path: PathBuf,
    _sender: mpsc::Sender<AgentCommand>,
}

/// IPC server listens on a Unix Domain Socket for Neovim connections.
pub struct IpcServer {
    socket_path: PathBuf,
    agent_ctx: AgentContext,
    event_tx: mpsc::Sender<AppEvent>,
    command_rx: mpsc::Receiver<AgentCommand>,
}

impl IpcServer {
    pub fn new(
        socket_path: PathBuf,
        agent_ctx: AgentContext,
        event_tx: mpsc::Sender<AppEvent>,
    ) -> (Self, mpsc::Sender<AgentCommand>) {
        let (cmd_tx, cmd_rx) = mpsc::channel::<AgentCommand>(32);
        (
            Self {
                socket_path,
                agent_ctx,
                event_tx,
                command_rx: cmd_rx,
            },
            cmd_tx,
        )
    }

    pub async fn run(mut self) -> io::Result<()> {
        // Remove stale socket file
        let _ = std::fs::remove_file(&self.socket_path);
        let listener = UnixListener::bind(&self.socket_path)?;
        log::info!("IPC server listening on {:?}", self.socket_path);

        loop {
            let (stream, _) = listener.accept().await?;
            log::info!("Neovim client connected");
            let ctx = self.agent_ctx.clone();
            let tx = self.event_tx.clone();
            tokio::spawn(handle_client(stream, ctx, tx));
        }
    }

    /// Return a handle for external cleanup (e.g., remove socket on shutdown).
    pub fn handle(&self, cmd_tx: mpsc::Sender<AgentCommand>) -> IpcServerHandle {
        IpcServerHandle {
            socket_path: self.socket_path.clone(),
            _sender: cmd_tx,
        }
    }
}

async fn handle_client(
    stream: UnixStream,
    agent_ctx: AgentContext,
    event_tx: mpsc::Sender<AppEvent>,
) {
    let (read_half, mut _write_half) = stream.into_split();
    let mut framed = FramedRead::new(read_half, MessagePackCodec);

    while let Some(result) = framed.next().await {
        match result {
            Ok(event) => {
                log::debug!("Received event from nvim: {:?}", event);

                // Update file state based on event type
                match &event {
                    EditorEvent::CursorMoved { position, .. } => {
                        agent_ctx.user_active(&position.file, position.line).await;
                    }
                    EditorEvent::TextChanged { file, .. } => {
                        log::debug!("File dirty: {}", file);
                        agent_ctx.user_active(file, 0).await;
                    }
                    EditorEvent::CursorHold { position, .. } => {
                        log::info!("File idle: {} (CursorHold at line {})", position.file, position.line);
                        agent_ctx.set_idle(&position.file).await;
                    }
                    EditorEvent::BufWritePost { file, .. } => {
                        log::info!("File saved: {}", file);
                        agent_ctx.set_idle(file).await;
                    }
                    EditorEvent::BufEnter { file, .. } => {
                        log::debug!("Buffer entered: {}", file);
                        agent_ctx.user_active(file, 0).await;
                    }
                }

                // Forward to TUI event loop
                let _ = event_tx.send(AppEvent::EditorEvent(event)).await;
            }
            Err(e) => {
                log::error!("LazyLLM IPC client error: {}", e);
                break;
            }
        }
    }
    log::info!("Neovim client disconnected");
}
