use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use futures::StreamExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::mpsc;
use tokio_util::codec::FramedRead;

use crate::domain::editor::{AgentCommand, EditorEvent, EditorPosition};
use crate::infrastructure::editor::codec::MessagePackCodec;
use crate::infrastructure::editor::state::AgentContext;
use crate::ui::event::AppEvent;

pub type SharedCommandTx = Arc<tokio::sync::RwLock<Option<mpsc::Sender<AgentCommand>>>>;

pub fn create_shared_tx() -> SharedCommandTx {
    Arc::new(tokio::sync::RwLock::new(None))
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
        // Restrict socket to owner only (read/write)
        let metadata = std::fs::metadata(&self.socket_path)?;
        let mut permissions = metadata.permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(&self.socket_path, permissions)?;
        tracing::info!("IPC server listening on {:?}", self.socket_path);

        loop {
            let (stream, _) = listener.accept().await?;
            tracing::info!("Neovim client connecting...");

            let ctx = self.agent_ctx.clone();
            let tx = self.event_tx.clone();
            let shared_tx = self.shared_tx.clone();

            tokio::spawn(handle(stream, ctx, tx, shared_tx));
        }
    }
}
fn encode_cmd(cmd: &AgentCommand) -> Vec<u8> {
    let bytes = rmp_serde::to_vec_named(cmd).unwrap_or_default();
    let len = bytes.len() as u32;
    let mut buf = Vec::with_capacity(4 + bytes.len());
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(&bytes);
    let hex: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
    tracing::debug!("encode_cmd {} bytes: {}", hex.len()/2, hex);
    buf
}



async fn read_msg(stream: &mut tokio::net::UnixStream) -> io::Result<EditorEvent> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let msg_len = u32::from_be_bytes(len_buf) as usize;

    let mut payload = vec![0u8; msg_len];
    stream.read_exact(&mut payload).await?;

    rmp_serde::from_slice(&payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("decode: {}", e)))
}

async fn handle(
    mut stream: tokio::net::UnixStream,
    agent_ctx: AgentContext,
    event_tx: mpsc::Sender<AppEvent>,
    shared_tx: SharedCommandTx,
) {
    let our_cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "/".to_string());

    // ---- Phase 1: Handshake ----
    let nvim_cwd = match read_msg(&mut stream).await {
        Ok(EditorEvent::Handshake { cwd }) => cwd,
        Ok(other) => {
            tracing::warn!("Expected Handshake, got {:?}", other);
            let _ = event_tx.send(AppEvent::EditorEvent(other)).await;
            String::new()
        }
        Err(e) => {
            tracing::error!("Handshake read error: {}", e);
            let _ = stream.write_all(&encode_cmd(&AgentCommand::HandshakeResult {
                accepted: false,
                our_cwd,
            })).await;
            return;
        }
    };

    let nvim_canon = std::fs::canonicalize(&nvim_cwd)
        .unwrap_or_else(|_| PathBuf::from(&nvim_cwd));
    let our_canon = std::fs::canonicalize(&our_cwd)
        .unwrap_or_else(|_| PathBuf::from(&our_cwd));

    let accepted = nvim_canon == our_canon;

    tracing::info!(
        "Handshake: nvim={} our={} accepted={}",
        nvim_canon.display(), our_canon.display(), accepted
    );

    // Send result to Neovim
    if let Err(e) = stream.write_all(&encode_cmd(&AgentCommand::HandshakeResult {
        accepted,
        our_cwd: our_cwd.clone(),
    })).await {
        tracing::error!("Failed to send handshake result: {}", e);
        return;
    }

    if !accepted {
        tracing::info!(
            "Rejected connection: project mismatch (nvim={}, lazyllm={})",
            nvim_canon.display(), our_canon.display()
        );
        return;
    }

    tracing::info!("Handshake accepted");
    let _ = event_tx.send(AppEvent::EditorEvent(
        EditorEvent::Handshake { cwd: our_cwd }
    )).await;

    // ---- Phase 2: Bi-directional communication ----
    let (per_client_tx, per_client_rx) = mpsc::channel::<AgentCommand>(32);

    {
        let mut active = shared_tx.write().await;
        *active = Some(per_client_tx);
    }

    let (read_half, mut write_half) = stream.into_split();

    // Writer: AgentCommand → Neovim
    tokio::spawn(async move {
        let mut rx = per_client_rx;
        while let Some(cmd) = rx.recv().await {
            if let Err(e) = write_half.write_all(&encode_cmd(&cmd)).await {
                tracing::error!("Write error: {}", e);
                break;
            }
        }
    });

    // Reader: Neovim events → Rust
    let mut framed = FramedRead::new(read_half, MessagePackCodec);
    while let Some(result) = framed.next().await {
        match result {
            Ok(event) => {
                tracing::info!("📝 nvim event: {:?}", event);
                process_event(&event, &agent_ctx).await;
                let _ = event_tx.send(AppEvent::EditorEvent(event)).await;
            }
            Err(e) => {
                tracing::error!("Read error: {}", e);
                break;
            }
        }
    }

    tracing::info!("Neovim client disconnected");
}

async fn process_event(event: &EditorEvent, ctx: &AgentContext) {
    match event {
        EditorEvent::Handshake { .. } => {
            tracing::debug!("Handshake event in process_event (should not reach here)");
        }
        EditorEvent::CursorMoved { position, .. } => {
            ctx.set_position(position.clone()).await;
            ctx.user_active(&position.file, position.line).await;
            ctx.interpreter.cursor_moved(&position.file, position).await;
        }
        EditorEvent::TextChanged { file, changes, .. } => {
            ctx.user_active(file, 0).await;
            ctx.interpreter.text_changed(file, changes).await;
        }
        EditorEvent::CursorHold { position, .. } => {
            ctx.set_idle(&position.file).await;
            ctx.interpreter.cursor_hold(&position.file, position).await;
        }
        EditorEvent::BufWritePost { file, .. } => {
            ctx.set_idle(file).await;
            ctx.interpreter.buf_write_post(file).await;
        }
        EditorEvent::BufEnter { file, buffer_nr } => {
            ctx.set_position(EditorPosition {
                file: file.clone(),
                line: 0,
                column: 0,
                buffer_nr: *buffer_nr,
            }).await;
            ctx.user_active(file, 0).await;
            ctx.interpreter.buf_enter(file).await;
        }
    }
}
