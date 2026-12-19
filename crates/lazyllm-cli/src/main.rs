use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use lazyllm_app::use_cases::chat_management::ChatService;
use lazyllm_app::adapters::{ChatServiceAdapter, SessionManagerAdapter};
use lazyllm_app::background::worker::BackgroundWorker;
use lazyllm_app::background::task::BgTask;
use lazyllm_app::config::global_config::FileConfigRepository;
use lazyllm_app::editor::ipc_server::{SharedCommandTx, create_shared_tx};
use lazyllm_app::editor::state::AgentContext;
use lazyllm_app::session::session_manager::SessionManager;
use lazyllm_app::session::strategies::{TruncateStrategy, SimpleTokenCounter, SummarizeStrategy, RagCompactStrategy, NoOpStrategy};
use lazyllm_llm::llm_api::{initialize_background_llm, initialize_llm_components};
use lazyllm_storage::sqlite_vec_impl::SqliteVecStore;
use lazyllm_storage::sqlite_storage::SqliteSessionStorage;
use lazyllm_storage::in_memory::InMemoryChatRepository;
use lazyllm_core::ports::{ChatPort, SessionPort};
use lazyllm_core::config::SessionStorageType;
use lazyllm_core::workspace::WorkspaceState;
use lazyllm_tui::tui::Tui;




#[derive(Parser)]
#[allow(clippy::struct_excessive_bools)] // independent CLI switches
#[command(name = "lazyllm")]
#[command(about = "Terminal-based LLM interface")]
struct Cli {
    /// Write a debug log (see --log-dir).
    #[arg(long)]
    debug: bool,

    /// Run without the TUI, reading commands from stdin (or --prompt).
    #[arg(long)]
    headless: bool,

    /// Model to use instead of the configured default.
    #[arg(long)]
    model: Option<String>,

    /// Initial agent mode: chat, plan, build or explore (headless).
    #[arg(long)]
    mode: Option<String>,

    /// Run this single prompt and exit (headless). Exit code 1 on failure.
    #[arg(long)]
    prompt: Option<String>,

    /// Write a JSONL trace of the run (events, tools, tokens, answer).
    #[arg(long)]
    trace: Option<PathBuf>,

    /// Directory for the --debug log. Default: $LAZYLLM_LOG_DIR or /tmp/opencode.
    #[arg(long)]
    log_dir: Option<PathBuf>,

    /// Don't touch global state: no background LLM worker, no RAG index, no
    /// workspace/session registration. For benchmarks and CI.
    #[arg(long)]
    isolated: bool,

    /// Print the active model's profile (tier, capabilities, policy) as JSON and exit.
    #[arg(long)]
    print_profile: bool,
}

#[allow(dead_code)]
#[allow(dead_code)]
fn cleanup_terminal() {
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::LeaveAlternateScreen);
}

#[allow(dead_code)]
fn setup_panic_hook() {
    std::panic::set_hook(Box::new(|panic_info| {
        cleanup_terminal();
        tracing::error!("Application panicked: {}", panic_info);
        std::process::exit(1);
    }));
}

/// `~/.config/lazyllm/workspaces/<workspace>/journal`.
fn journal_dir() -> PathBuf {
    let mut ws = WorkspaceState::load_or_default();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).to_string_lossy().to_string();
    let name = ws.activate_or_register_current_dir(&cwd);
    WorkspaceState::db_path_for(&name)
        .parent()
        .map_or_else(|| PathBuf::from("journal"), |p| p.join("journal"))
}

#[allow(dead_code)]
fn build_session_manager(config: &lazyllm_core::config::GlobalConfig) -> Option<SessionManager> {
    let mut ws = WorkspaceState::load_or_default();
    let current_dir = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .to_string_lossy()
        .to_string();
    ws.activate_or_register_current_dir(&current_dir);

    let storage: Arc<dyn lazyllm_core::session::StorageBackend> = match &config.session.storage_type {
        SessionStorageType::Sqlite => {
            let db_path = ws.active_db_path();
            if let Some(parent) = db_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match SqliteSessionStorage::new(&db_path) {
                Ok(raw) => Arc::new(raw),
                Err(e) => {
                    tracing::warn!("Failed to init session storage: {}", e);
                    return None;
                }
            }
        }
        SessionStorageType::Postgres => {
            return None;
        }
    };

    let token_counter: Arc<dyn lazyllm_core::session::TokenCounter> = Arc::new(SimpleTokenCounter::new());
    let token_strategy: Arc<dyn lazyllm_core::session::TokenStrategy> =
        match config.session.token_strategy.as_str() {
            "summarize" => Arc::new(SummarizeStrategy::new()),
            "rag_compact" => Arc::new(RagCompactStrategy::new()),
            "noop" => Arc::new(NoOpStrategy::default()),
            _ => Arc::new(TruncateStrategy::new()),
        };

    let manager = SessionManager::new(storage, token_counter, token_strategy)
        .with_max_tokens(config.session.max_context_tokens.resolve(32768))
        .with_auto_compact_threshold(config.session.auto_compact_threshold)
        .with_auto_compact(config.session.auto_compact)
        .with_workspace(current_dir);

    Some(manager)
}

