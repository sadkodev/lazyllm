use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use crossterm::event;
use tracing::{debug, info};
use futures::{FutureExt, StreamExt};
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use ratatui::layout::Rect;

use crate::application::session::{SessionManager, SimpleTokenCounter, TruncateStrategy, SummarizeStrategy, RagCompactStrategy, NoOpStrategy};
use crate::domain::config::{GlobalConfig};
use crate::domain::model::{Model, ModelProvider};
use crate::domain::config::ShortcutMode;
use crate::domain::workspace::{WorkspaceState, dir_to_name};
use crate::infrastructure::config::global_config::FileConfigRepository;
use crate::infrastructure::config::theme_config::ThemeRepository;
use crate::infrastructure::llm::provider_factory::{DefaultLlmProviderFactory, LlmProviderFactory};
use crate::infrastructure::security::SystemInfo;
use crate::infrastructure::editor::ipc_server::{IpcServer, SharedCommandTx};
use crate::infrastructure::editor::state::AgentContext;
use crate::infrastructure::session::SqliteSessionStorage;
use crate::ui::event::{AppEvent, PermissionResponse};
use crate::domain::security::RiskLevel;
use crate::clipboard::clipboard_copy;
use crate::domain::message::PrefixedMessage;
use crate::ui::icons::{ICON_PLAN, ICON_SUCCESS, ICON_WARNING, ICON_INFO, ICON_APPROVED, TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES, TOOL_PREVIEW_BOTTOM_LINES};
use crate::{
    application::ChatService,
    ui::components::header::{CallStatus, HeaderData},
};

use super::components::chat::{ChatMessageType, ContentFormat};
use super::components::thinking_bar::ModelState;
use super::{
    components::{
        ActionItem, ActionMenu, AgentStatus, ChatArea, Header, InputArea, LayoutManager, ModelPicker,
        PermissionBar, SessionPicker, ShortcutPicker, StatusBar, ThinkingBar, TuiMode, AgentMode, View,
    },
    handler::{EventHandler, TerminalManager},
    tool_permissions::ToolPermissions,
};

pub struct Tui {
    terminal_manager: TerminalManager,
    input_area: InputArea,
    chat_area: ChatArea,
    header: Header,
    status_bar: StatusBar,
    thinking_bar: ThinkingBar,
    model_picker: ModelPicker,
    action_menu: ActionMenu,
    current_view: View,
    chat_service: Arc<Mutex<ChatService>>,
    global_config: GlobalConfig,
    event_sender: mpsc::Sender<AppEvent>,
    event_receiver: mpsc::Receiver<AppEvent>,
    explanation_buffer: String,
    is_waiting_explanation: bool,
    active_cancel_token: Option<CancellationToken>,
    session_picker: SessionPicker,
    session_manager: Option<SessionManager>,
    last_tool_output: String,
    last_tool_call_hash: String,
    repetition_count: usize,
    shortcut_picker: ShortcutPicker,
    config_repo: FileConfigRepository,
    pub pending_tool_input: Option<String>,
    agent_ctx: AgentContext,
    shared_tx: Option<SharedCommandTx>,
    agent_status: AgentStatus,
    tool_permissions: Arc<tokio::sync::Mutex<crate::ui::tool_permissions::ToolPermissions>>,
    pending_permission_tx: Option<tokio::sync::oneshot::Sender<PermissionResponse>>,
    permission_bar: Option<PermissionBar>,
}

fn generate_session_title(first_message: &str) -> String {
    let cleaned = first_message
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(50)
        .collect::<String>();
    if cleaned.len() == 50 {
        format!("{}...", cleaned)
    } else if cleaned.len() > 3 {
        cleaned
    } else {
        format!("Chat {}", chrono::Local::now().format("%m-%d %H:%M"))
    }
}

impl Tui {
    pub fn new(chat_service: Arc<Mutex<ChatService>>, config: &GlobalConfig, shared_tx: SharedCommandTx, agent_ctx: AgentContext, tool_permissions: Arc<tokio::sync::Mutex<crate::ui::tool_permissions::ToolPermissions>>) -> io::Result<Self> {
        let (event_sender, event_receiver) = mpsc::channel(100);
        let root_path = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let theme_repo = ThemeRepository::new();
        let theme = theme_repo.load(&config.ui.theme);

        let mut action_items: Vec<ActionItem> = config.commands.slash_commands
            .iter()
            .filter(|c| c.is_ai_agent)
            .map(|c| ActionItem {
                label: {
                    let mut chars = c.name.chars();
                    match chars.next() {
                        None => String::new(),
                        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
                    }
                },
                command: format!("/{}", c.name),
                description: c.description.clone().unwrap_or_default(),
            })
            .collect();
        action_items.push(ActionItem {
            label: "Copy".into(),
            command: "/copy".into(),
            description: "Copy selection to clipboard".into(),
        });

        let session_manager = Self::init_session_manager(config);
        
        let initial_model = config.get_provider(&config.default_provider)
            .map(|p| p.default_model.clone())
            .unwrap_or_else(|_| "ollama".to_string());

        // Eager-spawn IPC server so Neovim can connect at any time
        if config.experimental.nvim_integration {
            let socket_path = PathBuf::from("/tmp/lazyllm-nvim.sock");
            let (_srv, _tx) = IpcServer::new(
                socket_path,
                agent_ctx.clone(),
                event_sender.clone(),
                shared_tx.clone(),
            );
            tokio::spawn(async move {
                if let Err(e) = _srv.run().await {
                    tracing::error!("IPC server error: {}", e);
                }
            });
        }

        let agent_status = AgentStatus::new(theme.clone());

        Ok(Self {
            terminal_manager: TerminalManager::new()?,
            input_area: InputArea::new(
                root_path,
                config.shortcuts.clone(),
                theme.clone(),
                config.ui.icons.clone(),
                config.commands.clone(),
            ),
            chat_area: ChatArea::new(theme.clone(), config.ui.icons.clone()),
            model_picker: ModelPicker::new(),
            action_menu: ActionMenu::new("Selection Actions", action_items),
            thinking_bar: ThinkingBar::new(),
            header: Header {
                data: HeaderData {
                    name: "LazyLLM".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    model: initial_model,
                    agents_count: 1,
                    skills_count: 1,
                    mcp_count: 0,
                    status: CallStatus::Idle,
                    spinner_frame: 0,
                    nvim_connected: false,
                    active_agent: None,
                    agent_mode: AgentMode::None,
                },
                theme: theme.clone(),
                icons: config.ui.icons.clone(),
                nvim_integration: config.experimental.nvim_integration,
            },
            status_bar: StatusBar {
                mode: TuiMode::Normal,
                hint: String::new(),
                session_id: uuid::Uuid::new_v4().to_string(),
                pwd: SystemInfo::get_pwd(),
                git_branch: SystemInfo::get_git_branch().unwrap_or_default(),
                input_tokens: 0,
                output_tokens: 0,
                context_tokens: 0,
                max_context_tokens: config.session.max_context_tokens.resolve(32768) as u32,
                theme,
                config: config.ui.linebar.clone(),
                icons: config.ui.icons.clone(),
                streaming_chars: 0,
                is_streaming: false,
                workspace: dir_to_name(&SystemInfo::get_pwd()),
            },
            current_view: View::Normal,
            chat_service,
            global_config: config.clone(),
            event_sender,
            event_receiver,
            explanation_buffer: String::new(),
            is_waiting_explanation: false,
            active_cancel_token: None,
            session_picker: SessionPicker::new(),
            session_manager,
            last_tool_output: String::new(),
            last_tool_call_hash: String::new(),
            repetition_count: 0,
            shortcut_picker: ShortcutPicker::new(),
            agent_ctx: agent_ctx.clone(),
            shared_tx: Some(shared_tx.clone()),
            config_repo: FileConfigRepository::new(
                dirs::config_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("lazyllm")
                    .join("lazyllm.toml")
            ),
            pending_tool_input: None,
            agent_status,
            tool_permissions,
            pending_permission_tx: None,
            permission_bar: None,
        })
    }

    fn init_session_manager(config: &GlobalConfig) -> Option<SessionManager> {
        // 1. Load workspace state (auto-register current dir)
        let mut ws = WorkspaceState::load_or_default();
        let current_dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .to_string_lossy()
            .to_string();
        let active_ws_name = ws.activate_or_register_current_dir(&current_dir);

        let storage = match &config.session.storage_type {
            crate::domain::config::SessionStorageType::Sqlite => {
                let db_path = ws.active_db_path();
                // Ensure directory exists
                if let Some(parent) = db_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let raw_storage = SqliteSessionStorage::new(&db_path).ok()?;
                Arc::new(raw_storage)
            }
            crate::domain::config::SessionStorageType::Postgres => {
                return None;
            }
        };

        let token_counter = Arc::new(SimpleTokenCounter::new());
        let token_strategy: Arc<dyn crate::domain::session::TokenStrategy> =
            match config.session.token_strategy.as_str() {
                "summarize" => Arc::new(SummarizeStrategy::new()),
                "rag_compact" => Arc::new(RagCompactStrategy::new()),
                "noop" => Arc::new(NoOpStrategy::default()),
                _ => Arc::new(TruncateStrategy::new()),
            };

        let mut manager = SessionManager::new(storage, token_counter, token_strategy);
        manager = manager
            .with_max_tokens(config.session.max_context_tokens.resolve(32768))
            .with_auto_compact_threshold(config.session.auto_compact_threshold)
            .with_auto_compact(config.session.auto_compact)
            .with_workspace(current_dir);

        Some(manager)
    }

    fn load_master_prompt() -> String {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let master_path = std::path::PathBuf::from(home)
            .join(".config/lazyllm/agent/MASTER.md");
        
        std::fs::read_to_string(master_path).unwrap_or_else(|_| {
            "# Master Prompt\nYou are LazyLLM, a specialized software engineering assistant.".to_string()
        })
    }

