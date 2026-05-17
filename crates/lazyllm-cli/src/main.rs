use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use lazyllm_app::use_cases::chat_management::ChatService;
use lazyllm_app::background::worker::BackgroundWorker;
use lazyllm_app::background::task::BgTask;
use lazyllm_app::config::global_config::FileConfigRepository;
use lazyllm_app::editor::ipc_server::{SharedCommandTx, create_shared_tx};
use lazyllm_app::editor::state::AgentContext;
use lazyllm_llm::llm_api::{initialize_background_llm, initialize_llm_components};
use lazyllm_storage::sqlite_vec_impl::SqliteVecStore;
use lazyllm_storage::in_memory::InMemoryChatRepository;
use lazyllm_storage::types::ChatRepository;
use lazyllm_tui::tui::Tui;

#[derive(Parser)]
#[command(name = "lazyllm")]
#[command(about = "Terminal-based LLM interface")]
struct Cli {
    #[arg(long)]
    debug: bool,
}

fn cleanup_terminal() {
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::LeaveAlternateScreen);
}

fn setup_panic_hook() {
    std::panic::set_hook(Box::new(|panic_info| {
        cleanup_terminal();
        tracing::error!("Application panicked: {}", panic_info);
        std::process::exit(1);
    }));
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if cli.debug {
        use tracing_subscriber::fmt;
        use tracing_subscriber::prelude::*;

        let log_dir = std::path::PathBuf::from("/tmp/opencode");
        std::fs::create_dir_all(&log_dir).ok();
        let file_appender = tracing_appender::rolling::never(&log_dir, "request.log");
        let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
        Box::leak(Box::new(guard));

        let file_layer = fmt::layer()
            .with_writer(non_blocking)
            .with_ansi(false)
            .with_target(false)
            .with_thread_ids(false)
            .compact();

        tracing_subscriber::registry()
            .with(tracing_subscriber::filter::LevelFilter::DEBUG)
            .with(file_layer)
            .init();
    }

    setup_panic_hook();

    let config_path = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("lazyllm/lazyllm.toml");
    let config_repository = FileConfigRepository::new(config_path);

    let global_config = config_repository.load()?;
    global_config.validate()?;

    let (llm_provider, current_model) = initialize_llm_components(&global_config)?;

    let chat_repository = Box::new(InMemoryChatRepository::new());

    let tool_permissions = std::sync::Arc::new(tokio::sync::Mutex::new(
        lazyllm_core::permissions::ToolPermissions::new(),
    ));

    let mut chat_service_instance = ChatService::new(
        llm_provider,
        chat_repository,
        current_model,
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    chat_service_instance.set_tool_permissions(tool_permissions.clone());

    // ── Background LLM Sidecar ─────────────────────────────────────────
    let (bg_tx, bg_rx) = tokio::sync::mpsc::channel::<BgTask>(100);
    let bg_config = &global_config.background;

    let vector_store = if bg_config.rag_index {
        let rag_db = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lazyllm/rag.sqlite");
        std::fs::create_dir_all(rag_db.parent().unwrap()).ok();
        match SqliteVecStore::new(&rag_db) {
            Ok(store) => {
                tracing::info!("RAG_STORE | initialized at {:?}", rag_db);
                let store_arc: Arc<
                    tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>,
                > = Arc::new(tokio::sync::Mutex::new(store));
                Some(store_arc)
            }
            Err(e) => {
                tracing::warn!("RAG_STORE_ERR | failed to init: {}", e);
                None
            }
        }
    } else {
        None
    };

    // Spawn background worker in a separate tokio task
    match initialize_background_llm(&global_config) {
        Ok((bg_provider, _bg_model)) => {
            let worker = BackgroundWorker::new(bg_rx, bg_provider, vector_store.clone());
            tokio::spawn(async move {
                worker.run().await;
            });
            chat_service_instance.attach_background(bg_tx);
            tracing::info!(
                "BACKGROUND | worker spawned | rag_index={} | rag_retrieve={}",
                bg_config.rag_index,
                bg_config.rag_retrieve
            );
        }
        Err(e) => {
            tracing::warn!(
                "BACKGROUND | failed to init background LLM: {}. Background tasks disabled.",
                e
            );
        }
    }

    chat_service_instance.initialize().await?;

    // Load agent registry from config directory
    let agents_dir = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("lazyllm/agent/agents");
    if let Err(e) = chat_service_instance.load_agents(&agents_dir) {
        tracing::warn!("Failed to load agents from {:?}: {}", agents_dir, e);
    } else {
        let count = chat_service_instance.agent_registry().count();
        tracing::info!("Loaded {} agents from {:?}", count, agents_dir);
    }

    // Shared IPC channel: tools write AgentCommands here, nvim reads them
    let ipc_tx: SharedCommandTx = create_shared_tx();
    let ipc_ctx = AgentContext::new();

    // Register Tools
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::file_write::FileWriteTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::file_replace::FileReplaceTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::shell_command::ShellCommandTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::read_file::ReadFileTool));
    if global_config.experimental.nvim_integration {
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_replace_lines::NvimReplaceLinesTool::new(
                ipc_tx.clone(),
                Arc::new(ipc_ctx.clone()) as Arc<dyn lazyllm_core::editor::EditorClient>,
            ),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_insert::NvimInsertTool::new(ipc_tx.clone(), ipc_ctx.clone()),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_read_file::NvimReadFileTool::new(Arc::new(ipc_ctx.clone()) as Arc<dyn lazyllm_core::editor::EditorClient>),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_exec_command::NvimExecCommandTool::new(ipc_tx.clone()),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_get_diagnostics::NvimGetDiagnosticsTool::new(
                ipc_tx.clone(),
                Arc::new(ipc_ctx.clone()) as Arc<dyn lazyllm_core::editor::EditorClient>,
            ),
        ));
    }

    let chat_service = Arc::new(tokio::sync::Mutex::new(chat_service_instance));

    {
        let mut guard = chat_service.lock().await;
        if let Some(ref store) = vector_store {
            guard.attach_vector_store(store.clone());
            tracing::info!("RAG | vector_store attached to ChatService");
        }
        guard.register_tool(Arc::new(
            lazyllm_tools::handlers::background_research::BackgroundResearchTool::new(chat_service.clone()),
        ));
        // Enable multi-agent mode if experimental flag is set
        guard.enable_multi_agent(global_config.experimental.multi_agent);
    }

    let tui = Tui::new(
        chat_service.clone(),
        &global_config,
        ipc_tx,
        Arc::new(ipc_ctx.clone()) as Arc<dyn lazyllm_core::editor::EditorClient>,
        tool_permissions.clone(),
    )?;
    tui.run().await?;

    Ok(())
}
