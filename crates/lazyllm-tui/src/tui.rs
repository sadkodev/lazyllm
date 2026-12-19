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
use crate::components::chat_vim::VisualKind;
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
    /// Streamed answer of an Explain/Review action (its window reads it).
    pub(crate) explanation_buffer: crate::window::lines::LineBuffer,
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
    /// Tool results of the session, shown by the actions window (`a`).
    pub(crate) agent_actions: crate::window::panes::ActionLog,
    /// Open content windows (activity, actions, help, …).
    pub(crate) windows: crate::window::Windows,
    pub(crate) pending_messages: std::collections::VecDeque<String>,
    /// Set by any state change that affects the screen; the main loop only
    /// draws when it is true.
    pub(crate) needs_redraw: bool,
    /// Number of ticks since start (100 ms each); used to throttle slow refreshes.
    pub(crate) tick_count: u64,
    /// Step-by-step log of the current request (`T`).
    pub(crate) activity: crate::components::activity::ActivityLog,
    /// The active provider is Ollama (its daemon can be health-checked).
    pub(crate) provider_is_ollama: bool,
    /// Set by a cancel: late chunks of the cancelled request are dropped
    /// until its end/error event arrives.
    pub(crate) discard_stream: bool,
    /// `ai_buffer` length when the current model call started.
    pub(crate) answer_mark: usize,
    /// A new model call began: its first answer chunk starts a new paragraph.
    pub(crate) answer_break_pending: bool,
    /// First Esc of the two that cancel a running request.
    pub(crate) cancel_armed_at: Option<std::time::Instant>,
    /// Last text yanked from the chat (`p` pastes it into the prompt).
    pub(crate) yank_register: String,
    /// One-shot status message (e.g. "3 lines yanked").
    pub(crate) notice: Option<String>,
    /// Session journal from the chat port (history, diffs).
    pub(crate) journal: Option<Arc<lazyllm_core::journal::Journal>>,
}