    async fn initialize_session(&mut self) {
        if let Some(ref mut manager) = self.session_manager {
            match manager.list_sessions() .await {
                Ok(sessions) if !sessions.is_empty() => {
                    // Load the most recently updated session
                    let mut sorted_sessions = sessions;
                    sorted_sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                    let latest = &sorted_sessions[0];
                    
                    let loaded_session_result = manager.load_session(&latest.id).await;
                    match loaded_session_result {
                        Ok(loaded_session) => {
                            self.status_bar.session_id = loaded_session.id.clone();
                            
                            // Restore Model and Provider from session
                            let model_name = loaded_session.model_name.clone();

                            // RE-BORROW manager to get the context
                            if let Some(ref mut manager) = self.session_manager {
                                if let Some(ctx) = manager.get_active_context() {
                                    // Sync ChatService history
                                    let chat_service_clone = Arc::clone(&self.chat_service);
                                    let mut chat_service_guard = chat_service_clone.lock().await;
                                    let _ = chat_service_guard.create_new_chat_session(loaded_session.id.clone()).await;
                                    let _ = chat_service_guard.set_active_chat(loaded_session.id.clone());
                                    if let Ok(chat) = chat_service_guard.get_active_chat_mut() {
                                        for msg in &ctx.messages {
                                            let _ = chat.add_message(msg.role().clone(), msg.content());
                                        }
                                    }

                                    for msg in &ctx.messages {
                                        let msg_type = match msg.role() {
                                            crate::domain::message::MessageRole::User => ChatMessageType::User,
                                            crate::domain::message::MessageRole::Assistant => ChatMessageType::AI,
                                            crate::domain::message::MessageRole::System => ChatMessageType::System,
                                            crate::domain::message::MessageRole::Tool => ChatMessageType::System,
                                        };
                                        self.chat_area.push_message(msg_type, msg.content().to_string());
                                    }
                                    // P1: Sync context tokens to status bar immediately on load
                                    self.status_bar.context_tokens = manager.active_token_count() as u32;
                                }
                            }
                            // P2: Restore model and provider from loaded session
                            let provider = loaded_session.model_provider.parse::<ModelProvider>()
                                .unwrap_or(ModelProvider::Ollama);
                            self.apply_model_change(provider, model_name).await;
                        }
                        Err(_) => self.create_new_session().await,
                    }
                }
                _ => self.create_new_session().await,
            }
        }
    }

