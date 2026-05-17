use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use crossterm::event;
use tracing::{debug, info};
use futures::{FutureExt, StreamExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use ratatui::layout::Rect;

use lazyllm_core::config::{GlobalConfig};
use lazyllm_core::config::ShortcutMode;
use lazyllm_core::workspace::dir_to_name;
use lazyllm_core::ports::{ChatPort, SessionPort};
use lazyllm_core::model::ModelProvider;
use lazyllm_app::config::global_config::FileConfigRepository;
use lazyllm_app::config::theme_config::ThemeRepository;
use lazyllm_app::security::system_info::SystemInfo;
use lazyllm_app::editor::ipc_server::{IpcServer, SharedCommandTx};
use lazyllm_app::editor::state::AgentContext;
use crate::event::{AppEvent, PermissionResponse};
use crate::clipboard::clipboard_copy;
use lazyllm_core::message::PrefixedMessage;
use crate::icons::{ICON_PLAN, ICON_SUCCESS, ICON_WARNING, ICON_INFO, ICON_APPROVED, TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES, TOOL_PREVIEW_BOTTOM_LINES};
use crate::components::header::{CallStatus, HeaderData};

use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::controllers::{CommandsController, SessionController, ModelController, MessageProcessor};
use crate::components::thinking_bar::ModelState;
use crate::components::{
    ActionItem, ActionMenu, AgentStatus, ChatArea, Header, InputArea, LayoutManager, ModelPicker,
    PermissionBar, SessionPicker, ShortcutPicker, StatusBar, ThinkingBar, TuiMode, AgentMode, View,
};
use crate::handler::terminal_manager::TerminalManager;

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
    chat_port: Arc<dyn ChatPort>,
    global_config: GlobalConfig,
    event_sender: mpsc::Sender<AppEvent>,
    event_receiver: mpsc::Receiver<AppEvent>,
    explanation_buffer: String,
    is_waiting_explanation: bool,
    active_cancel_token: Option<CancellationToken>,
    session_picker: SessionPicker,
    session_port: Option<Arc<dyn SessionPort>>,
    session_ctrl: SessionController,
    commands_ctrl: CommandsController,
    model_ctrl: ModelController,
    last_tool_output: String,
    last_tool_call_hash: String,
    repetition_count: usize,
    shortcut_picker: ShortcutPicker,
    config_repo: FileConfigRepository,
    pub pending_tool_input: Option<String>,
    agent_ctx: AgentContext,
    shared_tx: Option<SharedCommandTx>,
    agent_status: AgentStatus,
    tool_permissions: Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>,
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
    pub fn new(chat_port: Arc<dyn ChatPort>, session_port: Option<Arc<dyn SessionPort>>, config: &GlobalConfig, shared_tx: SharedCommandTx, agent_ctx: AgentContext, tool_permissions: Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>) -> io::Result<Self> {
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
        let session_ctrl = SessionController::new(session_port.clone());
        let commands_ctrl = CommandsController::new(chat_port.clone());
        let model_ctrl = ModelController::new(chat_port.clone());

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
            chat_port,
            global_config: config.clone(),
            event_sender,
            event_receiver,
            explanation_buffer: String::new(),
            is_waiting_explanation: false,
            active_cancel_token: None,
            session_picker: SessionPicker::new(),
            session_port,
            session_ctrl,
            commands_ctrl,
            model_ctrl,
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
    fn load_master_prompt() -> String {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let master_path = std::path::PathBuf::from(home)
            .join(".config/lazyllm/agent/MASTER.md");
        
        std::fs::read_to_string(master_path).unwrap_or_else(|_| {
            "# Master Prompt\nYou are LazyLLM, a specialized software engineering assistant.".to_string()
        })
    }

    async fn initialize_session(&mut self) {
        if let Some(result) = self.session_ctrl.initialize_session().await {
            self.status_bar.session_id = result.session.id.clone();
            let model_name = result.session.model_name.clone();

            let msgs: Vec<(lazyllm_core::message::MessageRole, String)> = result.context.messages.iter()
                .map(|m| (m.role().clone(), m.content().to_string()))
                .collect();
            let _ = self.chat_port.sync_session_context(msgs, result.session.id.clone()).await;

            for msg in &result.context.messages {
                let msg_type = match msg.role() {
                    lazyllm_core::message::MessageRole::User => ChatMessageType::User,
                    lazyllm_core::message::MessageRole::Assistant => ChatMessageType::AI,
                    lazyllm_core::message::MessageRole::System => ChatMessageType::System,
                    lazyllm_core::message::MessageRole::Tool => ChatMessageType::System,
                };
                self.chat_area.push_message(msg_type, msg.content().to_string());
            }
            self.status_bar.context_tokens = result.token_count as u32;

            let provider = result.session.model_provider.parse()
                .unwrap_or(lazyllm_core::model::ModelProvider::Ollama);
            self.apply_model_change(provider, model_name).await;
        } else {
            self.create_new_session().await;
        }
    }

    pub async fn run(mut self) -> io::Result<()> {
        let mut reader = crossterm::event::EventStream::new();
        let mut tick_interval = tokio::time::interval(std::time::Duration::from_millis(100));

        // Initialize first session
        self.initialize_session().await;

        let master_prompt = ModelController::load_master_prompt().await;
        self.model_ctrl.initialize(master_prompt).await;
        self.chat_port.fetch_models(self.event_sender.clone()).await;
        self.chat_port.fetch_available_models(self.event_sender.clone()).await;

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

                        let port = Arc::clone(&self.chat_port);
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
                            let _ = port.run_chat_request(&prompt, event_sender_clone.clone()).await;
                        });
                    }
                    return Ok(false);
                }
                AppEvent::Paste(text) => {
                    self.input_area.handle_paste(text);
                    return Ok(false);
                }
                AppEvent::OpenModelPicker => {
                    let sender = self.event_sender.clone();
                    tokio::spawn(async move {
                        // Models will be loaded via fetch_models called at init
                    });
                    let _ = sender;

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
                    if matches!(event, lazyllm_core::editor::EditorEvent::Handshake { .. }) {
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
                            use lazyllm_core::shortcut::ShortcutAction;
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
                        use crate::components::shortcut_picker::PickerState;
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
                                use crate::components::shortcut_picker::CaptureResult;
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
                        let response = match key.code {
                            crossterm::event::KeyCode::Char('y') => {
                                self.current_view = View::Normal;
                                Some(PermissionResponse { allowed: true, remember: false })
                            }
                            crossterm::event::KeyCode::Char('a') => {
                                self.current_view = View::Normal;
                                Some(PermissionResponse { allowed: true, remember: true })
                            }
                            crossterm::event::KeyCode::Char('n') => {
                                self.current_view = View::Normal;
                                Some(PermissionResponse { allowed: false, remember: true })
                            }
                            crossterm::event::KeyCode::Esc => {
                                self.current_view = View::Normal;
                                Some(PermissionResponse { allowed: false, remember: false })
                            }
                            _ => None,
                        };
                        if let Some(response) = response {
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
                    
                    // Delegate slash commands to CommandsController
                    let result = self.commands_ctrl.handle_slash_command(
                        &text,
                        self.event_sender.clone(),
                        &mut Vec::new(),
                    ).await;
                    match result {
                        Some(AppEvent::ClearChat) => {
                            self.chat_area.clear();
                            self.clear_active_session().await;
                            return Ok(false);
                        }
                        Some(AppEvent::SendMessage(_t)) => {}
                        None => return Ok(false),
                        _ => {}
                    }

                    // /model command — handled directly
                    if let Some(model_name) = text.strip_prefix("/model ") {
                        let provider = self.global_config.default_provider.parse::<ModelProvider>().unwrap_or(ModelProvider::Ollama);
                        self.apply_model_change(provider, model_name.trim().to_string()).await;
                        return Ok(false);
                    }

                    let parsed = MessageProcessor::parse(&text);
                    self.last_tool_output = parsed.clean_text.clone();

                    let repetition_msg = PrefixedMessage::parse(&text);
                    if let PrefixedMessage::ToolOutput(stripped) = &repetition_msg {
                        if *stripped == self.last_tool_call_hash {
                            self.repetition_count += 1;
                        } else {
                            self.last_tool_call_hash = stripped.clone();
                            self.repetition_count = 0;
                        }
                    }
                    if matches!(&repetition_msg, PrefixedMessage::Normal(_)) {
                        self.repetition_count = 0;
                    }

                    let (role, display_type, clean_text, should_trigger_llm, visual_indicator) =
                        (parsed.role, parsed.display_type, parsed.clean_text, parsed.should_trigger_llm, parsed.visual_indicator);

                    let role_label = match role {
                        lazyllm_core::message::MessageRole::User => "User",
                        lazyllm_core::message::MessageRole::System => "System",
                        lazyllm_core::message::MessageRole::Tool => "Tool",
                        lazyllm_core::message::MessageRole::Assistant => "Assistant",
                    };
                    info!(
                        "EVENT SendMessage | role={} | trigger_llm={} | preview={}",
                        role_label, should_trigger_llm,
                        text.lines().next().unwrap_or("").chars().take(80).collect::<String>()
                    );

                    if !should_trigger_llm {
                        if let Some(ref port) = self.session_port {
                            let _ = port.add_message(role, clean_text.clone()).await;
                            self.status_bar.context_tokens = port.active_token_count().await as u32;
                            self.status_bar.max_context_tokens = port.max_context_tokens().await as u32;
                            let _ = port.flush().await;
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

                    if self.session_ctrl.has_port().await {
                        let raw_content = if let Some(stripped) = clean_text.strip_prefix("Tool Result") {
                            stripped.splitn(2, ':').nth(1).unwrap_or(stripped).trim().to_string()
                        } else {
                            clean_text.clone()
                        };
                        let (tokens, max) = self.session_ctrl.add_message(role.clone(), raw_content.clone()).await.unwrap_or((0, 0));
                        self.status_bar.context_tokens = tokens;
                        self.status_bar.max_context_tokens = max;
                        debug!("LINEAR_DEBUG_SEND | add_message | ctx={} max={}", tokens, max);
                        tracing::debug!("CHECKPOINT | user message persisted | chars={}", raw_content.len());

                        // Auto-compact
                        if self.session_ctrl.needs_compaction().await {
                            match self.session_ctrl.compact().await {
                                Ok(result) => {
                                    tracing::info!("AUTO_COMPACT | strategy={} | before={} | after={}", result.strategy_name, result.original_tokens, result.compacted_tokens);
                                    self.status_bar.context_tokens = self.session_ctrl.get_context_state().await.0;

                                    if let Some(ctx) = self.session_ctrl.get_active_context().await {
                                        let msgs: Vec<(lazyllm_core::message::MessageRole, String)> = ctx.messages.iter()
                                            .map(|m| (m.role().clone(), m.content().to_string()))
                                            .collect();
                                        let _ = self.chat_port.sync_session_context(msgs, String::new()).await;
                                    }
                                    self.chat_area.push_message(
                                        ChatMessageType::System,
                                        format!("{} Context compacted ({}→{} tokens, {} messages trimmed)",
                                            ICON_SUCCESS, result.original_tokens,
                                            result.compacted_tokens, result.messages_removed),
                                    );
                                }
                                Err(e) => { tracing::warn!("AUTO_COMPACT_FAILED | error={}", e); }
                            }
                        }
                    }

                    // For visual display: Filter out pure tool calls/JSON
                    let is_pure_json = clean_text.trim().starts_with("{") || 
                                     (clean_text.contains("\"name\":") && clean_text.contains("\"input\":"));

                    if is_pure_json && role == lazyllm_core::message::MessageRole::Assistant {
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
                    } else if role == lazyllm_core::message::MessageRole::System {
                        self.chat_area.push_formatted(display_type, clean_text.clone(), ContentFormat::Terminal);
                    } else {
                        self.chat_area.push_message(display_type, clean_text.clone());
                    }
                    self.chat_area.clear_ai_buffer();
                    self.chat_area.enable_auto_scroll();
                    self.header.data.status = CallStatus::Active;
                    self.input_area.set_input_mode(TuiMode::Normal);
                    self.thinking_bar.start_request();


                    let chat_port_clone = Arc::clone(&self.chat_port);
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
                                let result = if agent_mode.is_chat() {
                                    chat_port_clone.run_chat_request(&prompt_to_send, event_sender_clone.clone()).await
                                } else {
                                    chat_port_clone.run_agent_request(&prompt_to_send, event_sender_clone.clone(), agent_mode).await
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
                        let models: Vec<lazyllm_core::events::ModelInfo> =
                            models_str.split(',')
                                .map(|s| lazyllm_core::events::ModelInfo {
                                    name: s.to_string(),
                                    context_length: Some(8192),
                                })
                                .collect();                        
                        self.input_area.available_models = models.iter().map(|m| m.name.clone()).collect();
                        self.model_picker.set_models(ModelProvider::Ollama, models);
                        self.model_picker.set_models(
                            ModelProvider::Gemini,
                            vec![
                                lazyllm_core::events::ModelInfo {
                                    name: "gemini-1.5-flash".to_string(),
                                    context_length: Some(1048576),
                                },
                                lazyllm_core::events::ModelInfo {
                                    name: "gemini-1.5-pro".to_string(),
                                    context_length: Some(1048576),
                                },
                            ],
                        );
                        self.model_picker.set_models(
                            ModelProvider::OpenAI,
                            vec![
                                lazyllm_core::events::ModelInfo {
                                    name: "gpt-4o".to_string(),
                                    context_length: Some(128000),
                                },
                                lazyllm_core::events::ModelInfo {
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
                    let clean_content = lazyllm_core::text_utils::preprocess_llm_output(&ai_content);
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
                    {
                        let (tokens, max) = self.session_ctrl.add_message(
                            lazyllm_core::message::MessageRole::Assistant,
                            clean_content.clone()
                        ).await.unwrap_or((0, 0));
                        self.status_bar.context_tokens = tokens;
                        self.status_bar.max_context_tokens = max;
                        self.session_ctrl.flush().await.ok();
                        self.session_ctrl.maybe_checkpoint().await;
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
                    {
                        let (tokens, max) = self.session_ctrl.get_context_state().await;
                        self.status_bar.context_tokens = tokens;
                        self.status_bar.max_context_tokens = max;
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
                        lazyllm_core::model::ModelProvider::Ollama => lazyllm_core::model::ModelProvider::Ollama,
                        lazyllm_core::model::ModelProvider::Gemini => lazyllm_core::model::ModelProvider::Gemini,
                        lazyllm_core::model::ModelProvider::OpenAI => lazyllm_core::model::ModelProvider::OpenAI,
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
                            if let Some(ref port) = self.session_port {
                                // Context limit synced via update_model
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
                            if let Some(ref port) = self.session_port {
                                // Context limit synced via update_model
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
                        let event_sender_clone = self.event_sender.clone();
                        let tool_name = tool_input.split(':').next().unwrap_or("shell_command").to_string();
                        
                        tokio::spawn(async move {
                            let message = format!("[TOOL_OUTPUT] {} execution requested", tool_name);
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
        match self.session_ctrl.open_sessions_popup().await {
            Ok(sessions) => {
                self.session_ctrl.picker.set_sessions(sessions);
                self.current_view = View::WithPopup("sessions".to_string());
            }
            Err(e) => {
                self.chat_area.push_message(ChatMessageType::System, format!("Failed to load sessions: {}", e));
                self.current_view = View::Normal;
            }
        }
    }

    async fn switch_to_selected_session(&mut self) {
        if let Some(session) = self.session_picker.get_selected() {
            match self.session_ctrl.load_session(&session.id).await {
                Ok(result) => {
                    self.status_bar.session_id = result.session.id.clone();
                    self.chat_area.clear();
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Switched to session: {}", result.session.title),
                    );
                    let provider = result.session.model_provider.parse::<lazyllm_core::model::ModelProvider>()
                        .unwrap_or(ModelProvider::Ollama);
                    self.apply_model_change(provider, result.session.model_name).await;
                    self.status_bar.context_tokens = result.token_count as u32;
                    self.status_bar.max_context_tokens = result.max_tokens as u32;
                }
                Err(e) => {
                    self.chat_area.push_message(ChatMessageType::System, format!("Failed to load session: {}", e));
                }
            }
        }
        self.current_view = View::Normal;
    }

    async fn create_new_session(&mut self) {
        let session_id = uuid::Uuid::new_v4().to_string();
        let mode = self.input_area.agent_mode();
        let session_type = mode.session_type();
        let prefix = if mode.is_chat() { "Chat" } else { "Session" };
        let title = format!("{} {}", prefix, chrono::Local::now().format("%m-%d %H:%M"));
        let model = self.header.data.model.clone();
        let provider = self.chat_port.current_model().await.provider().to_string();

        match self.session_ctrl.create_new_session(session_id.clone(), title.clone(), model, provider, session_type).await {
            Ok(session) => {
                self.status_bar.session_id = session.id.clone();
                self.chat_area.clear();
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Created new session: {}", title),
                );
                let _ = self.chat_port.clear_history().await;
                let (_tokens, max) = self.session_ctrl.get_context_state().await;
                self.status_bar.max_context_tokens = max;
            }
            Err(e) => {
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Failed to create session: {}", e),
                );
            }
        }
    }

    async fn switch_session_for_mode(&mut self, mode: AgentMode) {
        let target_type = mode.session_type();
        if let Some(result) = self.session_ctrl.switch_session_for_mode(mode).await {
            self.status_bar.session_id = result.session.id.clone();
            self.chat_area.clear();
            self.chat_area.push_message(
                ChatMessageType::System,
                format!("Switched to {} session: {}", target_type, result.session.title),
            );
            let _ = self.chat_port.clear_history().await;
            for msg in &result.context.messages {
                let msg_type = match msg.role() {
                    lazyllm_core::message::MessageRole::User => ChatMessageType::User,
                    lazyllm_core::message::MessageRole::Assistant => ChatMessageType::AI,
                    lazyllm_core::message::MessageRole::System => ChatMessageType::System,
                    lazyllm_core::message::MessageRole::Tool => ChatMessageType::System,
                };
                self.chat_area.push_message(msg_type, msg.content().to_string());
            }
        } else {
            self.create_new_session().await;
        }
    }

    async fn delete_selected_session(&mut self) {
        if let Some(session) = self.session_picker.get_selected() {
            match self.session_ctrl.delete_session(&session.id).await {
                Ok(sessions) => {
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Deleted session: {}", session.title),
                    );
                    self.session_picker.set_sessions(sessions);
                }
                Err(e) => {
                    self.chat_area.push_message(ChatMessageType::System, format!("Failed to delete session: {}", e));
                }
            }
        }
    }

    async fn save_checkpoint(&self) {
        self.session_ctrl.save_checkpoint().await;
    }

    async fn clear_active_session(&mut self) {
        let _ = self.session_ctrl.clear_active_session().await;
        let _ = self.chat_port.clear_history().await;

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

    async fn apply_model_change(&mut self, provider: lazyllm_core::model::ModelProvider, model_name: String) {
        match self.model_ctrl.switch_model(provider, &model_name).await {
            Ok(result) => {
                self.header.data.model = result.model_name.clone();
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Engine Hot-Swapped to {} ({})", result.model_name, result.provider),
                );
                let _ = self.session_ctrl.update_session_model(
                    result.model_name.clone(),
                    result.provider.to_string(),
                    result.context_limit,
                ).await;
                self.session_ctrl.set_token_counter_model(&result.model_name).await;
                self.status_bar.max_context_tokens = result.context_limit as u32;
            }
            Err(e) => {
                self.chat_area.push_message(ChatMessageType::System, format!("Failed to switch model: {}", e));
            }
        }
    }

    fn update_status_bar(&mut self) {
        let hint_text = match (&self.current_view, self.input_area.input_mode()) {
            (View::Normal, TuiMode::Normal) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "{}: Insert | {}: Help | {}: Quit | {}: Models | {}: Shortcuts",
                    cfg.normal.enter_insert,
                    cfg.normal.show_help,
                    cfg.normal.quit,
                    cfg.normal.open_model_picker,
                    if cfg.normal.open_shortcut_editor.starts_with("Ctrl+") { "Ctrl" } else { "" }
                )
            }
            (View::Normal, TuiMode::Insert) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "{}: Send | {}: NewLine | {}: Normal",
                    cfg.insert.send_message,
                    cfg.insert.new_line,
                    cfg.insert.enter_normal
                )
            }
            (View::Normal, TuiMode::Visual) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "y: Copy | {}: Normal | {}: Search",
                    cfg.visual.enter_normal,
                    cfg.visual.open_search
                )
            }
            (View::Normal, TuiMode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Help, _) => "Esc: Back to Normal".to_string(),
            (View::WithPopup(_), _) => "Enter/Esc: Close".to_string(),
            (View::PermissionPrompt, _) => "[y] Allow once | [a] Always allow | [n] Never | [Esc] Deny once".to_string(),
            (View::SessionList, _) => "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string(),
            (View::ShortcutEditor, _) => "Tab: Switch Mode | Enter: Rebind | Esc: Close".to_string(),
            _ => "".to_string(),
        };
        let mut hint_text = hint_text;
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