#[tokio::main]
#[allow(dead_code)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if cli.debug {
        use tracing_subscriber::fmt;
        use tracing_subscriber::prelude::*;

        let log_dir = cli.log_dir.clone()
            .or_else(|| std::env::var_os("LAZYLLM_LOG_DIR").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/tmp/opencode"));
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

    let mut global_config = config_repository.load()?;
    global_config.validate()?;
    if let Some(model) = &cli.model {
        let provider = global_config.default_provider.clone();
        if let Some(pc) = global_config.providers.get_mut(&provider) {
            pc.default_model.clone_from(model);
        }
    }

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
    // Session journal next to the workspace's sessions.db, one file per
    // session; `--isolated` keeps it in memory.
    if !cli.isolated {
        chat_service_instance.set_journal(Arc::new(lazyllm_core::journal::Journal::persistent(journal_dir())));
    }

    // ── Background LLM Sidecar ─────────────────────────────────────────
    let (bg_tx, bg_rx) = tokio::sync::mpsc::channel::<BgTask>(100);
    let bg_config = &global_config.background;

    let vector_store = if bg_config.rag_index && !cli.isolated {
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
    if cli.isolated {
        tracing::info!("BACKGROUND | disabled by --isolated");
    } else {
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

    // Load skill registry from project root
    let project_root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    if let Err(e) = chat_service_instance.load_skills(&project_root) {
        tracing::warn!("Failed to load skills from {:?}: {}", project_root, e);
    } else {
        let count = chat_service_instance.skill_registry().try_read().map(|r| r.count()).unwrap_or(0);
        tracing::info!("Loaded {} skills from {:?}", count, project_root);
    }

    // Shared IPC channel: tools write AgentCommands here, nvim reads them
    let ipc_tx: SharedCommandTx = create_shared_tx();
    let ipc_ctx = AgentContext::new();

    // Register Tools
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::file_write::FileWriteTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::file_replace::FileReplaceTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::shell_command::ShellCommandTool));
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::read_file::ReadFileTool));
    // Tasks tool for agent sub-task tracking (Claude Code-style TodoWrite)
    chat_service_instance.register_tool(Arc::new(lazyllm_tools::handlers::tasks::TasksTool::new()));
    if global_config.experimental.nvim_integration {
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_replace_lines::NvimReplaceLinesTool::new(
                ipc_tx.clone(),
                Arc::new(ipc_ctx.clone()),
            ),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_insert::NvimInsertTool::new(ipc_tx.clone(), Arc::new(ipc_ctx.clone())),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_read_file::NvimReadFileTool::new(Arc::new(ipc_ctx.clone())),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_exec_command::NvimExecCommandTool::new(ipc_tx.clone()),
        ));
        chat_service_instance.register_tool(Arc::new(
            lazyllm_tools::handlers::nvim_get_diagnostics::NvimGetDiagnosticsTool::new(
                ipc_tx.clone(),
                Arc::new(ipc_ctx.clone()),
            ),
        ));
    }

    // Register SkillTool
    let skill_handle = chat_service_instance.skill_registry_handle();
    chat_service_instance.register_tool(Arc::new(
        lazyllm_tools::handlers::skill::SkillTool::new(skill_handle),
    ));

    // ── MCP: TEMPORARILY DISABLED for debugging ─────
    // let mut _mcp_manager: Option<McpClientManager> = None;
    // { ... MCP connect_all ... }

    let chat_service = Arc::new(tokio::sync::Mutex::new(chat_service_instance));

    {
        let mut guard = chat_service.lock().await;
        if let Some(ref store) = vector_store {
            guard.attach_vector_store(store.clone());
            tracing::info!("RAG | vector_store attached to ChatService");
        }
        guard.register_tool(Arc::new(
            lazyllm_tools::handlers::background_research::BackgroundResearchTool::new(Arc::new(lazyllm_app::use_cases::chat::background_adapter::BackgroundClientAdapter::new(chat_service.clone())) as Arc<dyn lazyllm_tools::tool_trait::BackgroundClient>),
        ));
        // Enable multi-agent mode if experimental flag is set
        guard.enable_multi_agent(global_config.experimental.multi_agent);
    }

    // ── Spawn filesystem watchers for hot-reload ────────────────────
    lazyllm_app::watcher::spawn_skill_watcher(project_root.clone(), chat_service.clone());
    lazyllm_app::watcher::spawn_agent_watcher(agents_dir.clone(), chat_service.clone());

    // ── Build TUI port adapters ────────────────────────────────────────
    let chat_port: Arc<dyn ChatPort> = Arc::new(ChatServiceAdapter::new(
        chat_service.clone(),
        &global_config,
    ));

    if cli.headless {
        let opts = lazyllm_cli::headless::HeadlessOptions {
            mode: cli.mode.clone(),
            prompt: cli.prompt.clone(),
            trace: cli.trace.clone(),
            print_profile: cli.print_profile,
        };
        let ok = lazyllm_cli::headless::run_headless(chat_service.clone(), &global_config, opts).await?;
        if !ok {
            std::process::exit(1);
        }
        return Ok(());
    }

    let session_port: Option<Arc<dyn SessionPort>> = build_session_manager(&global_config)
        .map(|mgr| Arc::new(SessionManagerAdapter::new(mgr)) as Arc<dyn SessionPort>);

    {
        let tui = Tui::new(
            chat_port,
            session_port,
            &global_config,
            ipc_tx,
            ipc_ctx.clone(),
            tool_permissions.clone(),
            None, // mcp_names: TEMPORARILY DISABLED
            {
                let guard = chat_service.lock().await;
                Some(guard.agent_count_handle())
            },
            {
                let guard = chat_service.lock().await;
                Some(guard.skill_count_handle())
            },
        )?;
        tui.run().await?;
    }

    Ok(())
}