/// Borrow the data windows read (`window::PaneCx`) from a `Tui`, field by
/// field, so `tui.windows` can be borrowed mutably at the same time.
macro_rules! pane_cx {
    ($tui:expr) => {
        crate::window::PaneCx {
            theme: &$tui.status_bar.theme,
            activity: &$tui.activity,
            actions: &$tui.agent_actions,
            explanation: &$tui.explanation_buffer,
            journal: $tui.journal.as_deref(),
        }
    };
}
pub(crate) use pane_cx;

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
        let journal = chat_port.journal();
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
                mode_label: None,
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
            explanation_buffer: crate::window::lines::LineBuffer::default(),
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
            agent_actions: crate::window::panes::ActionLog::default(),
            windows: crate::window::Windows::default(),
            pending_messages: std::collections::VecDeque::new(),
            agent_status,
            tool_permissions,
            pending_permission_tx: None,
            permission_bar: None,
            needs_redraw: true,
            tick_count: 0,
            activity: crate::components::activity::ActivityLog::new(),
            provider_is_ollama: config.default_provider.eq_ignore_ascii_case("ollama"),
            discard_stream: false,
            answer_mark: 0,
            answer_break_pending: false,
            cancel_armed_at: None,
            yank_register: String::new(),
            notice: None,
            journal,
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

    /// Draw one frame: the base UI exactly once, then the active overlay.
    fn render(&mut self) -> io::Result<()> {
        self.sync_window_view();
        self.thinking_bar.waiting_detail = self.activity.waiting_detail();
        self.thinking_bar.cancel_armed = self.cancel_armed();
        self.terminal_manager.terminal_mut().draw(|f| {
            let areas = LayoutManager::render_main_ui(
                f,
                &mut self.input_area,
                &mut self.chat_area,
                &self.header,
                &self.status_bar,
                &mut self.thinking_bar,
                &self.agent_status,
            );
            let region = areas.overlay;
            let theme = &self.status_bar.theme;

            // Content windows sit under any legacy popup (e.g. a permission
            // prompt that arrives while one is open).
            if self.windows.is_open() {
                let cx = pane_cx!(self);
                self.windows.render(f, region, &cx);
            }

            match &self.current_view {
                View::Normal | View::Window | View::Settings | View::Watch | View::Search => {}
                View::ModelPicker => self.model_picker.render(f, region, theme),
                View::ActionMenu => {
                    self.action_menu.render(f, region, &self.global_config.ui.icons, theme)
                }
                View::McpList => self.mcp_picker.render(f, region, theme),
                View::SessionList => self.session_picker.render(f, region, theme),
                View::ShortcutEditor => {
                    let mode = self.shortcut_picker.current_mode;
                    let bindings = self.input_area.shortcut_engine.all_bindings_for_mode(mode);
                    self.shortcut_picker.render(f, region, theme, &self.status_bar.icons, &bindings);
                }
                View::ConfirmAction(tool_name) => LayoutManager::render_confirmation_popup(
                    f, region, self.pending_tool_input.as_ref(), tool_name, theme,
                ),
                View::PermissionPrompt => {
                    if let Some(ref perm_bar) = self.permission_bar {
                        perm_bar.render(f, region, theme);
                    }
                }
                View::QuitConfirm => LayoutManager::render_quit_popup(f, region, theme),
            }
        })?;
        Ok(())
    }

    // ── windows ────────────────────────────────────────────────────────────

    /// Open a content window on top; it takes the keyboard.
    pub(crate) fn open_window(&mut self, pane: impl crate::window::Pane + 'static) {
        self.windows.open(Box::new(pane));
        self.current_view = View::Window;
        self.needs_redraw = true;
    }

    /// Toggle the window of `kind`: close it if it is on top, else open
    /// the one `make` builds.
    pub(crate) fn toggle_window<P: crate::window::Pane + 'static>(
        &mut self,
        kind: crate::window::PaneKind,
        make: impl FnOnce() -> P,
    ) {
        if self.windows.top_kind() == Some(kind) {
            self.windows.close(kind);
            self.sync_window_view();
        } else {
            self.open_window(make());
        }
    }

    /// Keep `current_view` in step with the window stack: windows own the
    /// keyboard whenever no legacy popup is up.
    pub(crate) fn sync_window_view(&mut self) {
        match (self.windows.is_open(), &self.current_view) {
            (true, View::Normal) => self.current_view = View::Window,
            (false, View::Window) => self.current_view = View::Normal,
            _ => {}
        }
    }

    /// Route a key to the top window and act on what it asks.
    pub(crate) async fn window_key(&mut self, key: crossterm::event::KeyEvent) -> io::Result<bool> {
        use crate::window::Outcome;
        let outcome = {
            let cx = pane_cx!(self);
            self.windows.handle_key(key, &cx)
        };
        match outcome {
            Outcome::Ignored | Outcome::Consumed => {}
            Outcome::Close => {
                self.windows.close_top();
                self.notice = None;
            }
            Outcome::Yank { text, lines } => {
                let copied = clipboard_copy(&text).is_ok();
                let what = if lines == 1 { "1 line".to_string() } else { format!("{lines} lines") };
                self.notice = Some(if copied {
                    format!("{what} copied to clipboard")
                } else {
                    format!("{what} copied (clipboard unavailable)")
                });
                self.yank_register = text;
            }
            Outcome::Send(text) => {
                self.windows.close_top();
                self.sync_window_view();
                return handle::ui_send_message::handle_send_message(self, text).await;
            }
        }
        self.sync_window_view();
        Ok(false)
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
                AppEvent::LlmThinkingChunk(text) => {
                    if !self.discard_stream {
                        // Keep the activity indicator alive while the model reasons.
                        self.thinking_bar.record_chunk(text.len(), 0);
                        self.activity.on_reasoning(&text);
                    }
                    Ok(false)
                }
                AppEvent::AgentActivity(activity) => {
                    if !self.discard_stream {
                        match &activity {
                            lazyllm_core::events::AgentActivity::ModelCall { .. } => {
                                self.answer_mark = self.chat_area.ai_buffer_len();
                                self.answer_break_pending = true;
                            }
                            lazyllm_core::events::AgentActivity::Retract(_) => {
                                self.chat_area.truncate_ai_buffer(self.answer_mark);
                            }
                            _ => {}
                        }
                        self.activity.on_agent(activity);
                    }
                    Ok(false)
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
                self.session_picker.set_sessions(sessions);
                self.current_view = View::SessionList;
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

    /// True (after telling the user) when a request is running. Switching
    /// session or model mid-run would leave the answer in the wrong place.
    pub(crate) fn refuse_while_running(&mut self, what: &str) -> bool {
        if self.header.data.status != CallStatus::Active {
            return false;
        }
        self.chat_area.push_message(
            ChatMessageType::System,
            format!("{ICON_WARNING}{what} is not possible while a request is running: wait for it or cancel it (Esc Esc)."),
        );
        true
    }

    pub(crate) async fn switch_to_selected_session(&mut self) {
        if self.refuse_while_running("Switching session") {
            self.current_view = View::Normal;
            return;
        }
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
        if self.refuse_while_running("Creating a session") {
            return;
        }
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
        if self.refuse_while_running("Clearing the session") {
            return;
        }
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
        if self.refuse_while_running("Changing model") {
            return;
        }
        let is_ollama = provider == lazyllm_core::model::ModelProvider::Ollama;
        match self.model_ctrl.switch_model(provider, &model_name).await {
            Ok(result) => {
                self.header.data.model = result.model_name.clone();
                self.provider_is_ollama = is_ollama;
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

    /// Keep the chat's navigation state in step with the input mode: Visual
    /// mode always has a chat cursor, every other mode has none.
    pub(crate) fn sync_chat_buffer(&mut self) {
        let visual = self.input_area.input_mode() == TuiMode::Visual;
        if visual && !self.chat_area.in_buffer() {
            let kind = if std::mem::take(&mut self.input_area.visual_linewise_pending) {
                VisualKind::Line
            } else {
                VisualKind::Char
            };
            self.chat_area.enter_buffer(Some(kind));
        } else if !visual && self.chat_area.in_buffer() {
            self.chat_area.exit_buffer();
        }
    }

    /// Status hint while navigating the chat: pending keys, last notice and
    /// the cursor position, like vim's showcmd + ruler.
    fn chat_status_hint(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let pending = self.chat_area.showcmd();
        if !pending.is_empty() {
            parts.push(pending.to_string());
        }
        if let Some(notice) = &self.notice {
            parts.push(notice.clone());
        } else if self.chat_area.mode_label() == Some("CHAT") {
            parts.push("v/V/^v select · y yank · / search · Esc back".to_string());
        } else {
            parts.push("y yank · o other end · Enter actions · Esc cancel".to_string());
        }
        if let Some((line, col)) = self.chat_area.ruler() {
            parts.push(format!("{line}:{col}"));
        }
        parts.join("   ")
    }

    /// Esc was pressed once and a second Esc now cancels the request.
    pub(crate) fn cancel_armed(&self) -> bool {
        self.cancel_armed_at
            .is_some_and(|t| t.elapsed() < crate::handle::input_events::CANCEL_ARM_WINDOW)
    }

    /// Base URL of the Ollama daemon, when the active provider is Ollama.
    pub(crate) fn ollama_url(&self) -> Option<String> {
        if !self.provider_is_ollama {
            return None;
        }
        self.global_config
            .providers
            .values()
            .find(|p| p.provider_type.eq_ignore_ascii_case("ollama"))
            .map(|p| p.base_url.clone())
    }

    pub(crate) fn update_status_bar(&mut self) {
        self.sync_chat_buffer();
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
            (View::Normal, TuiMode::Visual) => self.chat_status_hint(),
            (View::Normal, TuiMode::Command) => "Enter: Execute | Esc: Cancel".to_string(),
            (View::Window, _) => self.notice.clone().unwrap_or_default(),
            (View::ModelPicker | View::ActionMenu | View::McpList, _) => {
                "Enter/Esc: Close".to_string()
            }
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
        if self.current_view == View::ModelPicker {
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
            || false
        {
            hint_text =
                "↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close".to_string();
        } else if let CallStatus::Error(_) = self.header.data.status {
            hint_text = "d: Debug Error | Esc: Clear".to_string();
        }
        self.status_bar.hint = hint_text;
        self.status_bar.mode = self.input_area.input_mode();
        self.status_bar.mode_label = self.chat_area.mode_label();
    }

    pub(crate) fn get_help_text() -> &'static str {
        "LazyLLM Help
============================================================
LazyLLM is a terminal-based interface for local LLMs.

NAVIGATION & MODES
------------------
Normal Mode (Esc):
  i: Enter Insert Mode
  v / V / Ctrl+v: Navigate the chat (char / line / block selection)
  :: Enter Command Mode
  q: Quit Application
  h: Show this Help
  Ctrl+s: Open Session Picker
  Ctrl+l: Clear Chat History
  Ctrl+k: Open Shortcut Editor
  Enter: Open Model Picker
  Esc Esc: Cancel the running request (Normal mode, no popup open;
     Esc in Insert mode or in a popup never cancels)
  T: Activity — what the current request is doing (model calls,
     reasoning, tool calls, silence and whether Ollama still answers)
  a: Agent actions — one line per tool call; Enter unfolds its output
     and diff, + / - unfold / fold all
  C: Changes — every file changed this session: list | diff, with line
     numbers. J/K or ]f [f file · n/N or ]c [c hunk · Enter list → diff

Windows (Activity, Actions, Help, tool output) — all work the same:
  Move      j k ↓ ↑ · Ctrl+d Ctrl+u half page · PgDn PgUp · g G
            (G / reaching the bottom follows new lines again)
  Sections  Tab → l next · Shift+Tab ← h previous · z zoom the focused one
  Copy      v start/stop selecting lines · y copy the selection, or the
            whole focused section when nothing is selected
  Leave     Esc (drops selection → unzooms → closes) · q closes
            the key that opened it (T, a) also closes it

Insert Mode (i):
  Enter: Send Message
  Alt+Enter: Insert New Line
  Esc: Back to Normal Mode

Chat navigation — Visual mode (v), works like Neovim:
  Move      h j k l  w b e ge  W B E gE  0 ^ $ g_
            gg G {n}G  H M L  { }  f F t T ; ,
            ]] [[ next / previous message      counts: 5j 3w 2}
  View      Ctrl+d Ctrl+u Ctrl+f Ctrl+b Ctrl+e Ctrl+y  zz zt zb
  Select    v char · V line · Ctrl+v block · o other end · gv reselect
            text objects: iw aw iW aW ip ap i\" a\" i' a' i( a( i[ a[
                          i{ a{ i< a< · im am (current message)
  Yank      y{motion} yy Y · y in visual — goes to the system clipboard
            (\"+ register prefix accepted)
  Paste     p  paste the last yank into the prompt
  Search    / type to search · n N next/prev · * # word under cursor
  Actions   Enter on a selection: Explain, Review, Copy…
  Leave     Esc (drops selection first) · q · i to type · : command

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
