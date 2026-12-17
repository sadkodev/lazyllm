use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use crossterm::event;
use futures::{FutureExt, StreamExt};
use ratatui::layout::Rect;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

use crate::clipboard::clipboard_copy;
use crate::components::header::{CallStatus, HeaderData};
use crate::event::{AppEvent, PermissionResponse};
use crate::icons::{
    ICON_APPROVED, ICON_INFO, ICON_PLAN, ICON_SUCCESS, ICON_WARNING, TOOL_PREVIEW_BOTTOM_LINES,
    TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES,
};
use lazyllm_app::config::global_config::FileConfigRepository;
use lazyllm_app::config::theme_config::ThemeRepository;
use lazyllm_app::editor::ipc_server::{IpcServer, SharedCommandTx};
use lazyllm_app::editor::state::AgentContext;
use lazyllm_app::security::system_info::SystemInfo;
use lazyllm_core::config::GlobalConfig;
use lazyllm_core::config::ShortcutMode;
use lazyllm_core::message::PrefixedMessage;
use lazyllm_core::model::ModelProvider;
use lazyllm_core::ports::{ChatPort, SessionPort};
use lazyllm_core::workspace::dir_to_name;

use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::components::thinking_bar::ModelState;
use crate::components::{McpPicker,

    ActionItem, ActionMenu, AgentMode, AgentStatus, ChatArea, Header, InputArea, LayoutManager,
    ModelPicker, PermissionBar, SessionPicker, ShortcutPicker, StatusBar, ThinkingBar, TuiMode,
    View,
};
use crate::controllers::{
    CommandsController, MessageProcessor, ModelController, SessionController,
};
use crate::handle;
use crate::handler::terminal_manager::TerminalManager;

pub struct Tui {
    pub(crate) terminal_manager: TerminalManager,
    pub(crate) input_area: InputArea,
    pub(crate) chat_area: ChatArea,
    pub(crate) header: Header,
    pub(crate) status_bar: StatusBar,
    pub(crate) thinking_bar: ThinkingBar,
    pub(crate) model_picker: ModelPicker,
    pub(crate) mcp_picker: McpPicker,
    pub(crate) action_menu: ActionMenu,
    pub(crate) current_view: View,
    pub(crate) chat_port: Arc<dyn ChatPort>,
    pub(crate) global_config: GlobalConfig,
    pub(crate) event_sender: mpsc::Sender<AppEvent>,
    pub(crate) event_receiver: mpsc::Receiver<AppEvent>,
    pub(crate) explanation_buffer: String,
    pub(crate) is_waiting_explanation: bool,
    pub(crate) active_cancel_token: Option<CancellationToken>,
    pub(crate) session_picker: SessionPicker,
    pub(crate) session_port: Option<Arc<dyn SessionPort>>,
    pub(crate) session_ctrl: SessionController,
    pub(crate) commands_ctrl: CommandsController,
    pub(crate) model_ctrl: ModelController,
    pub(crate) last_tool_output: String,
    pub(crate) last_tool_call_hash: String,
    pub(crate) repetition_count: usize,
    pub(crate) popup_scroll: usize,
    pub(crate) shortcut_picker: ShortcutPicker,
    pub(crate) config_repo: FileConfigRepository,
    pub pending_tool_input: Option<String>,
    pub(crate) agent_ctx: AgentContext,
    pub(crate) shared_tx: Option<SharedCommandTx>,
    pub(crate) mcp_names: Option<std::sync::Arc<tokio::sync::RwLock<Vec<String>>>>,
    pub(crate) agent_handle: Option<std::sync::Arc<tokio::sync::RwLock<usize>>>,
    pub(crate) skill_handle: Option<std::sync::Arc<tokio::sync::RwLock<usize>>>,
    pub(crate) agent_status: AgentStatus,
    pub(crate) tool_permissions:
        Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>,
    pub(crate) pending_permission_tx: Option<tokio::sync::oneshot::Sender<PermissionResponse>>,
    pub(crate) permission_bar: Option<PermissionBar>,
    pub(crate) agent_action_buffer: String,
    pub(crate) pending_messages: std::collections::VecDeque<String>,
    /// Set by any state change that affects the screen; the main loop only
    /// draws when it is true.
    pub(crate) needs_redraw: bool,
    /// Number of ticks since start (100 ms each); used to throttle slow refreshes.
    pub(crate) tick_count: u64,
}

