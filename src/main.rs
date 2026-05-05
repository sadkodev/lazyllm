use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use lazyllm::application::ChatService;
use lazyllm::application::ports::chat_repository::ConfigRepository;
use lazyllm::infrastructure::config::global_config::FileConfigRepository;
use lazyllm::infrastructure::editor::ipc_server::{SharedCommandTx, create_shared_tx};
use lazyllm::infrastructure::editor::state::AgentContext;
use lazyllm::infrastructure::llm_api::initialize_llm_components;
use lazyllm::infrastructure::repository::in_memory::InMemoryChatRepository;
use lazyllm::ui::tui::Tui;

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
        log::error!("Application panicked: {}", panic_info);
        std::process::exit(1);
    }));
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if cli.debug {
        env_logger::Builder::new()
            .filter_level(log::LevelFilter::Debug)
            .filter_level(log::LevelFilter::Info)
            .format_timestamp_secs()
            .target(env_logger::Target::Stderr)
            .init();
        log::info!("Debug logging enabled (--debug)");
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

    let mut chat_service_instance = ChatService::new(
        llm_provider,
        chat_repository,
        current_model,
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );

    chat_service_instance.initialize().await?;

    // Load agent registry from config directory
    let agents_dir = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("lazyllm/agent/agents");
    if let Err(e) = chat_service_instance.load_agents(&agents_dir) {
        log::warn!("Failed to load agents from {:?}: {}", agents_dir, e);
    } else {
        let count = chat_service_instance.agent_registry().count();
        log::info!("Loaded {} agents from {:?}", count, agents_dir);
    }

    // Shared IPC channel: tools write AgentCommands here, nvim reads them
    let ipc_tx: SharedCommandTx = create_shared_tx();
    let ipc_ctx = AgentContext::new();

    // Register Tools
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::FileReadTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::FileWriteTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::FileReplaceTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::FileDeleteTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::SystemInfoTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::FileMapTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::RunCommandTool));
    chat_service_instance.register_tool(Arc::new(lazyllm::infrastructure::tools::EnvironmentTool));
    chat_service_instance.register_tool(Arc::new(
        lazyllm::infrastructure::tools::NvimReplaceLinesTool::new(ipc_tx.clone(), ipc_ctx.clone()),
    ));
    chat_service_instance.register_tool(Arc::new(
        lazyllm::infrastructure::tools::NvimInsertTool::new(ipc_tx.clone(), ipc_ctx.clone()),
    ));
    chat_service_instance.register_tool(Arc::new(
        lazyllm::infrastructure::tools::NvimReadFileTool::new(ipc_ctx.clone()),
    ));
    chat_service_instance.register_tool(Arc::new(
        lazyllm::infrastructure::tools::NvimExecCommandTool::new(ipc_tx.clone()),
    ));
    chat_service_instance.register_tool(Arc::new(
        lazyllm::infrastructure::tools::NvimGetDiagnosticsTool::new(ipc_tx.clone(), ipc_ctx.clone()),
    ));

    let chat_service = Arc::new(tokio::sync::Mutex::new(chat_service_instance));

    {
        let mut guard = chat_service.lock().await;
        guard.register_tool(Arc::new(
            lazyllm::infrastructure::tools::BackgroundResearchTool::new(chat_service.clone()),
        ));
    }

    let tui = Tui::new(
        chat_service.clone(),
        &global_config,
        ipc_tx,
        ipc_ctx.clone(),
    )?;
    tui.run().await?;

    Ok(())
}
