use crate::icons::ICON_SUCCESS;
use rand::Rng;
use lazyllm_core::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::time::Instant;


const THINKING_TEXT: &str = "THINKING...";
const TOOL_TEXT: &str = "EXECUTING TOOL...";
const GLYPHS: &[char] = &[
    '▓', '▒', '░', '█', '▄', '▀', '■', '□', '▪', '▫', '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇',
    '⠏', '⚡', '⚙', '🌀', '⌛',
];

const TOOL_TIMEOUT_SECS: u64 = 120;

#[derive(Debug, Clone, PartialEq)]
pub enum ModelState {
    Idle,
    Active,
    Waiting,
    StreamError { message: String, elapsed: f64 },
    ToolError { tool_name: String, message: String, elapsed: f64 },
    TokenLimit { used: u64, max: u64 },
    ToolTimeout { tool_name: String, elapsed: f64 },
}

impl Default for ModelState {
    fn default() -> Self {
        ModelState::Idle
    }
}

pub struct ThinkingBar {
    pub theme: Theme,
    pub is_active: bool,
    pub tool_active: bool,
    pub model_state: ModelState,
    pub search_query: Option<String>,
    animation_tick: usize,
    /// When the current LLM request started
    pub request_start: Option<Instant>,
    /// When the last chunk was received
    pub last_chunk_at: Option<Instant>,
    /// When the current tool execution started
    pub tool_start: Option<Instant>,
    /// Name of currently executing tool
    pub tool_name: Option<String>,
    /// Debug metrics visible in status bar
    pub debug_info: Option<String>,
    /// Why the stream is silent (from the activity log), shown in WAITING.
    pub waiting_detail: String,
    /// One Esc was pressed; the next one cancels.
    pub cancel_armed: bool,
    /// Total raw bytes received (including thinking tags, formatting)
    pub raw_bytes: usize,
    /// Total visible characters sent to chat buffer
    pub visible_chars: usize,
    /// Number of chunks received in current request
    pub chunk_count: usize,
}

impl Default for ThinkingBar {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            is_active: false,
            tool_active: false,
            model_state: ModelState::Idle,
            search_query: None,
            animation_tick: 0,
            request_start: None,
            last_chunk_at: None,
            tool_start: None,
            tool_name: None,
            debug_info: None,
            waiting_detail: String::new(),
            cancel_armed: false,
            raw_bytes: 0,
            visible_chars: 0,
            chunk_count: 0,
        }
    }
}

impl ThinkingBar {
    pub fn new(theme: Theme) -> Self {
        Self { theme, ..Self::default() }
    }

    pub fn start_request(&mut self) {
        self.request_start = Some(Instant::now());
        self.last_chunk_at = None;
        self.model_state = ModelState::Active;
        self.is_active = true;
        self.raw_bytes = 0;
        self.visible_chars = 0;
        self.chunk_count = 0;
    }

    pub fn record_chunk(&mut self, raw_len: usize, visible_len: usize) {
        self.last_chunk_at = Some(Instant::now());
        self.raw_bytes += raw_len;
        self.visible_chars += visible_len;
        self.chunk_count += 1;
        if matches!(self.model_state, ModelState::Waiting) {
            self.model_state = ModelState::Active;
        }
    }

    pub fn end_request(&mut self) {
        self.request_start = None;
        self.last_chunk_at = None;
        self.model_state = ModelState::Idle;
        self.is_active = false;
        self.raw_bytes = 0;
        self.visible_chars = 0;
        self.chunk_count = 0;
    }

    pub fn start_tool(&mut self, name: &str) {
        self.tool_start = Some(Instant::now());
        self.tool_name = Some(name.to_string());
        self.tool_active = true;
    }

    pub fn end_tool(&mut self) {
        self.tool_start = None;
        self.tool_name = None;
        self.tool_active = false;
    }

    fn elapsed_secs(&self) -> Option<f64> {
        self.request_start.map(|s| s.elapsed().as_secs_f64())
    }