#[allow(dead_code)]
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
    pub fn new(
        chat_port: Arc<dyn ChatPort>,
        session_port: Option<Arc<dyn SessionPort>>,
        config: &GlobalConfig,
        shared_tx: SharedCommandTx,
        agent_ctx: AgentContext,
        tool_permissions: Arc<tokio::sync::Mutex<lazyllm_core::permissions::ToolPermissions>>,
        mcp_names: Option<std::sync::Arc<tokio::sync::RwLock<Vec<String>>>>,
        agent_handle: Option<std::sync::Arc<tokio::sync::RwLock<usize>>>,
        skill_handle: Option<std::sync::Arc<tokio::sync::RwLock<usize>>>,
    ) -> io::Result<Self> {
        let (event_sender, event_receiver) = mpsc::channel(100);
        let root_path = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let theme_repo = ThemeRepository::new();
        let theme = theme_repo.load(&config.ui.theme);

        let mut action_items: Vec<ActionItem> = config
            .commands
            .slash_commands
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

        let initial_model = config
            .get_provider(&config.default_provider)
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
            mcp_picker: McpPicker::new(),
            action_menu: ActionMenu::new("Selection Actions", action_items),
            thinking_bar: ThinkingBar::new(theme.clone()),
            header: Header {
                data: HeaderData {
                    name: "LazyLLM".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    model: initial_model,
                    agents_count: 1,
                    skills_count: 0,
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
            popup_scroll: 0,
            shortcut_picker: ShortcutPicker::new(),
            agent_ctx: agent_ctx.clone(),
            shared_tx: Some(shared_tx.clone()),
            mcp_names,
            agent_handle,
            skill_handle,
            config_repo: FileConfigRepository::new(
                dirs::config_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("lazyllm")
                    .join("lazyllm.toml"),
            ),
            pending_tool_input: None,
            agent_action_buffer: String::new(),
            pending_messages: std::collections::VecDeque::new(),
            agent_status,
            tool_permissions,
            pending_permission_tx: None,
            permission_bar: None,
            needs_redraw: true,
            tick_count: 0,
        })
    }
    fn load_master_prompt() -> String {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let master_path = std::path::PathBuf::from(home).join(".config/lazyllm/agent/MASTER.md");

        std::fs::read_to_string(master_path).unwrap_or_else(|_| {
            "# Master Prompt\nYou are LazyLLM, a specialized software engineering assistant."
                .to_string()
        })
    }

    async fn initialize_session(&mut self) {
        if let Some(result) = self.session_ctrl.initialize_session().await {
            self.status_bar.session_id = result.session.id.clone();
            let model_name = result.session.model_name.clone();

            let msgs: Vec<(lazyllm_core::message::MessageRole, String)> = result
                .context
                .messages
                .iter()
                .map(|m| (m.role().clone(), m.content().to_string()))
                .collect();
            let _ = self
                .chat_port
                .sync_session_context(msgs, result.session.id.clone())
                .await;

            for msg in &result.context.messages {
                let msg_type = match msg.role() {
                    lazyllm_core::message::MessageRole::User => ChatMessageType::User,
                    lazyllm_core::message::MessageRole::Assistant => ChatMessageType::AI,
                    lazyllm_core::message::MessageRole::System => ChatMessageType::System,
                    lazyllm_core::message::MessageRole::Tool => ChatMessageType::System,
                };
                self.chat_area
                    .push_message(msg_type, msg.content().to_string());
            }
            self.status_bar.context_tokens = result.token_count as u32;

            let provider = result
                .session
                .model_provider
                .parse()
                .unwrap_or(lazyllm_core::model::ModelProvider::Ollama);
            self.apply_model_change(provider, model_name).await;
        } else {
            self.create_new_session().await;
        }
    }

    pub async fn run(mut self) -> io::Result<()> {
        let mut reader = crossterm::event::EventStream::new();
        let mut tick_interval = tokio::time::interval(std::time::Duration::from_millis(100));
        tick_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        // Initialize first session
        self.initialize_session().await;

        let master_prompt = ModelController::load_master_prompt().await;
        self.model_ctrl.initialize(master_prompt).await;
        self.chat_port.fetch_models(self.event_sender.clone()).await;
        self.chat_port
            .fetch_available_models(self.event_sender.clone())
            .await;

        // Upper bound of queued app events (e.g. LLM chunks) applied before a
        // redraw. Coalescing a burst into one frame keeps streaming smooth
        // without starving input handling.
        const MAX_EVENTS_PER_FRAME: usize = 256;

        'main: loop {
            if self.needs_redraw {
                self.render()?;
                self.needs_redraw = false;
            }

            tokio::select! {
                biased;
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("SIGINT received — graceful shutdown");
                    break;
                }
                _ = tick_interval.tick() => {
                    // The tick handler sets `needs_redraw` itself, only when
                    // something visible changed or is animating.
                    if self.handle_event(AppEvent::Tick).await? { break; }
                }
                crossterm_event = reader.next().fuse() => {
                    // Any terminal event (keys, paste, mouse, resize, focus)
                    // can change what is on screen.
                    self.needs_redraw = true;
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
                event = self.event_receiver.recv() => {
                    if let Some(event) = event {
                        self.needs_redraw = true;
                        if self.handle_event(event).await? { break; }
                        // Drain whatever else is already queued so a burst of
                        // stream chunks costs a single frame.
                        for _ in 0..MAX_EVENTS_PER_FRAME {
                            match self.event_receiver.try_recv() {
                                Ok(event) => {
                                    if self.handle_event(event).await? { break 'main; }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        }
        self.shutdown().await?;
        self.terminal_manager.shutdown()
    }

    fn render(&mut self) -> io::Result<()> {
        let current_view = &self.current_view;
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
                    {
                        let input_rows = input_area.desired_height() + 3;
                        LayoutManager::render_help_screen(f, Self::get_help_text(), input_rows, self.popup_scroll, &self.status_bar.theme);
                    }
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
                        let input_rows = input_area.desired_height() + 3;
                        self.model_picker.render(f, f.area(), input_rows, &self.status_bar.theme);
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
                            .render(f, f.area(), &self.global_config.ui.icons, input_area.desired_height() + 3, &self.status_bar.theme);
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
                            self.popup_scroll,
                        &self.status_bar.theme,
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
                            .render(f, f.area(), &self.status_bar.theme, input_area.desired_height() + 3);
                    } else if popup_type == "mcp_list" {
                        LayoutManager::render_main_ui(
                            f,
                            input_area,
                            chat_area,
                            header,
                            status_bar,
                            thinking_bar,
                            chat_width,
                        );
                        self.mcp_picker.render(f, f.area(), &self.status_bar.theme, input_area.desired_height() + 3);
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
                            self.popup_scroll,
                        &self.status_bar.theme,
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
                        self.popup_scroll,
                    &self.status_bar.theme,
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
                        .render(f, f.area(), &self.status_bar.theme, input_area.desired_height() + 3);
                }
                View::Shell(content) => {
                    LayoutManager::render_secondary_view(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        " Interactive Shell Output ",
                        &content,
                        self.popup_scroll,
                    &self.status_bar.theme,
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
                    let input_rows = input_area.desired_height() + 3;
                    LayoutManager::render_confirmation_popup(
                        f,
                        self.pending_tool_input.as_ref(),
                        &tool_name,
                        f.area(),
                        input_rows,
                        &self.status_bar.theme,
                    );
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
                        let input_rows = input_area.desired_height() + 3;
                        perm_bar.render(f, f.area(), input_rows, &self.status_bar.theme);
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
                    self.shortcut_picker.render(
                        f,
                        f.area(),
                        &self.status_bar.theme,
                        &self.status_bar.icons,
                        &bindings,
                        input_area.desired_height() + 3,
                    );
                }
                View::AgentActionPopup => {
                    LayoutManager::render_agent_action_popup(
                        f,
                        input_area,
                        chat_area,
                        header,
                        status_bar,
                        thinking_bar,
                        &self.agent_action_buffer,
                    &self.status_bar.theme,
                    );
                }
                View::QuitConfirm => {
                    LayoutManager::render_main_ui(
                        f, input_area, chat_area, header, status_bar, thinking_bar,
                        chat_width,
                    );
                    {
                        let input_rows = input_area.desired_height() + 3;
                        let inner = crate::components::popup::PopupFrame::new("Quit LazyLLM?")
                            .with_hint(" [y] Yes, quit | [n/Esc] Cancel ")
                            .render(f, f.area(), input_rows, &self.status_bar.theme);
                        let question = ratatui::widgets::Paragraph::new("Are you sure you want to quit?")
                            .alignment(ratatui::layout::Alignment::Center)
                            .style(ratatui::style::Style::default().fg(self.status_bar.theme.foreground()).bg(self.status_bar.theme.popup_bg()));
                        f.render_widget(question, inner);
                    }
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
            let result = match event {
                AppEvent::StopSignal => handle::stream_events::handle_stop_signal(self),
                AppEvent::LlmResponseChunk(chunk) => {
                    handle::stream_events::handle_llm_chunk(self, chunk)
                }
                AppEvent::LlmResponseEnd {
                    input_tokens,
                    output_tokens,
                } => handle::stream_events::handle_llm_end(self, input_tokens, output_tokens).await,
                AppEvent::Tick => handle::stream_events::handle_tick(self),
                AppEvent::Error(e) => handle::stream_events::handle_error(self, e),
                AppEvent::Mouse(mouse) => handle::stream_events::handle_mouse(self, mouse),
                AppEvent::Input(key) => handle::input_events::handle_key(self, key).await,
                _ => handle::ui_events::handle_ui_event(self, event).await,
            };
            self.update_status_bar();
            result
        })
    }

    pub(crate) async fn open_sessions_popup(&mut self) {
        match self.session_ctrl.open_sessions_popup().await {
            Ok(sessions) => {
                self.session_ctrl.picker.set_sessions(sessions);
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
    }

    pub(crate) async fn switch_to_selected_session(&mut self) {
        if let Some(session) = self.session_picker.get_selected() {
            match self.session_ctrl.load_session(&session.id).await {
                Ok(result) => {
                    self.status_bar.session_id = result.session.id.clone();
                    self.chat_area.clear();
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Switched to session: {}", result.session.title),
                    );
                    let provider = result
                        .session
                        .model_provider
                        .parse::<lazyllm_core::model::ModelProvider>()
                        .unwrap_or(ModelProvider::Ollama);
                    self.apply_model_change(provider, result.session.model_name)
                        .await;
                    self.status_bar.context_tokens = result.token_count as u32;
                    self.status_bar.max_context_tokens = result.max_tokens as u32;
                }
                Err(e) => {
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Failed to load session: {}", e),
                    );
                }
            }
        }
        self.current_view = View::Normal;
    }

    pub(crate) async fn create_new_session(&mut self) {
        let session_id = uuid::Uuid::new_v4().to_string();
        let mode = self.input_area.agent_mode();
        let session_type = mode.session_type();
        let prefix = if mode.is_chat() { "Chat" } else { "Session" };
        let title = format!("{} {}", prefix, chrono::Local::now().format("%m-%d %H:%M"));
        let model = self.header.data.model.clone();
        let provider = self.chat_port.current_model().await.provider().to_string();

        match self
            .session_ctrl
            .create_new_session(
                session_id.clone(),
                title.clone(),
                model,
                provider,
                session_type,
            )
            .await
        {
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

    pub(crate) async fn switch_session_for_mode(&mut self, mode: AgentMode) {
        let target_type = mode.session_type();
        if let Some(result) = self.session_ctrl.switch_session_for_mode(mode).await {
            self.status_bar.session_id = result.session.id.clone();
            self.chat_area.clear();
            self.chat_area.push_message(
                ChatMessageType::System,
                format!(
                    "Switched to {} session: {}",
                    target_type, result.session.title
                ),
            );
            let _ = self.chat_port.clear_history().await;
            for msg in &result.context.messages {
                let msg_type = match msg.role() {
                    lazyllm_core::message::MessageRole::User => ChatMessageType::User,
                    lazyllm_core::message::MessageRole::Assistant => ChatMessageType::AI,
                    lazyllm_core::message::MessageRole::System => ChatMessageType::System,
                    lazyllm_core::message::MessageRole::Tool => ChatMessageType::System,
                };
                self.chat_area
                    .push_message(msg_type, msg.content().to_string());
            }
        } else {
            self.create_new_session().await;
        }
    }

    pub(crate) async fn delete_selected_session(&mut self) {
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
                    self.chat_area.push_message(
                        ChatMessageType::System,
                        format!("Failed to delete session: {}", e),
                    );
                }
            }
        }
    }

    async fn save_checkpoint(&self) {
        self.session_ctrl.save_checkpoint().await;
    }

    pub(crate) async fn clear_active_session(&mut self) {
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
            "Session cleared and context reset".to_string(),
        );
    }

    pub(crate) async fn apply_model_change(
        &mut self,
        provider: lazyllm_core::model::ModelProvider,
        model_name: String,
    ) {
        match self.model_ctrl.switch_model(provider, &model_name).await {
            Ok(result) => {
                self.header.data.model = result.model_name.clone();
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!(
                        "Engine Hot-Swapped to {} ({})",
                        result.model_name, result.provider
                    ),
                );
                let _ = self
                    .session_ctrl
                    .update_session_model(
                        result.model_name.clone(),
                        result.provider.to_string(),
                        result.context_limit,
                    )
                    .await;
                self.session_ctrl
                    .set_token_counter_model(&result.model_name)
                    .await;
                self.status_bar.max_context_tokens = result.context_limit as u32;
            }
            Err(e) => {
                self.chat_area.push_message(
                    ChatMessageType::System,
                    format!("Failed to switch model: {}", e),
                );
            }
        }
    }

    pub(crate) fn update_status_bar(&mut self) {
        let hint_text = match (&self.current_view, self.input_area.input_mode()) {
            (View::Normal, TuiMode::Normal) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "{}: Insert | {}: Help | {}: Quit | {}: Models | {}: Shortcuts",
                    cfg.normal.enter_insert,
                    cfg.normal.show_help,
                    cfg.normal.quit,
                    cfg.normal.open_model_picker,
                    if cfg.normal.open_shortcut_editor.starts_with("Ctrl+") {
                        "Ctrl"
                    } else {
                        ""
                    }
                )
            }
            (View::Normal, TuiMode::Insert) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "{}: Send | {}: NewLine | {}: Normal",
                    cfg.insert.send_message, cfg.insert.new_line, cfg.insert.enter_normal
                )
            }
            (View::Normal, TuiMode::Visual) => {
                let cfg = &self.input_area.shortcut_engine.config();
                format!(
                    "y: Copy | {}: Normal | {}: Search",
                    cfg.visual.enter_normal, cfg.visual.open_search
                )
            }
            (View::Normal, TuiMode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Help, _) => "Esc: Back to Normal".to_string(),
            (View::WithPopup(_), _) => "Enter/Esc: Close".to_string(),
            (View::PermissionPrompt, _) => {
                "[y] Allow once | [a] Always allow | [n] Never | [Esc] Deny once".to_string()
            }
            (View::SessionList, _) => {
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string()
            }
            (View::ShortcutEditor, _) => {
                "Tab: Switch Mode | Enter: Rebind | Esc: Close".to_string()
            }
            _ => "".to_string(),
        };
        let mut hint_text = hint_text;
        // Sync agent mode to header
        self.header.data.agent_mode = self.input_area.agent_mode();
        if matches!(&self.current_view, View::WithPopup(p) if p == "model_picker") {
            hint_text = format!(
                "{} | Enter: Select | Esc: Normal",
                self.input_area
                    .shortcut_engine
                    .config()
                    .normal
                    .open_model_picker
                    .clone()
            );
        } else if matches!(&self.current_view, View::SessionList)
            || matches!(&self.current_view, View::WithPopup(p) if p == "sessions")
        {
            hint_text =
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string();
        } else if let CallStatus::Error(_) = self.header.data.status {
            hint_text = "d: Debug Error | Esc: Clear".to_string();
        }
        self.status_bar.hint = hint_text;
        self.status_bar.mode = self.input_area.input_mode();
    }

    pub(crate) fn get_help_text() -> &'static str {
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