    pub async fn run(mut self) -> io::Result<()> {
        let mut reader = crossterm::event::EventStream::new();
        let mut tick_interval = tokio::time::interval(std::time::Duration::from_millis(100));

        // Initialize first session
        self.initialize_session().await;

        // Load master prompt
        let master_prompt = Self::load_master_prompt();
        {
            let mut guard = self.chat_service.lock().await;
            guard.set_master_prompt(master_prompt);
            
            // Trigger async fetch of REAL metadata (single source of truth for context limit)
            let chat_service_fetch = Arc::clone(&self.chat_service);
            let event_sender_fetch = self.event_sender.clone();
            tokio::spawn(async move {
                let guard = chat_service_fetch.lock().await;
                if let Ok(models) = guard.list_models_detailed().await {
                    let _ = event_sender_fetch.send(AppEvent::ModelsLoaded(models)).await;
                }
            });
        }

        // Sync user profile from workspace into ChatService system prompt
        if let Some(ref mut manager) = self.session_manager {
            let workspace = manager.workspace().to_string();
            if manager.user_profile.is_none() {
                manager.user_profile = Some(crate::domain::user_profile::UserProfile::new(&workspace));
            }
            if let Some(ref profile) = manager.user_profile {
                let profile_ctx = profile.to_context_summary();
                let mut guard = self.chat_service.lock().await;
                guard.set_user_profile_ctx(profile_ctx);
            }
        }

        let chat_service_clone = Arc::clone(&self.chat_service);
        let event_sender_clone = self.event_sender.clone();
        tokio::spawn(async move {
            let guard = chat_service_clone.lock().await;
            let models = guard.get_available_models().await;
            let _ = event_sender_clone
                .send(AppEvent::LlmResponseChunk(format!(
                    "LOADED_MODELS:{}",
                    models.join(",")
                )))
                .await;
        });

        loop {
            self.render()?;

            tokio::select! {
                biased;
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("SIGINT received — graceful shutdown");
                    break;
                }
                _ = tick_interval.tick() => {
                    if self.handle_event(AppEvent::Tick).await? { break; }
                }
                event = self.event_receiver.recv() => {
                    if let Some(event) = event {
                        if self.handle_event(event).await? { break; }
                    }
                }
                crossterm_event = reader.next().fuse() => {
                    match crossterm_event {
                        Some(Ok(event::Event::Key(key_event))) => {
                            if self.handle_event(AppEvent::Input(key_event)).await? { break; }
                        },
                        Some(Ok(event::Event::Paste(text))) => {
                            if self.handle_event(AppEvent::Paste(text)).await? { break; }
                        },
                        Some(Ok(event::Event::Mouse(mouse_event))) => {
                            if self.handle_event(AppEvent::Mouse(mouse_event)).await? { break; }
                        },
                        _ => {}
                    }
                }
            }
        }
        self.shutdown().await?;
        self.terminal_manager.shutdown()
    }

    fn render(&mut self) -> io::Result<()> {
        let current_view = self.current_view.clone();
        let input_area = &mut self.input_area;
        let chat_area = &mut self.chat_area;
        let header = &self.header;
        let status_bar = &self.status_bar;
        let thinking_bar = &mut self.thinking_bar;

        self.terminal_manager.terminal_mut().draw(|f| {
            let chat_width = f.area().width;
            match current_view {
                View::Normal | View::Settings => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                    // Render agent pipeline status if active
                    if self.agent_status.is_active {
                        let area = ratatui::layout::Rect {
                            x: 0,
                            y: f.area().height - 4,
                            width: f.area().width,
                            height: 1,
                        };
                        self.agent_status.render(f, area);
                    }
                }
                View::Help => {
                    LayoutManager::render_help_screen(f, Self::get_help_text());
                }
                View::WithPopup(popup_type) => {
                    if popup_type == "model_picker" {
                        LayoutManager::render_main_ui(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            chat_width,
                        );
                        self.model_picker.render(f, f.area());
                    } else if popup_type == "action_menu" {
                        LayoutManager::render_main_ui(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            chat_width,
                        );
                        self.action_menu
                            .render(f, f.area(), &self.global_config.ui.icons);
                    } else if popup_type == "search" {
                        LayoutManager::render_main_ui(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            chat_width,
                        );
                    } else if popup_type == "explanation" {
                        LayoutManager::render_secondary_view(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            " AI Explanation (Parallel) ",
                            &self.explanation_buffer,
                        );
                    } else if popup_type == "sessions" {
                        LayoutManager::render_main_ui(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            chat_width,
                        );
                        self.session_picker
                            .render(f, f.area(), &self.status_bar.theme);
                    } else {
                        LayoutManager::render_secondary_view(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            "Info",
                            &popup_type,
                        );
                    }
                }
                View::Secondary(title, content) => {
                    LayoutManager::render_secondary_view(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        &title,
                        &content,
                    );
                }
                View::SessionList => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                    self.session_picker
                        .render(f, f.area(), &self.status_bar.theme);
                }
                View::Shell(content) => {
                    LayoutManager::render_secondary_view(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        " Interactive Shell Output (ESC to close) ",
                        &content,
                    );
                }
                View::Watch => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                }
                View::ConfirmAction(tool_name) => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                    LayoutManager::render_confirmation_popup(f, self.pending_tool_input.as_ref(), &tool_name, f.area());
                }
                View::PermissionPrompt => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                    if let Some(ref perm_bar) = self.permission_bar {
                        let bar_height = PermissionBar::desired_height();
                        let area = Rect {
                            x: 1,
                            y: f.area().height.saturating_sub(bar_height + 2),
                            width: f.area().width.saturating_sub(2),
                            height: bar_height,
                        };
                        perm_bar.render(f, area);
                    }
                }
                View::ShortcutEditor => {
                    LayoutManager::render_main_ui(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        chat_width,
                    );
                    let mode = self.shortcut_picker.current_mode;
                    let bindings = input_area.shortcut_engine.all_bindings_for_mode(mode);
                    self.shortcut_picker.render(f, f.area(), &self.status_bar.theme, &self.status_bar.icons, &bindings);
                }
            }
        })?;
        Ok(())
    }

    fn handle_event(
        &mut self,
        event: AppEvent,
    ) -> Pin<Box<dyn Future<Output = io::Result<bool>> + Send + '_>> {
        Box::pin(async move {
            let mut should_quit = false;

            match event {
                AppEvent::StopSignal => {
                    if let Some(token) = self.active_cancel_token.take() {
                        token.cancel();
                        self.header.data.status = CallStatus::Idle;
                        self.thinking_bar.end_request();
                        self.thinking_bar.end_tool();
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            "Request cancelled by user".to_string(),
                        );
                    }
                    return Ok(false);
                }
                AppEvent::ParallelActionUpdate(chunk) => {
                    self.explanation_buffer.push_str(&chunk);
                    return Ok(false);
                }
                AppEvent::ParallelActionEnd => {
                    self.is_waiting_explanation = false;
                    return Ok(false);
                }
                AppEvent::ParallelActionRequest { command, context } => {
                    if command == "/explain" || command == "/review" {
                        self.explanation_buffer.clear();
                        self.current_view = View::WithPopup("explanation".to_string());
                        self.is_waiting_explanation = true;

                        let chat_service_clone = Arc::clone(&self.chat_service);
                        let event_sender_clone = self.event_sender.clone();
                        let prompt = if command == "/explain" {
                            format!(
                                "Explain the following code or text concisely:\n\n```\n{}\n```",
                                context
                            )
                        } else {
                            format!(
                                "Review this code for bugs, performance issues or improvements:\n\n```\n{}\n```",
                                context
                            )
                        };

                        tokio::spawn(async move {
                            let mut guard = chat_service_clone.lock().await;
                            if let Ok(mut stream) = guard.send_message_stream(prompt, crate::domain::message::MessageRole::User).await {
                                while let Some(chunk_res) = stream.next().await {
                                    if let Ok(chunk) = chunk_res {
                                        let _ = event_sender_clone
                                            .send(AppEvent::ParallelActionUpdate(chunk))
                                            .await;
                                    }
                                }
                                let _ = event_sender_clone.send(AppEvent::ParallelActionEnd).await;
                            }
                        });
                    }
                    return Ok(false);
                }
                AppEvent::Paste(text) => {
                    self.input_area.handle_paste(text);
                    return Ok(false);
                }
                AppEvent::OpenModelPicker => {
                    let chat_service = Arc::clone(&self.chat_service);
                    let event_sender = self.event_sender.clone();
                    
                    tokio::spawn(async move {
                        let guard = chat_service.lock().await;
                        match guard.list_models_detailed().await {
                            Ok(models) => {
                                let _ = event_sender.send(AppEvent::ModelsLoaded(models)).await;
                            }
                            Err(e) => {
                                let _ = event_sender.send(AppEvent::Error(format!("Failed to load models: {}", e))).await;
                            }
                        }
                    });

                    self.current_view = View::WithPopup("model_picker".to_string());
                    return Ok(false);
                }
                AppEvent::OpenSessions => {
                    self.open_sessions_popup().await;
                    return Ok(false);
                }
                AppEvent::NewSession => {
                    self.create_new_session().await;
                    return Ok(false);
                }
                AppEvent::DeleteSession => {
                                self.delete_selected_session().await;
                    return Ok(false);
                }
                AppEvent::Quit => {
                    return Ok(true);
                }
                AppEvent::ShowHelp => {
                    self.current_view = View::Help;
                    return Ok(false);
                }
                AppEvent::ClearChat => {
                    self.chat_area.clear();
                    self.clear_active_session().await;
                    return Ok(false);
                }
                AppEvent::LspContext { command: _, args } => {
                    let arg_str = args.clone();
                    if !arg_str.is_empty() {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("[LSP Context {}]: {}", arg_str, "Feature in development - LSP integration coming soon"),
                        );
                    } else {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            "[LSP Context] Feature in development - will show diagnostics, references, and completions from your LSP server".to_string(),
                        );
                    }
                    return Ok(false);
                }
                AppEvent::GitContext { command: _, args: _ } => {
                    let git_branch = SystemInfo::get_git_branch().unwrap_or_else(|| "no-repo".to_string());
                    let git_status = SystemInfo::get_git_status().unwrap_or_else(|_| "unknown".to_string());
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("[Git Context]
Branch: {}
Status: {}", git_branch, git_status),
                    );
                    return Ok(false);
                }
                AppEvent::DebugContext { command: _, args } => {
                    let arg_str = args;
                    if let Some(ref tool_output) = self.pending_tool_input {
                        self.current_view = View::Secondary(
                            "Debugging Context".to_string(),
                            format!("Last Tool Output: {}

Debug Args: {}", tool_output, arg_str),
                        );
                    } else {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("[Debug Context]: {} - No recent tool output to inspect", arg_str),
                        );
                    }
                    return Ok(false);
                }
                AppEvent::OpenSearch => {
                    self.chat_area.search_query = None;
                    self.input_area.search_buffer = Some(String::new());
                    self.current_view = View::WithPopup("search".to_string());
                    return Ok(false);
                }
                AppEvent::OpenActionMenu => {
                    if self.chat_area.cursor_y.is_some() {
                        self.current_view = View::WithPopup("action_menu".to_string());
                    }
                    return Ok(false);
                }
                AppEvent::OpenShortcutEditor => {
                    self.shortcut_picker.switch_mode(ShortcutMode::Normal);
                    self.current_view = View::ShortcutEditor;
                    return Ok(false);
                }
                AppEvent::ShortcutRebound { mode, action, binding } => {
                    if let Err(e) = self.input_area.shortcut_engine.rebind(mode, action, binding.clone()) {
                        self.shortcut_picker.error_message = Some(e.to_string());
                    } else {
                        self.global_config.shortcuts = self.input_area.shortcut_engine.config().clone();
                        let _ = self.config_repo.save(&self.global_config);
                        self.shortcut_picker.error_message = None;
                    }
                    return Ok(false);
                }
                AppEvent::EditorEvent(ref event) => {
                    // Auto-enter Watch mode on successful handshake
                    if matches!(event, crate::domain::editor::EditorEvent::Handshake { .. }) {
                        if self.current_view != View::Watch {
                            tracing::info!("Auto-entering Watch mode from handshake");
                            self.input_area.set_input_mode(TuiMode::Watch);
                            self.current_view = View::Watch;
                            self.header.data.nvim_connected = true;
                            return Ok(false);
                        }
                    }
                    self.header.data.nvim_connected = true;
                    return Ok(false);
                }
                AppEvent::StartWatchMode => {
                    tracing::info!("Entering Watch mode");
                    self.input_area.set_input_mode(TuiMode::Watch);
                    self.current_view = View::Watch;
                    return Ok(false);
                }
                AppEvent::StopWatchMode => {
                    self.header.data.nvim_connected = false;
                    self.input_area.set_input_mode(TuiMode::Normal);
                    self.current_view = View::Normal;
                    return Ok(false);
                }
                AppEvent::Input(key) => {
                    if self.header.data.status == CallStatus::Active
                        && key.code == event::KeyCode::Esc
                    {
                        return self.handle_event(AppEvent::StopSignal).await;
                    }

                    if matches!(self.current_view, View::SessionList) {
                        match key.code {
                            event::KeyCode::Down | event::KeyCode::Char('j') => {
                                self.session_picker.next();
                                return Ok(false);
                            }
                            event::KeyCode::Up | event::KeyCode::Char('k') => {
                                self.session_picker.prev();
                                return Ok(false);
                            }
                            event::KeyCode::Enter => {
                                self.switch_to_selected_session().await;
                                return Ok(false);
                            }
                            event::KeyCode::Char('n') => {
                                self.create_new_session().await;
                                return Ok(false);
                            }
                            event::KeyCode::Char('d') => {
                                self.delete_selected_session().await;
                                return Ok(false);
                            }
                            event::KeyCode::Esc => {
                                self.current_view = View::Normal;
                                return Ok(false);
                            }
                            _ => {}
                        }
                    }

                    if let View::WithPopup(ref popup) = self.current_view {
                        if popup == "sessions" && key.modifiers == event::KeyModifiers::NONE {
                            match key.code {
                                event::KeyCode::Down | event::KeyCode::Char('j') => {
                                    self.session_picker.next();
                                    return Ok(false);
                                }
                                event::KeyCode::Up | event::KeyCode::Char('k') => {
                                    self.session_picker.prev();
                                    return Ok(false);
                                }
                                event::KeyCode::Enter => {
                                    self.switch_to_selected_session().await;
                                    return Ok(false);
                                }
                                event::KeyCode::Char('n') => {
                                    self.create_new_session().await;
                                    return Ok(false);
                                }
                                event::KeyCode::Char('d') => {
                                self.delete_selected_session().await;
                                    return Ok(false);
                                }
                                event::KeyCode::Esc => {
                                    self.current_view = View::Normal;
                                    return Ok(false);
                                }
                                _ => {}
                            }
                            return Ok(false);
                        }
                    }

                    if let View::WithPopup(ref popup) = self.current_view {
                        if popup == "search" {
                            match key.code {
                                event::KeyCode::Enter | event::KeyCode::Esc => {
                                    self.current_view = View::Normal;
                                    self.input_area.search_buffer = None;
                                    return Ok(false);
                                }
                                event::KeyCode::Char(c) => {
                                    let mut query =
                                        self.chat_area.search_query.clone().unwrap_or_default();
                                    query.push(c);
                                    self.chat_area.set_search_query(Some(query.clone()));
                                    self.input_area.search_buffer = Some(query);
                                    return Ok(false);
                                }
                                event::KeyCode::Backspace => {
                                    if let Some(mut query) = self.chat_area.search_query.clone() {
                                        query.pop();
                                        let new_q =
                                            if query.is_empty() { None } else { Some(query) };
                                        self.chat_area.set_search_query(new_q.clone());
                                        self.input_area.search_buffer = new_q;
                                    }
                                    return Ok(false);
                                }
                                _ => {}
                            }
                        }
                    }

                    if let View::WithPopup(ref popup) = self.current_view {
                        if popup == "action_menu" && key.modifiers == event::KeyModifiers::NONE {
                            match key.code {
                                event::KeyCode::Enter => {
                                    if let Some(item) = self.action_menu.get_selected() {
                                        let cmd = item.command.clone();
                                        let context = self.chat_area.get_selected_text();
                                        self.current_view = View::Normal;
                                        if cmd == "/copy" {
                                            let _ = clipboard_copy(&context);
                                            self.chat_area.exit_visual_mode();
                                            self.input_area.set_input_mode(TuiMode::Normal);
                                        } else {
                                            return self
                                                .handle_event(AppEvent::ParallelActionRequest {
                                                    command: cmd,
                                                    context,
                                                })
                                                .await;
                                        }
                                    }
                                    return Ok(false);
                                }
                                event::KeyCode::Esc => {
                                    self.current_view = View::Normal;
                                    return Ok(false);
                                }
                                event::KeyCode::Char('j') | event::KeyCode::Down => {
                                    self.action_menu.next();
                                    return Ok(false);
                                }
                                event::KeyCode::Char('k') | event::KeyCode::Up => {
                                    self.action_menu.prev();
                                    return Ok(false);
                                }
                                _ => {}
                            }
                        }
                    }

                    if self.input_area.input_mode() == TuiMode::Visual {
                        if self.chat_area.cursor_y.is_none() {
                            self.chat_area.enter_visual_mode();
                        }
                        let smode = ShortcutMode::Visual;
                        if let Some(action) = self.input_area.shortcut_engine.resolve(&key, smode) {
                            use crate::domain::shortcut::ShortcutAction;
                            match action {
                                ShortcutAction::EnterNormal => {
                                    self.chat_area.exit_visual_mode();
                                    self.input_area.set_input_mode(TuiMode::Normal);
                                    return Ok(false);
                                }
                                ShortcutAction::OpenSearch => {
                                    self.chat_area.search_query = None;
                                    self.input_area.search_buffer = Some(String::new());
                                    self.current_view = View::WithPopup("search".to_string());
                                    return Ok(false);
                                }
                                ShortcutAction::OpenActionMenu => {
                                    if self.chat_area.cursor_y.is_some() {
                                        self.current_view = View::WithPopup("action_menu".to_string());
                                    }
                                    return Ok(false);
                                }
                                ShortcutAction::CursorUp => {
                                    self.chat_area.move_cursor_up();
                                    return Ok(false);
                                }
                                ShortcutAction::CursorDown => {
                                    self.chat_area.move_cursor_down(self.chat_area.total_items);
                                    return Ok(false);
                                }
                                ShortcutAction::StartSelection => {
                                    self.chat_area.selection_start = self.chat_area.cursor_y;
                                    return Ok(false);
                                }
                                ShortcutAction::CopySelection => {
                                    let text = self.chat_area.get_selected_text();
                                    let _ = clipboard_copy(&text);
                                    self.chat_area.exit_visual_mode();
                                    self.input_area.set_input_mode(TuiMode::Normal);
                                    return Ok(false);
                                }
                                ShortcutAction::JumpNextMatch => {
                                    self.chat_area.jump_to_next_match();
                                    return Ok(false);
                                }
                                ShortcutAction::JumpPrevMatch => {
                                    self.chat_area.jump_to_prev_match();
                                    return Ok(false);
                                }
                                _ => {}
                            }
                        }
                    }

                    if self.input_area.input_mode() == TuiMode::Normal && key.modifiers == event::KeyModifiers::NONE && self.current_view == View::Normal {
                        match key.code {
                            event::KeyCode::Char('j') | event::KeyCode::Down => {
                                self.chat_area.scroll_down();
                                return Ok(false);
                            }
                            event::KeyCode::Char('k') | event::KeyCode::Up => {
                                self.chat_area.scroll_up();
                                return Ok(false);
                            }
                            event::KeyCode::Char('G') => {
                                self.chat_area.scroll_to_bottom();
                                return Ok(false);
                            }
                            event::KeyCode::Char('g') => {
                                self.chat_area.scroll_to_top();
                                return Ok(false);
                            }
                            event::KeyCode::PageUp => {
                                self.chat_area.half_page_up();
                                return Ok(false);
                            }
                            event::KeyCode::PageDown => {
                                self.chat_area.half_page_down();
                                return Ok(false);
                            }
                            _ => {}
                        }
                    }

                    if self.current_view == View::WithPopup("model_picker".to_string()) && key.modifiers == event::KeyModifiers::NONE {
                        match key.code {
                            event::KeyCode::Tab
                            | event::KeyCode::Char('l')
                            | event::KeyCode::Right
                            | event::KeyCode::Char('h')
                            | event::KeyCode::Left => {
                                self.model_picker.is_selecting_model =
                                    !self.model_picker.is_selecting_model;
                                return Ok(false);
                            }
                            event::KeyCode::Down | event::KeyCode::Char('j') => {
                                if self.model_picker.is_selecting_model {
                                    self.model_picker.next_model();
                                } else {
                                    self.model_picker.next_provider();
                                }
                                return Ok(false);
                            }
                            event::KeyCode::Up | event::KeyCode::Char('k') => {
                                if self.model_picker.is_selecting_model {
                                    self.model_picker.prev_model();
                                } else {
                                    self.model_picker.prev_provider();
                                }
                                return Ok(false);
                            }
                            event::KeyCode::Enter => {
                                if let Some((provider, model_name)) =
                                    self.model_picker.get_selected()
                                {
                                    self.apply_model_change(provider, model_name).await;
                                    self.current_view = View::Normal;
                                }
                                return Ok(false);
                            }
                            event::KeyCode::Esc => {
                                self.current_view = View::Normal;
                                return Ok(false);
                            }
                            _ => {}
                        }
                    }

                    if let View::Shell(ref content) = self.current_view {
                        if key.code == event::KeyCode::Enter {
                            let content_to_send = content.clone();
                            self.current_view = View::Normal;
                            return self.handle_event(AppEvent::SendMessage(format!("[USER_APPROVED_STDOUT] {}", content_to_send))).await;
                        }
                    }

                    if self.current_view == View::ShortcutEditor {
                        use crate::ui::components::shortcut_picker::PickerState;
                        match self.shortcut_picker.state {
                            PickerState::Browsing => {
                                match key.code {
                                    event::KeyCode::Char('j') | event::KeyCode::Down => {
                                        self.shortcut_picker.next_item();
                                        return Ok(false);
                                    }
                                    event::KeyCode::Char('k') | event::KeyCode::Up => {
                                        self.shortcut_picker.prev_item();
                                        return Ok(false);
                                    }
                                    event::KeyCode::Tab => {
                                        self.shortcut_picker.next_mode();
                                        return Ok(false);
                                    }
                                    event::KeyCode::Enter => {
                                        self.shortcut_picker.start_capture();
                                        return Ok(false);
                                    }
                                    event::KeyCode::Esc => {
                                        self.current_view = View::Normal;
                                        return Ok(false);
                                    }
                                    _ => {}
                                }
                                return Ok(false);
                            }
                            PickerState::Capturing { mode, action_idx } => {
                                use crate::ui::components::shortcut_picker::CaptureResult;
                                match self.shortcut_picker.handle_key_in_capture(key) {
                                    CaptureResult::Captured => {
                                        if let Some((mode, action, binding)) = self.shortcut_picker.capture_result.take() {
                                            if let Err(e) = self.input_area.shortcut_engine.rebind(mode, action, binding.clone()) {
                                                self.shortcut_picker.error_message = Some(e.to_string());
                                            } else {
                                                self.global_config.shortcuts = self.input_area.shortcut_engine.config().clone();
                                                let _ = self.config_repo.save(&self.global_config);
                                                self.shortcut_picker.error_message = None;
                                            }
                                        }
                                    }
                                    CaptureResult::Cancelled => {}
                                }
                                return Ok(false);
                            }
                        }
                    }

                    if let CallStatus::Error(ref err_msg) = self.header.data.status {
                        if key.code == event::KeyCode::Char('d') {
                            self.current_view = View::Secondary(
                                "Debugging Failed Call".to_string(),
                                err_msg.clone(),
                            );
                            return Ok(false);
                        }
                        if key.code == event::KeyCode::Esc {
                            self.header.data.status = CallStatus::Idle;
                            self.thinking_bar.is_active = false;
                            return Ok(false);
                        }
                    }

                    if let View::Secondary(_, _) = self.current_view {
                        if key.code == event::KeyCode::Esc || key.code == event::KeyCode::Enter {
                            self.current_view = View::Normal;
                            return Ok(false);
                        }
                    }

                    if self.current_view != View::PermissionPrompt {
                        if let Some(app_event) = self.input_area.on_key(key) {
                            return self.handle_event(app_event).await;
                        }
                    } else {
                        let result = EventHandler::handle_key_event(
                            key,
                            &mut self.input_area,
                            &mut self.current_view,
                        );
                        should_quit = result.should_quit;
                        if let Some(response) = result.permission {
                            if let Some(tx) = self.pending_permission_tx.take() {
                                if response.remember && response.allowed {
                                    if let Some(ref bar) = self.permission_bar {
                                        let mut perms = self.tool_permissions.lock().await;
                                        perms.allow_always(&bar.tool_name);
                                    }
                                }
                                if response.remember && !response.allowed {
                                    if let Some(ref bar) = self.permission_bar {
                                        let mut perms = self.tool_permissions.lock().await;
                                        perms.deny_always(&bar.tool_name);
                                    }
                                }
                                self.permission_bar = None;
                                let _ = tx.send(response);
                            }
                        }
                    }
                }
                AppEvent::SendMessage(text) => {
                    self.thinking_bar.tool_active = false;
                    
                    // Direct Command Handling from messages
                    if text == "/clear" || text == "/c" {
                        self.chat_area.clear();
                        self.clear_active_session().await;
                        return Ok(false);
                    }

                    // /plan command: structured planning + execution
                    if let Some(goal) = text.strip_prefix("/plan ") {
                        let goal = goal.to_string();
                        if goal.trim().is_empty() {
                            self.chat_area.push_message(ChatMessageType::System, "Usage: /plan <goal> — Generate a structured execution plan.".to_string());
                            return Ok(false);
                        }
                        let chat_service_clone = Arc::clone(&self.chat_service);
                        let event_sender_clone = self.event_sender.clone();
                        tokio::spawn(async move {
                            let mut guard = chat_service_clone.lock().await;
                            match guard.plan(&goal).await {
                                Ok(plan) => {
                                    let markdown = plan.to_markdown();
                                    let _ = event_sender_clone.send(AppEvent::SendMessage(
                                        format!("[PLAN] {}", markdown)
                                    )).await;
                                    guard.set_plan(plan.clone());
                                    match guard.execute_plan().await {
                                        Ok(results) => {
                                            let mut combined = String::new();
                                            for (step_id, result) in results {
                                                combined.push_str(&format!("**{}**: {}

", step_id, result));
                                            }
                                            let _ = event_sender_clone.send(AppEvent::SendMessage(
                                                format!("[TOOL_OUTPUT] Plan execution results:

{}", combined)
                                            )).await;
                                        }
                                        Err(e) => {
                                            let _ = event_sender_clone.send(AppEvent::SendMessage(
                                                format!("[TOOL_ERROR] Plan execution failed: {}", e)
                                            )).await;
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = event_sender_clone.send(AppEvent::SendMessage(
                                        format!("[TOOL_ERROR] Planning failed: {}", e)
                                    )).await;
                                }
                            }
                        });
                        return Ok(false);
                    }
                    
                    // /agent commands
                    if text == "/agent list" {
                        let chat_service_clone = Arc::clone(&self.chat_service);
                        let event_sender_clone = self.event_sender.clone();
                        tokio::spawn(async move {
                            let guard = chat_service_clone.lock().await;
                            let agents = guard.list_agents();
                            let mut msg = String::from("[AGENT_LIST]
");
                            for a in &agents {
                                let tool_str = a.tools.join(", ");
                                msg.push_str(&format!("- **{}** ({}) — tools: [{}]
", a.id, a.description, tool_str));
                            }
                            if agents.is_empty() {
                                msg.push_str("No agents configured. Create .md files in ~/.config/lazyllm/agent/agents/");
                            }
                            let _ = event_sender_clone.send(AppEvent::SendMessage(msg)).await;
                        });
                        return Ok(false);
                    }
                    if let Some(agent_name) = text.strip_prefix("/agent ") {
                        let agent_name = agent_name.trim().to_string();
                        if agent_name == "reset" || agent_name == "default" {
                            {
                                let mut guard = self.chat_service.lock().await;
                                guard.clear_active_agent();
                            }
                            let _ = self.event_sender.send(AppEvent::AgentChanged(None)).await;
                            self.chat_area.push_message(ChatMessageType::System, "[AGENT] Reset to default orchestrator".to_string());
                            return Ok(false);
                        }
                        if agent_name == "info" {
                            let guard = self.chat_service.lock().await;
                            let msg = if let Some(agent) = guard.active_agent() {
                                let tools_str = agent.tools.join(", ");
                                format!("[AGENT_INFO] Active: **{}** ({})
Tools: [{}]
Timeout multiplier: {}x
Auto-approve: {}",
                                    agent.name, agent.description, tools_str,
                                    agent.timeout_multiplier, agent.auto_approve)
                            } else {
                                "[AGENT_INFO] No active agent (default orchestrator)".to_string()
                            };
                            let _ = self.event_sender.send(AppEvent::SendMessage(msg)).await;
                            return Ok(false);
                        }
                        // /agent <name> — activate an agent
                        {
                            let mut guard = self.chat_service.lock().await;
                            match guard.set_active_agent(&agent_name) {
                                Ok(()) => {
                                    let agent = guard.active_agent().unwrap();
                                    let tools_str = agent.tools.join(", ");
                                    self.chat_area.push_message(ChatMessageType::System,
                                        format!("[AGENT] Activated: **{}** ({})
Tools: [{}]
Auto-approve: {}",
                                            agent.name, agent.description, tools_str, agent.auto_approve));
                                    let _ = self.event_sender.send(AppEvent::AgentChanged(
                                        Some(agent.name.clone())
                                    )).await;
                                }
                                Err(e) => {
                                    self.chat_area.push_message(ChatMessageType::System,
                                        format!("[AGENT] Error: {}
Use /agent list to see available agents", e));
                                }
                            }
                        }
                        return Ok(false);
                    }
                    if text == "/profile" {
                        // Show user profile for current workspace (learned from conversations)
                        let profile_info = if let Some(ref manager) = self.session_manager {
                            if let Some(ref profile) = manager.user_profile {
                                profile.to_context_summary()
                            } else {
                                "[No profile data yet. Chat more to build it.]".to_string()
                            }
                        } else {
                            "[Session storage not available]".to_string()
                        };
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("## User Profile (this workspace)
{}", profile_info),
                        );
                        return Ok(false);
                    }
                    if let Some(model_name) = text.strip_prefix("/model ") {
                        let provider = self.global_config.default_provider.parse::<ModelProvider>().unwrap_or(ModelProvider::Ollama);
                        self.apply_model_change(provider, model_name.trim().to_string()).await;
                        return Ok(false);
                    }

                    if text.is_empty() {
                        self.chat_area.push_message(ChatMessageType::System, format!("{} Empty message — nothing to send", ICON_INFO));
                        return Ok(false);
                    }

                    let msg = PrefixedMessage::parse(&text);
                    let (role, display_type, clean_text, should_trigger_llm, visual_indicator) = match &msg {
                        PrefixedMessage::Plan(stripped) => {
                            self.last_tool_output = stripped.clone();
                            (crate::domain::message::MessageRole::System, ChatMessageType::System, stripped.clone(), false, Some(format!("{} Plan", ICON_PLAN)))
                        }
                        PrefixedMessage::ToolOutput(stripped) => {
                            self.last_tool_output = stripped.clone();
                            if stripped == &self.last_tool_call_hash {
                                self.repetition_count += 1;
                            } else {
                                self.last_tool_call_hash = stripped.clone();
                                self.repetition_count = 0;
                            }
                            let tool_name = stripped.split(':').next().unwrap_or("tool");
                            if self.repetition_count >= 2 {
                                (crate::domain::message::MessageRole::System, ChatMessageType::System, "Loop detected — skipping repeated tool output.".to_string(), false, Some(format!("{} Loop Detected", ICON_WARNING)))
                            } else {
                                (crate::domain::message::MessageRole::Tool, ChatMessageType::System, stripped.clone(), true, Some(format!("{} {}", ICON_SUCCESS, tool_name)))
                            }
                        }
                        PrefixedMessage::ToolError(stripped) => {
                            self.last_tool_output = stripped.clone();
                            let error_summary = stripped.lines().next().unwrap_or("Tool Error");
                            (crate::domain::message::MessageRole::Tool, ChatMessageType::System, stripped.clone(), false, Some(format!("{} {}", ICON_WARNING, error_summary)))
                        }
                        PrefixedMessage::UserApprovedStdout(stripped) => {
                            self.last_tool_output = stripped.clone();
                            (crate::domain::message::MessageRole::Tool, ChatMessageType::System, stripped.clone(), true, Some(format!("{} Approved output", ICON_APPROVED)))
                        }
                        PrefixedMessage::Normal(_) => {
                            self.repetition_count = 0;
                            (crate::domain::message::MessageRole::User, ChatMessageType::User, text.clone(), true, None)
                        }
                    };

                    let role_label = match role {
                        crate::domain::message::MessageRole::User => "User",
                        crate::domain::message::MessageRole::System => "System",
                        crate::domain::message::MessageRole::Tool => "Tool",
                        crate::domain::message::MessageRole::Assistant => "Assistant",
                    };
                    info!(
                        "EVENT SendMessage | role={} | trigger_llm={} | preview={}",
                        role_label, should_trigger_llm,
                        text.lines().next().unwrap_or("").chars().take(80).collect::<String>()
                    );

                    if !should_trigger_llm {
                        if let Some(ref mut manager) = self.session_manager {
                            let _ = manager.add_message(role, clean_text.clone());
                            self.status_bar.context_tokens = manager.active_token_count() as u32;
                            self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                            let _ = manager.flush().await;
                            tracing::debug!("CHECKPOINT | tool result persisted");
                        }
                        if let Some(indicator) = visual_indicator {
                            self.chat_area.push_message(display_type, indicator);
                        }
                        self.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
                        self.header.data.status = CallStatus::Idle;
                        self.thinking_bar.end_request();
                        self.thinking_bar.end_tool();
                        return Ok(false);
                    }

                    if let Some(ref mut manager) = self.session_manager {
                        // CRITICAL: Send ONLY the raw content to the AI.
                        // Headers like "Tool Result:" are for humans and confuse the model's logic.
                        let raw_content = if let Some(stripped) = clean_text.strip_prefix("Tool Result") {
                            stripped.splitn(2, ':').nth(1).unwrap_or(stripped).trim().to_string()
                        } else {
                            clean_text.clone()
                        };
                        let before_ctx = manager.active_token_count();
                        let _ = manager.add_message(role.clone(), raw_content.clone());
                        self.status_bar.context_tokens = manager.active_token_count() as u32;
                        self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                        debug!("LINEAR_DEBUG_SEND | add_message | before_ctx={} after_ctx={} max={}", before_ctx, self.status_bar.context_tokens, self.status_bar.max_context_tokens);
                        let _ = manager.flush().await;
                        tracing::debug!("CHECKPOINT | user message persisted | chars={}", raw_content.len());

                        // Auto-compact: if context exceeds 80% threshold, trigger compaction
                        if manager.needs_compaction() {
                            let before = manager.active_token_count();
                            match manager.compact() {
                                Ok(result) => {
                                    tracing::info!(
                                        "AUTO_COMPACT | strategy={} | before={} | after={} | removed={}",
                                        result.strategy_name, result.original_tokens,
                                        result.compacted_tokens, result.messages_removed
                                    );
                                    self.status_bar.context_tokens = manager.active_token_count() as u32;

                                    // Sync compacted messages back to ChatService's Chat
                                    // so build_conversation_messages() uses the compacted history
                                    if let Some(ref ctx) = manager.get_active_context() {
                                        let mut guard = self.chat_service.lock().await;
                                        if let Ok(chat) = guard.get_active_chat_mut() {
                                            chat.clear();
                                            for msg in &ctx.messages {
                                                let _ = chat.add_message(msg.role().clone(), msg.content());
                                            }
                                        }
                                    }

                                    self.chat_area.push_message(
                                        ChatMessageType::System,
                                        format!("{} Context compacted ({}→{} tokens, {} messages trimmed)",
                                            ICON_SUCCESS, result.original_tokens,
                                            result.compacted_tokens, result.messages_removed),
                                    );
                                }
                                Err(e) => {
                                    tracing::warn!("AUTO_COMPACT_FAILED | error={}", e);
                                }
                            }
                        }
                    }

                    // For visual display: Filter out pure tool calls/JSON
                    let is_pure_json = clean_text.trim().starts_with("{") || 
                                     (clean_text.contains("\"name\":") && clean_text.contains("\"input\":"));

                    if is_pure_json && role == crate::domain::message::MessageRole::Assistant {
                         // Hide redundant JSON
                    } else if let Some(indicator) = visual_indicator {
                        let line_count = clean_text.lines().count();
                        if line_count > TOOL_PREVIEW_MAX_LINES {
                            let top: Vec<&str> = clean_text.lines().take(TOOL_PREVIEW_TOP_LINES).collect();
                            let bottom: Vec<&str> = clean_text.lines().rev().take(TOOL_PREVIEW_BOTTOM_LINES).collect::<Vec<_>>().into_iter().rev().collect();
                            let hidden = line_count.saturating_sub(TOOL_PREVIEW_MAX_LINES);
                            self.chat_area.push_message(display_type, format!("{}", indicator));
                            self.chat_area.push_formatted(display_type, format!("{}\n... [{} lines hidden] ...\n{}", top.join("\n"), hidden, bottom.join("\n")), ContentFormat::Terminal);
                        } else {
                            self.chat_area.push_message(display_type, format!("{}", indicator));
                            self.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
                        }
                    } else if role == crate::domain::message::MessageRole::System {
                        self.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
                    } else {
                        self.chat_area.push_message(display_type, clean_text.clone());
                    }
                    self.chat_area.clear_ai_buffer();
                    self.chat_area.enable_auto_scroll();
                    self.header.data.status = CallStatus::Active;
                    self.input_area.set_input_mode(TuiMode::Normal);
                    self.thinking_bar.start_request();


                    let chat_service_clone = Arc::clone(&self.chat_service);
                    let event_sender_clone = self.event_sender.clone();
                    let cancel_token = CancellationToken::new();
                    let task_token = cancel_token.clone();
                    let agent_mode = self.input_area.agent_mode();
                    self.active_cancel_token = Some(cancel_token);
                    self.status_bar.is_streaming = true;
                    debug!("LINEAR_DEBUG_START | is_streaming=true | context_t={}", self.status_bar.context_tokens);

                    let prompt_to_send = clean_text;
                    let role_to_send = role;

                    info!(
                        "STREAM_SPAWN | prompt_chars={} | role={}",
                        prompt_to_send.len(), role_label
                    );

                    tokio::spawn(async move {
                        tokio::select! {
                            _ = task_token.cancelled() => {}
                            _ = async {
                                let mut chat_service_guard = chat_service_clone.lock().await;
                                let result = if agent_mode.is_chat() {
                                    chat_service_guard.run_chat(&prompt_to_send, event_sender_clone.clone()).await
                                } else {
                                    chat_service_guard.run_agent_loop(&prompt_to_send, event_sender_clone.clone(), agent_mode).await
                                };
                                match result {
                                    Ok(_result) => {
                                        // Completed — events already sent via event_sender
                                    }
                                    Err(e) => {
                                        debug!("AGENT_LOOP_ERR | error={}", e);
                                        let _ = event_sender_clone.send(AppEvent::Error(format!("LLM Service Error: {}", e))).await;
                                    }
                                }
                            } => {}
                        }
                    });
                }

                AppEvent::LlmResponseChunk(chunk) => {
                    if chunk.starts_with("LOADED_MODELS:") {
                        let models_str = chunk.replace("LOADED_MODELS:", "");
                        let models: Vec<crate::application::ports::llm_provider::ModelInfo> =
                            models_str.split(',')
                                .map(|s| crate::application::ports::llm_provider::ModelInfo {
                                    name: s.to_string(),
                                    context_length: Some(8192),
                                })
                                .collect();                        
                        self.input_area.available_models = models.iter().map(|m| m.name.clone()).collect();
                        self.model_picker.set_models(ModelProvider::Ollama, models);
                        self.model_picker.set_models(
                            ModelProvider::Gemini,
                            vec![
                                crate::application::ports::llm_provider::ModelInfo {
                                    name: "gemini-1.5-flash".to_string(),
                                    context_length: Some(1048576),
                                },
                                crate::application::ports::llm_provider::ModelInfo {
                                    name: "gemini-1.5-pro".to_string(),
                                    context_length: Some(1048576),
                                },
                            ],
                        );
                        self.model_picker.set_models(
                            ModelProvider::OpenAI,
                            vec![
                                crate::application::ports::llm_provider::ModelInfo {
                                    name: "gpt-4o".to_string(),
                                    context_length: Some(128000),
                                },
                                crate::application::ports::llm_provider::ModelInfo {
                                    name: "gpt-4-turbo".to_string(),
                                    context_length: Some(128000),
                                },
                            ],
                        );
                    } else {
                        let (chunk_input, chunk_output) = self.chat_area.append_to_ai_buffer(&chunk);
                        // Accumulate streaming chars for live context estimation
                        let cleaned_len: usize = chunk.len();
                        self.thinking_bar.record_chunk(chunk.len(), cleaned_len);
                        // Accumulate partial metrics from streaming chunks
                        if chunk_input > 0 || chunk_output > 0 {
                            self.status_bar.input_tokens += chunk_input as u32;
                            self.status_bar.output_tokens += chunk_output as u32;
                            debug!("LINEAR_DEBUG_CHUNK_METRICS | input+={} output+={} | total_in={} total_out={}", chunk_input, chunk_output, self.status_bar.input_tokens, self.status_bar.output_tokens);
                        }
                        self.status_bar.streaming_chars += cleaned_len as u32;
                        debug!("LINEAR_DEBUG_CHUNK | chunk_chars={} stream_chars={} context={}", cleaned_len, self.status_bar.streaming_chars, self.status_bar.context_tokens);
                    }
                }
                AppEvent::LlmResponseEnd {
                    input_tokens,
                    output_tokens,
                } => {
                    self.status_bar.is_streaming = false;
                    self.status_bar.streaming_chars = 0;
                    let ai_content = self.chat_area.ai_buffer_content();

                    let before_len = ai_content.len();
                    let clean_content = crate::ui::preprocess_llm_output(&ai_content);
                    let after_len = clean_content.len();
                    debug!(
                        "THINK_STRIP | before={}chars | after={}chars",
                        before_len, after_len
                    );

                    info!(
                        "EVENT ResponseEnd | clean_chars={}",
                        after_len
                    );

                    // Add AI message to session manager for persistence
                    if let Some(ref mut manager) = self.session_manager {
                        let _ = manager.add_message(crate::domain::message::MessageRole::Assistant, clean_content.clone());
                        self.status_bar.context_tokens = manager.active_token_count() as u32;
                        self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                        let _ = manager.flush().await;
                        // Trigger smart checkpoint if enough messages accumulated
                        match manager.maybe_checkpoint().await {
                            Ok(true) => tracing::info!("Checkpoint generated for workspace"),
                            _ => {},
                        }
                        tracing::debug!("CHECKPOINT | assistant response persisted | chars={}", clean_content.len());
                    }

                    let display_content = clean_content.clone();

                    self.chat_area
                        .push_message(ChatMessageType::AI, if display_content.is_empty() {
                            "".to_string()
                        } else {
                            display_content
                        });
                    if clean_content.is_empty() {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("{} The model returned an empty response (all tokens consumed by thinking). Try a more specific question.", ICON_INFO)
                        );
                    }
                    self.chat_area.clear_ai_buffer();
                    // Use Ollama metrics if available, fall back to event-provided counts
                    let (chat_input, chat_output) = self.chat_area.last_token_counts();
                    let effective_input = if chat_input > 0 { chat_input as u32 } else { input_tokens };
                    let effective_output = if chat_output > 0 { chat_output as u32 } else { output_tokens };
                    self.status_bar.input_tokens += effective_input;
                    self.status_bar.output_tokens += effective_output;
                    debug!("LINEAR_DEBUG_END_FINAL | effective_in={} effective_out={} total_in={} total_out={} context={} max={}", effective_input, effective_output, self.status_bar.input_tokens, self.status_bar.output_tokens, self.status_bar.context_tokens, self.status_bar.max_context_tokens);
                    
                    // Update cumulative context tokens
                    if let Some(ref manager) = self.session_manager {
                        if let Some(ctx) = manager.get_active_context() {
                            self.status_bar.context_tokens = ctx.token_count as u32;
                            self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                        }
                    }

                    // Check if context is near exhaustion
                    if self.status_bar.context_tokens > 0 && self.status_bar.max_context_tokens > 0 {
                        let used = self.status_bar.context_tokens;
                        let max = self.status_bar.max_context_tokens;
                        if used >= max.saturating_sub(500) {
                            self.thinking_bar.model_state = ModelState::TokenLimit { used: used as u64, max: max as u64 };
                            self.chat_area.push_message(
                                ChatMessageType::System,
                                format!("{} Context limit reached ({}/{})", ICON_WARNING, used, max),
                            );
                        }
                    }

                    self.header.data.status = CallStatus::Idle;
                    self.thinking_bar.end_request();
                    self.active_cancel_token = None;

                    // Tool calls are now handled by AgentLoop - no TUI-level execution
                }
                AppEvent::Mouse(mouse) => match mouse.kind {
                    event::MouseEventKind::ScrollUp => self.chat_area.scroll_up_lines(3),
                    event::MouseEventKind::ScrollDown => self.chat_area.scroll_down_lines(3),
                    _ => {}
                },
                AppEvent::OpenShellPopup(content) => {
                    let final_content = content.unwrap_or_else(|| self.last_tool_output.clone());
                    self.current_view = View::Shell(final_content);
                    return Ok(false);
                }
                AppEvent::ModelsLoaded(models) => {
                    // 1. Update the picker with real info
                    let provider = match self.model_picker.provider_order[self.model_picker.selected_provider_idx] {
                        crate::domain::model::ModelProvider::Ollama => crate::domain::model::ModelProvider::Ollama,
                        crate::domain::model::ModelProvider::Gemini => crate::domain::model::ModelProvider::Gemini,
                        crate::domain::model::ModelProvider::OpenAI => crate::domain::model::ModelProvider::OpenAI,
                    };
                    self.model_picker.set_models(provider, models.clone());

                    // 2. CRITICAL: Sync current model's REAL context limit to UI and Session Manager
                    // SINGLE SOURCE OF TRUTH: use min(provider_claim, user_config) so we never
                    // exceed what the user configured nor blindly trust provider heuristics.
                    let current_model_name = self.header.data.model.clone();
                    let current_base_name = current_model_name.split(':').next().unwrap_or(&current_model_name);
                    let user_limit = &self.global_config.session.max_context_tokens;
                    
                    let found = models.iter().find(|m| {
                        let m_base = m.name.split(':').next().unwrap_or(&m.name);
                        m.name == current_model_name || m_base == current_base_name
                    });
                    
                    match found {
                        Some(info) if info.context_length.is_some() => {
                            let provider_claim = info.context_length.unwrap();
                            let effective_limit = user_limit.resolve(provider_claim);
                            tracing::info!(
                                "CONTEXT_SYNC | model={} | provider_claim={} | user_limit={:?} | effective={}",
                                current_model_name, provider_claim, user_limit, effective_limit
                            );
                            self.status_bar.max_context_tokens = effective_limit as u32;
                            if let Some(ref mut sm) = self.session_manager {
                                sm.set_max_tokens(effective_limit);
                            }
                        }
                        _ => {
                            // Model not in provider list — use config default (or heuristic)
                            let fallback_claim = 32768usize; // safe default
                            let effective = user_limit.resolve(fallback_claim);
                            tracing::info!(
                                "CONTEXT_SYNC_FALLBACK | model={} | user_limit={:?} | fallback_claim={} | effective={}",
                                current_model_name, user_limit, fallback_claim, effective
                            );
                            self.status_bar.max_context_tokens = effective as u32;
                            if let Some(ref mut sm) = self.session_manager {
                                sm.set_max_tokens(effective);
                            }
                        }
                    }
                    return Ok(false);
                }
                AppEvent::ConfirmToolAction { tool_name, input } => {
                    self.pending_tool_input = Some(input);
                    self.current_view = View::ConfirmAction(tool_name);
                    return Ok(false);
                }
                AppEvent::ToolActionConfirmed => {
                    if let Some(tool_input) = self.pending_tool_input.take() {
                        let chat_service_clone = Arc::clone(&self.chat_service);
                        let event_sender_clone = self.event_sender.clone();
                        let tool_name = tool_input.split(':').next().unwrap_or("shell_command").to_string();
                        
                        tokio::spawn(async move {
                            let guard = chat_service_clone.lock().await;
                            let result = guard.execute_tool_by_name(&tool_name, &tool_input).await;
                            let message = match result {
                                Some(r) if r.is_error => format!("[TOOL_ERROR] {}: {}", tool_name, r.output),
                                Some(r) => format!("[TOOL_OUTPUT] {}", r.output),
                                None => format!("[TOOL_ERROR] Tool '{}' not found", tool_name),
                            };
                            let _ = event_sender_clone.send(AppEvent::SendMessage(message)).await;
                        });
                    }
                    self.current_view = View::Normal;
                    return Ok(false);
                }
                AppEvent::RequestToolPermission { tool_name, args_preview, risk_level, response_tx } => {
                    self.permission_bar = Some(PermissionBar::new(tool_name.clone(), args_preview.clone(), risk_level));
                    self.pending_permission_tx = Some(response_tx);
                    self.current_view = View::PermissionPrompt;
                    return Ok(false);
                }
                AppEvent::AgentChanged(agent_name) => {
                    self.header.data.active_agent = agent_name;
                    return Ok(false);
                }
                AppEvent::AgentModeChanged(agent_mode) => {
                    let prev_mode = self.input_area.agent_mode();
                    let prev_type = prev_mode.session_type();
                    let new_type = agent_mode.session_type();
                    self.input_area.set_agent_mode(agent_mode);
                    self.header.data.agent_mode = agent_mode;
                    self.agent_status.agent_mode = agent_mode;

                    // Switch sessions when crossing chat/coding boundary
                    if prev_type != new_type {
                        self.switch_session_for_mode(agent_mode).await;
                    }
                    return Ok(false);
                }
                AppEvent::AgentPipelineStarted { name, steps } => {
                    self.agent_status.set_pipeline(&name, steps.len());
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("[PIPELINE] Started: {} ({} steps)", name, steps.len()),
                    );
                    return Ok(false);
                }
                AppEvent::AgentPipelineStep { step, total, name } => {
                    self.agent_status.update_step(step, &name);
                    return Ok(false);
                }
                AppEvent::AgentPipelineEnded => {
                    self.agent_status.clear();
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("{} Pipeline completed", ICON_SUCCESS),
                    );
                    return Ok(false);
                }
                AppEvent::SetToolActive(active) => {
                    if active {
                        self.thinking_bar.start_tool("tool");
                    } else {
                        self.thinking_bar.end_tool();
                    }
                    return Ok(false);
                }
                AppEvent::ToolError { .. } => {
                    return Ok(false);
                }
                AppEvent::AgentLoopToolResult { tool_name, output, is_error } => {
                    let msg_type = if is_error { ChatMessageType::System } else { ChatMessageType::System };
                    let icon = if is_error { ICON_WARNING } else { ICON_SUCCESS };
                    self.chat_area.push_message(msg_type, format!("{} {}: {}", icon, tool_name, output.chars().take(200).collect::<String>()));
                    return Ok(false);
                }
                AppEvent::Error(e) => {
                    self.status_bar.hint = format!("Error: {}", e);
                    self.header.data.status = CallStatus::Error(e.clone());
                    self.thinking_bar.model_state = ModelState::StreamError { message: e, elapsed: self.thinking_bar.request_start.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0) };
                    self.thinking_bar.end_request();
                    self.thinking_bar.end_tool();
                    self.active_cancel_token = None;
                    return Ok(false);
                }
                AppEvent::Tick => {
                    let tool_timed_out = self.thinking_bar.tick();
                    if tool_timed_out {
                        // Tool timeout: cancel the active LLM request
                        if let Some(token) = self.active_cancel_token.take() {
                            token.cancel();
                            self.header.data.status = CallStatus::Idle;
                            self.chat_area.push_message(
                                ChatMessageType::System,
                                "Tool execution timed out (120s) — request cancelled".to_string(),
                            );
                        }
                    }
                    self.status_bar.pwd = SystemInfo::get_pwd();
                    self.status_bar.git_branch = SystemInfo::get_git_branch().unwrap_or_default();
                    if self.header.data.status == CallStatus::Active {
                        self.header.data.spinner_frame = (self.header.data.spinner_frame + 1) % 10;
                        self.chat_area
                            .set_spinner_frame(self.header.data.spinner_frame);
                    }
                }
            }

            self.update_status_bar();
            Ok(should_quit)
        })
    }

    async fn open_sessions_popup(&mut self) {
        if let Some(ref mut manager) = self.session_manager {
            match manager.list_sessions() .await {
                Ok(sessions) => {
                    self.session_picker.set_sessions(sessions);
                    self.current_view = View::WithPopup("sessions".to_string());
                }
                Err(e) => {
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Failed to load sessions: {}", e),
                    );
                    self.current_view = View::Normal;
                }
            }
        } else {
            self.chat_area.push_message(
                ChatMessageType::System,
                "Session storage not available".to_string(),
            );
        }
    }

    async fn switch_to_selected_session(&mut self) {
        if let Some(session) = self.session_picker.get_selected() {
            let mut model_change: Option<(ModelProvider, String)> = None;
            let mut loaded_session_opt: Option<crate::domain::session::Session> = None;
            if let Some(ref mut manager) = self.session_manager {
                match manager.load_session(&session.id).await {
                    Ok(loaded_session) => {
                        let model_name = loaded_session.model_name.clone();
                        let provider = loaded_session.model_provider.parse::<ModelProvider>()
                            .unwrap_or(ModelProvider::Ollama);
                        model_change = Some((provider, model_name));
                        loaded_session_opt = Some(loaded_session);
                    }
                    Err(e) => {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("Failed to load session: {}", e),
                        );
                        self.current_view = View::Normal;
                        return;
                    }
                }
            }
            if let Some(loaded_session) = loaded_session_opt {
                self.status_bar.session_id = loaded_session.id.clone();
                self.chat_area.clear();
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Switched to session: {}", loaded_session.title),
                );
                if let Some((provider, model_name)) = model_change {
                    self.apply_model_change(provider, model_name).await;
                }
                if let Some(ref mut manager) = self.session_manager {
                    // P1: Sync context_tokens immediately on switch
                    self.status_bar.context_tokens = manager.active_token_count() as u32;
                    self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                    if let Some(ctx) = manager.get_active_context() {
                        let chat_service_clone = Arc::clone(&self.chat_service);
                        let mut chat_service_guard = chat_service_clone.lock().await;

                        let _ = chat_service_guard.create_new_chat_session(loaded_session.id.clone()).await;
                        let _ = chat_service_guard.set_active_chat(loaded_session.id.clone());

                        if let Ok(chat) = chat_service_guard.get_active_chat_mut() {
                            for msg in &ctx.messages {
                                let _ = chat.add_message(msg.role().clone(), msg.content());
                            }
                        }

                        for msg in &ctx.messages {
                            let msg_type = match msg.role() {
                                crate::domain::message::MessageRole::User => ChatMessageType::User,
                                crate::domain::message::MessageRole::Assistant => ChatMessageType::AI,
                                crate::domain::message::MessageRole::System => ChatMessageType::System,
                                crate::domain::message::MessageRole::Tool => ChatMessageType::System,
                            };
                            self.chat_area.push_message(msg_type, msg.content().to_string());
                        }
                    }
                }
            }
        }
        self.current_view = View::Normal;
    }

    async fn create_new_session(&mut self) {
        if let Some(ref mut manager) = self.session_manager {
            let session_id = uuid::Uuid::new_v4().to_string();
            let mode = self.input_area.agent_mode();
            let session_type = mode.session_type();
            let prefix = if mode.is_chat() { "Chat" } else { "Session" };
            let title = format!("{} {}", prefix, chrono::Local::now().format("%m-%d %H:%M"));
            let model = self.header.data.model.clone();
            let provider = {
                let guard = self.chat_service.lock().await;
                guard.current_model().provider().to_string()
            };

            match manager.create_session_with_type(session_id.clone(), title.clone(), model, provider, session_type).await {
                Ok(session) => {
                    self.status_bar.session_id = session.id.clone();
                    self.chat_area.clear();
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Created new session: {}", title),
                    );

                    // Sync ChatService
                    let chat_service_clone = Arc::clone(&self.chat_service);
                    let mut chat_service_guard = chat_service_clone.lock().await;
                    let _ = chat_service_guard.create_new_chat_session(session.id.clone()).await;
                    let _ = chat_service_guard.set_active_chat(session.id.clone());
                    if let Ok(chat) = chat_service_guard.get_active_chat_mut() {
                        chat.clear();
                    }
                    // P3: Sync max_context_tokens to status bar for new sessions
                    self.status_bar.max_context_tokens = manager.max_context_tokens() as u32;
                }
                Err(e) => {
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Failed to create session: {}", e),
                    );
                }
            }
        } else {
            self.chat_area.push_message(
                ChatMessageType::System,
                "Session storage not available".to_string(),
            );
        }
    }

    async fn switch_session_for_mode(&mut self, mode: AgentMode) {
        let target_type = mode.session_type();
        if let Some(ref mut manager) = self.session_manager {
            // Save current session first
            let _ = manager.save_active_session().await;

            // Find the most recent session of the target type
            if let Ok(sessions) = manager.list_sessions().await {
                let matching: Vec<_> = sessions.iter()
                    .filter(|s| s.session_type == target_type)
                    .collect();

                if let Some(target_session) = matching.first() {
                    // Load existing session of the right type
                    match manager.load_session(&target_session.id).await {
                        Ok(session) => {
                            self.status_bar.session_id = session.id.clone();
                            self.chat_area.clear();
                            self.chat_area.push_message(
                                ChatMessageType::System,
                                format!("Switched to {} session: {}", target_type, session.title),
                            );
                            // Sync ChatService
                            let chat_service_clone = Arc::clone(&self.chat_service);
                            let mut chat_service_guard = chat_service_clone.lock().await;
                            let _ = chat_service_guard.create_new_chat_session(session.id.clone()).await;
                            let _ = chat_service_guard.set_active_chat(session.id.clone());
                            if let Ok(chat) = chat_service_guard.get_active_chat_mut() {
                                chat.clear();
                            }
                            // Load session context messages into chat area
                            if let Some(ctx) = manager.get_active_context() {
                                for msg in &ctx.messages {
                                    let msg_type = match msg.role() {
                                        crate::domain::message::MessageRole::User => ChatMessageType::User,
                                        crate::domain::message::MessageRole::Assistant => ChatMessageType::AI,
                                        crate::domain::message::MessageRole::System => ChatMessageType::System,
                                        crate::domain::message::MessageRole::Tool => ChatMessageType::System,
                                    };
                                    self.chat_area.push_message(msg_type, msg.content().to_string());
                                }
                            }
                        }
                        Err(_) => {
                            // Failed to load, create new
                            self.create_new_session().await;
                        }
                    }
                } else {
                    // No session of the right type exists, create one
                    self.create_new_session().await;
                }
            }
        }
    }

    async fn delete_selected_session(&mut self) {
        if let Some(session) = self.session_picker.get_selected() {
            if let Some(ref manager) = self.session_manager {
                match manager.delete_session(&session.id).await {
                    Ok(()) => {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("Deleted session: {}", session.title),
                        );
                        if let Ok(sessions) = manager.list_sessions() .await {
                            self.session_picker.set_sessions(sessions);
                        }
                    }
                    Err(e) => {
                        self.chat_area.push_message(
                            ChatMessageType::System,
                            format!("Failed to delete session: {}", e),
                        );
                    }
                }
            }
        }
    }

    async fn save_checkpoint(&self) {
        if let Some(ref manager) = self.session_manager {
            if let Err(e) = manager.save_active_session().await {
                tracing::error!("Failed to save session: {:?} | details: {}", e, e);
            }
        }
    }

    async fn clear_active_session(&mut self) {
        if let Some(ref mut manager) = self.session_manager {
            // In-memory clear only (fast, no DB blocking)
            let _ = manager.clear_active_session();
            
            // Clear ChatService history too
            let mut guard = self.chat_service.lock().await;
            let _ = guard.clear_chat().await;

            // Reset TUI counters
            self.status_bar.context_tokens = 0;
            self.status_bar.input_tokens = 0;
            self.status_bar.output_tokens = 0;
            self.status_bar.streaming_chars = 0;
            self.status_bar.is_streaming = false;

            self.chat_area.clear();
            self.chat_area.push_message(
                ChatMessageType::System,
                "Session cleared and context reset".to_string()
            );
        }
    }

    async fn apply_model_change(&mut self, provider: ModelProvider, model_name: String) {
        let factory = DefaultLlmProviderFactory::new();
        let provider_name = provider.to_string().to_lowercase();
        if let Ok(prov_config) = self.global_config.get_provider(&provider_name) {
            let mut temp_config = prov_config.clone();
            temp_config.default_model = model_name.clone();
            if let Ok(new_provider) = factory.create_provider(&temp_config) {
                let mut guard = self.chat_service.lock().await;
                guard.set_provider(new_provider);
                let new_model = Model::new(model_name.clone(), provider.clone()).unwrap();
                guard.set_model(new_model);
                
                // Get real context limit from provider
                let context_limit = guard.get_context_limit();

                self.header.data.model = model_name.clone();
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Engine Hot-Swapped to {} ({})", model_name, provider),
                );

                if let Some(ref mut manager) = self.session_manager {
                    let provider_name = provider.to_string();
                    manager.set_session_model(model_name.clone(), provider_name).await;
                    manager.set_max_tokens(context_limit);
                    manager.set_token_counter_model(&model_name);
                    self.status_bar.max_context_tokens = context_limit as u32;
                }            }
        }
    }

    fn update_status_bar(&mut self) {
        let (_mode_text, mut hint_text) =
            EventHandler::update_status_hints(&self.input_area, &self.current_view);
        // Sync agent mode to header
        self.header.data.agent_mode = self.input_area.agent_mode();
        if self.current_view == View::WithPopup("model_picker".to_string()) {
            hint_text = format!(
                "{} | Enter: Select | Esc: Normal",
                self.input_area.shortcut_engine.config().normal.open_model_picker.clone()
            );
        } else if self.current_view == View::SessionList
            || self.current_view == View::WithPopup("sessions".to_string())
        {
            hint_text =
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string();
        } else if let CallStatus::Error(_) = self.header.data.status {
            hint_text = "d: Debug Error | Esc: Clear".to_string();
        }
        self.status_bar.hint = hint_text;
        self.status_bar.mode = self.input_area.input_mode();
    }

    fn get_help_text() -> &'static str {
        "LazyLLM Help