    fn tool_elapsed_secs(&self) -> Option<f64> {
        self.tool_start.map(|s| s.elapsed().as_secs_f64())
    }

    fn waiting_secs(&self) -> Option<f64> {
        self.last_chunk_at.map(|t| t.elapsed().as_secs_f64())
    }

    fn format_duration(secs: f64) -> String {
        if secs < 60.0 {
            format!("{:.1}s", secs)
        } else if secs < 3600.0 {
            let m = (secs / 60.0) as u64;
            let s = (secs % 60.0) as u64;
            format!("{}m{:02}s", m, s)
        } else {
            let h = (secs / 3600.0) as u64;
            let m = ((secs % 3600.0) / 60.0) as u64;
            format!("{}h{:02}m", h, m)
        }
    }

    fn render_rate(&self) -> Option<String> {
        let elapsed = self.elapsed_secs()?;
        if elapsed < 0.5 || self.visible_chars == 0 {
            return None;
        }
        let rate = self.visible_chars as f64 / elapsed;
        Some(format!("{:.0}c/s", rate))
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(26)])
            .split(area);

        let mut spans: Vec<Span> = Vec::new();

        match &self.model_state {
            ModelState::Idle => {
                if self.tool_active {
                    let tool_name = self.tool_name.as_deref().unwrap_or("tool");
                    let elapsed = self.tool_elapsed_secs().map(|e| Self::format_duration(e)).unwrap_or_default();
                    spans.push(Span::styled(
                        format!("{} {} ", ICON_SUCCESS, tool_name),
                        Style::default().fg(self.theme.warning()),
                    ));
                    spans.push(Span::styled(format!("({})", elapsed), Style::default().fg(self.theme.fg_dim())));
                }
            }
            ModelState::Active => {
                spans.push(Span::styled(
                    self.get_animated_text(),
                    Style::default().fg(self.theme.warning()),
                ));
                if let Some(elapsed) = self.elapsed_secs() {
                    spans.push(Span::styled(
                        format!(" ({})", Self::format_duration(elapsed)),
                        Style::default().fg(self.theme.fg_dim()),
                    ));
                }
                if let Some(rate) = self.render_rate() {
                    spans.push(Span::styled(
                        format!(" {}", rate),
                        Style::default().fg(self.theme.fg_dim()),
                    ));
                }
            }
            ModelState::Waiting => {
                spans.push(Span::styled("WAITING", Style::default().fg(self.theme.bar_runtime())));
                if let Some(elapsed) = self.elapsed_secs() {
                    spans.push(Span::styled(
                        format!(" ({})", Self::format_duration(elapsed)),
                        Style::default().fg(self.theme.fg_dim()),
                    ));
                }
                let silent = self.waiting_secs().or_else(|| self.elapsed_secs());
                if let Some(wait) = silent {
                    spans.push(Span::styled(
                        format!(" · silent {}", Self::format_duration(wait)),
                        Style::default().fg(self.theme.bar_runtime()),
                    ));
                }
                if !self.waiting_detail.is_empty() {
                    spans.push(Span::styled(
                        format!(" · {}", self.waiting_detail),
                        Style::default().fg(self.theme.fg_dim()),
                    ));
                }
            }
            ModelState::StreamError { message, elapsed } => {
                let short: String = message.chars().take(40).collect();
                spans.push(Span::styled("ERROR", Style::default().fg(self.theme.error())));
                spans.push(Span::styled(
                    format!(": {} ", short),
                    Style::default().fg(self.theme.error()),
                ));
                spans.push(Span::styled(
                    format!("({})", Self::format_duration(*elapsed)),
                    Style::default().fg(self.theme.fg_dim()),
                ));
            }
            ModelState::ToolError { tool_name, message, elapsed } => {
                let short: String = message.chars().take(30).collect();
                spans.push(Span::styled(
                    format!("{} ", ICON_SUCCESS),
                    Style::default().fg(self.theme.error()),
                ));
                spans.push(Span::styled(
                    format!("{}: {} ", tool_name, short),
                    Style::default().fg(self.theme.error()),
                ));
                spans.push(Span::styled(
                    format!("({})", Self::format_duration(*elapsed)),
                    Style::default().fg(self.theme.fg_dim()),
                ));
            }
            ModelState::TokenLimit { used, max } => {
                spans.push(Span::styled("TOKENS EXHAUSTED", Style::default().fg(self.theme.error()).add_modifier(Modifier::BOLD)));
                spans.push(Span::styled(
                    format!(" {}/{}", used, max),
                    Style::default().fg(self.theme.fg_dim()),
                ));
            }
            ModelState::ToolTimeout { tool_name, elapsed } => {
                spans.push(Span::styled("TIMEOUT", Style::default().fg(self.theme.error())));
                spans.push(Span::styled(
                    format!(" {} ", tool_name),
                    Style::default().fg(self.theme.error()),
                ));
                spans.push(Span::styled(
                    format!("({})", Self::format_duration(*elapsed)),
                    Style::default().fg(self.theme.fg_dim()),
                ));
            }
        }

        let status_paragraph =
            Paragraph::new(Line::from(spans)).alignment(Alignment::Left);
        f.render_widget(status_paragraph, chunks[0]);

        // Right side: hints or debug info
        // Only offer "cancel" while there is something to cancel; general
        // key hints live in the status bar.
        let busy = self.is_active || self.tool_active;
        let (right_text, right_style): (&str, Style) = match self.debug_info {
            Some(ref debug) => (debug, Style::default().fg(self.theme.fg_dim())),
            None if busy && self.cancel_armed => (
                "Esc again to cancel ",
                Style::default().fg(self.theme.warning()).add_modifier(Modifier::BOLD),
            ),
            None if busy => ("T activity · Esc Esc cancel ", Style::default().fg(self.theme.fg_dim())),
            None => ("", Style::default()),
        };

        let hints = Span::styled(right_text, right_style);
        let hints_paragraph = Paragraph::new(hints).alignment(Alignment::Right);
        f.render_widget(hints_paragraph, chunks[1]);
    }

    pub fn tick(&mut self) -> bool {
        if matches!(self.model_state, ModelState::Active) {
            self.animation_tick = self.animation_tick.wrapping_add(1);
        }

        // Check for waiting state: active but no chunk for >3 seconds
        if self.is_active && matches!(self.model_state, ModelState::Active) {
            if let Some(last) = self.last_chunk_at {
                if last.elapsed().as_secs() >= 3 {
                    self.model_state = ModelState::Waiting;
                }
            } else if let Some(start) = self.request_start {
                if start.elapsed().as_secs() >= 3 {
                    self.model_state = ModelState::Waiting;
                }
            }
        }

        // Check for tool timeout
        if self.tool_active {
            if let Some(tool_start) = self.tool_start {
                if tool_start.elapsed().as_secs() >= TOOL_TIMEOUT_SECS {
                    let tool_name = self.tool_name.clone().unwrap_or_else(|| "tool".to_string());
                    let elapsed = tool_start.elapsed().as_secs_f64();
                    self.model_state = ModelState::ToolTimeout { tool_name, elapsed };
                    self.end_tool();
                    return true;
                }
            }
        }
        false
    }

    fn get_animated_text(&self) -> String {
        let mut rng = rand::thread_rng();
        THINKING_TEXT
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if self.animation_tick.wrapping_sub(i * 2) % 20 < 5 {
                    GLYPHS[rng.gen_range(0..GLYPHS.len())]
                } else {
                    c
                }
            })
            .collect()
    }

    fn get_glitch_text(&self, text: &str) -> String {
        let mut rng = rand::thread_rng();
        text.chars()
            .enumerate()
            .map(|(_, c)| {
                if rng.gen_bool(0.15) {
                    GLYPHS[rng.gen_range(0..GLYPHS.len())]
                } else {
                    c
                }
            })
            .collect()
    }
}