============================================================
LazyLLM is a terminal-based interface for local LLMs.

NAVIGATION & MODES
------------------
Normal Mode (Esc):
  i: Enter Insert Mode
  v: Enter Visual Mode
  :: Enter Command Mode
  q: Quit Application
  h: Show this Help
  Ctrl+s: Open Session Picker
  Ctrl+l: Clear Chat History
  Ctrl+k: Open Shortcut Editor
  Enter: Open Model Picker

Insert Mode (i):
  Enter: Send Message
  Alt+Enter: Insert New Line
  Esc: Back to Normal Mode

Visual Mode (v):
  ↑/↓: Select text
  y: Copy selection
  q: Selection Action Menu (Explain, Review, etc.)
  /: Search in chat
  Esc: Back to Normal Mode

COMMANDS (Type / in Insert Mode or use Command Mode with :)
-----------------------------------------------------------
  /clear      - Clear the current chat and start a new session
  /model      - Open the model picker
  /session    - Open the session picker
  /profile    - Show user profile for current workspace
  /exit       - Quit the application
  /help       - Show this help screen
  /commands   - Show this list of commands

  @filename   - Attach a file to your prompt (e.g. @src/main.rs)
  #tag        - (Planned) Search by tags
  $lsp        - Query LSP diagnostics and references
  $git        - Show git branch and repository status
  $dbg        - Debug and inspect last tool output
"
    }
    async fn shutdown(&self) -> io::Result<()> {
        self.save_checkpoint().await;
        Ok(())
    }
}
