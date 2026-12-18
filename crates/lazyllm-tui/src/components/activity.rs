//! Activity panel (`T`): what the current request is doing right now.
//!
//! The status line alone ("WAITING · no response 22s") cannot tell a slow
//! remote model from a hung local daemon. This log records every step of the
//! request (model calls, reasoning, answer, tool calls and results, retries,
//! cancellation), keeps the live reasoning text, and, when the stream goes
//! silent, checks whether the Ollama daemon itself still answers.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lazyllm_core::events::AgentActivity;
use lazyllm_core::theme::Theme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use crate::components::popup::{PopupFrame, PopupSize, style};

const MAX_ENTRIES: usize = 300;
const MAX_THINKING_BYTES: usize = 24_000;
/// Silence after which the daemon is probed, and how often it is re-probed.
const PROBE_AFTER: Duration = Duration::from_secs(8);
const PROBE_EVERY: Duration = Duration::from_secs(15);
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Request sent, nothing received yet for this model call.
    AwaitingFirstToken,
    Reasoning,
    Writing,
    /// The model finished a call that asked for tools.
    ToolsRequested,
    RunningTools,
    Done,
    Cancelled,
    Failed,
}

impl Phase {
    pub fn is_live(self) -> bool {
        !matches!(self, Phase::Idle | Phase::Done | Phase::Cancelled | Phase::Failed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Info,
    Model,
    Reasoning,
    Answer,
    Tool,
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
struct Entry {
    at: Duration,
    kind: Kind,
    text: String,
}

/// Result of checking whether the local daemon answers HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Unknown,
    Pending,
    Up(Duration),
    Down(String),
}

pub struct ActivityLog {
    started: Option<Instant>,
    finished: Option<Instant>,
    model: String,
    phase: Phase,
    entries: VecDeque<Entry>,
    reasoning: String,
    reasoning_chars: usize,
    answer_chars: usize,
    model_calls: usize,
    last_event: Option<Instant>,
    /// `host:port` of a plain-HTTP Ollama daemon to probe, if any.
    probe_addr: Option<String>,
    probe: Arc<Mutex<Probe>>,
    probe_at: Option<Instant>,
    /// Rows scrolled up from the bottom of the timeline.
    pub scroll: usize,
}

impl Default for ActivityLog {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityLog {
    pub fn new() -> Self {
        Self {
            started: None,
            finished: None,
            model: String::new(),
            phase: Phase::Idle,
            entries: VecDeque::new(),
            reasoning: String::new(),
            reasoning_chars: 0,
            answer_chars: 0,
            model_calls: 0,
            last_event: None,
            probe_addr: None,
            probe: Arc::new(Mutex::new(Probe::Unknown)),
            probe_at: None,
            scroll: 0,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn has_history(&self) -> bool {
        self.started.is_some()
    }

    // ── recording ──────────────────────────────────────────────────────────

    /// A new request starts: the previous log is replaced.
    pub fn begin(&mut self, model: &str, ollama_url: Option<&str>) {
        *self = Self {
            probe_addr: ollama_url.and_then(http_host_port),
            ..Self::new()
        };
        let now = Instant::now();
        self.started = Some(now);
        self.last_event = Some(now);
        self.model = model.to_string();
        self.phase = Phase::AwaitingFirstToken;
        self.push(Kind::Info, format!("request sent to {model}"));
    }

    pub fn on_reasoning(&mut self, text: &str) {
        if !self.phase.is_live() {
            return;
        }
        if self.phase != Phase::Reasoning {
            self.push(Kind::Reasoning, "reasoning…".into());
            self.phase = Phase::Reasoning;
        }
        self.reasoning_chars += text.chars().count();
        self.reasoning.push_str(text);
        if self.reasoning.len() > MAX_THINKING_BYTES {
            let mut cut = self.reasoning.len() - MAX_THINKING_BYTES / 2;
            while !self.reasoning.is_char_boundary(cut) {
                cut += 1;
            }
            self.reasoning.drain(..cut);
        }
        self.touch();
    }

    pub fn on_answer(&mut self, text: &str) {
        if !self.phase.is_live() {
            return;
        }
        if self.phase != Phase::Writing {
            self.push(Kind::Answer, "writing answer…".into());
            self.phase = Phase::Writing;
        }
        self.answer_chars += text.chars().count();
        self.touch();
    }

    pub fn on_agent(&mut self, activity: AgentActivity) {
        if !self.phase.is_live() {
            return;
        }
        match activity {
            AgentActivity::ModelCall { iteration, messages, tools, thinking, reuse } => {
                self.model_calls = iteration + 1;
                let think = if thinking { " · reasoning on" } else { "" };
                let cache = match reuse {
                    None => String::new(),
                    Some(r) => match r.changed_at {
                        None => format!(" · prompt {}% cached", r.percent()),
                        Some(i) => format!(" · prompt {}% cached (changed at msg {i})", r.percent()),
                    },
                };
                self.push(
                    Kind::Model,
                    format!("model call #{} · {messages} msgs · {tools} tools{think}{cache}", iteration + 1),
                );
                self.phase = Phase::AwaitingFirstToken;
            }
            AgentActivity::ModelDone { iteration, finish_reason, content_chars, thinking_chars, tool_calls } => {
                let mut parts = vec![format!("{} answer", human_chars(content_chars))];
                if thinking_chars > 0 {
                    parts.push(format!("{} reasoning", human_chars(thinking_chars)));
                }
                if tool_calls > 0 {
                    parts.push(format!("{tool_calls} tool call{}", if tool_calls == 1 { "" } else { "s" }));
                }
                if let Some(reason) = finish_reason.filter(|r| !r.is_empty()) {
                    parts.push(format!("finish: {reason}"));
                }
                self.push(Kind::Model, format!("call #{} done · {}", iteration + 1, parts.join(" · ")));
                if tool_calls > 0 {
                    self.phase = Phase::ToolsRequested;
                }
            }
            AgentActivity::ToolCalls(calls) => {
                for (name, args) in calls {
                    let text = if args.is_empty() { format!("→ {name}") } else { format!("→ {name}  {args}") };
                    self.push(Kind::Tool, text);
                }
                self.phase = Phase::ToolsRequested;
            }
            AgentActivity::Retract(why) => {
                self.push(Kind::Warn, format!("reply discarded: {why}"));
                self.answer_chars = 0;
            }
            AgentActivity::Note(note) => self.push(Kind::Warn, note),
        }
        self.touch();
    }

    pub fn on_tools_running(&mut self, running: bool) {
        if !self.phase.is_live() {
            return;
        }
        if running {
            self.phase = Phase::RunningTools;
        }
        self.touch();
    }

    pub fn on_tool_result(&mut self, name: &str, is_error: bool, duration_ms: u64, output: &str) {
        if !self.phase.is_live() {
            return;
        }
        let first = output.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        let first: String = first.chars().take(100).collect();
        let (kind, mark) = if is_error { (Kind::Error, "✗") } else { (Kind::Ok, "✓") };
        let time = format_duration(Duration::from_millis(duration_ms));
        let text = if first.is_empty() {
            format!("{mark} {name} · {time}")
        } else {
            format!("{mark} {name} · {time} · {first}")
        };
        self.push(kind, text);
        self.touch();
    }

    pub fn on_end(&mut self, input_tokens: u32, output_tokens: u32) {
        if !self.phase.is_live() {
            return;
        }
        self.push(Kind::Ok, format!("done · {input_tokens} in / {output_tokens} out tokens"));
        self.finish(Phase::Done);
    }

    pub fn on_cancel(&mut self) {
        if self.phase.is_live() {
            self.push(Kind::Warn, "cancelled by user".into());
            self.finish(Phase::Cancelled);
        }
    }

    pub fn on_error(&mut self, message: &str) {
        if self.phase.is_live() {
            self.push(Kind::Error, format!("error: {message}"));
            self.finish(Phase::Failed);
        }
    }

    fn finish(&mut self, phase: Phase) {
        self.phase = phase;
        self.finished = Some(Instant::now());
        self.scroll = 0;
    }

    fn touch(&mut self) {
        self.last_event = Some(Instant::now());
    }

    fn push(&mut self, kind: Kind, text: String) {
        let at = self.started.map(|s| s.elapsed()).unwrap_or_default();
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { at, kind, text });
    }

    // ── liveness ───────────────────────────────────────────────────────────

    /// Time since anything arrived, while the request is live.
    pub fn silence(&self) -> Option<Duration> {
        if !self.phase.is_live() {
            return None;
        }
        self.last_event.map(|t| t.elapsed())
    }

    pub fn probe(&self) -> Probe {
        self.probe.lock().map(|p| p.clone()).unwrap_or(Probe::Unknown)
    }

    /// Called every tick: when the stream has been silent for a while, check
    /// (in the background) whether the daemon still answers. Returns true
    /// when something visible changed.
    pub fn tick(&mut self) -> bool {
        let Some(addr) = self.probe_addr.clone() else { return false };
        let silent = self.silence().is_some_and(|s| s >= PROBE_AFTER)
            // Tools run locally; a silent stream then says nothing about the model.
            && self.phase != Phase::RunningTools;
        if !silent {
            return false;
        }
        if self.probe_at.is_some_and(|t| t.elapsed() < PROBE_EVERY) {
            return false;
        }
        self.probe_at = Some(Instant::now());
        if let Ok(mut p) = self.probe.lock() {
            if *p != Probe::Pending {
                *p = Probe::Pending;
            }
        }
        let slot = Arc::clone(&self.probe);
        tokio::spawn(async move {
            let result = probe_ollama(&addr).await;
            if let Ok(mut p) = slot.lock() {
                *p = result;
            }
        });
        true
    }

    /// Short explanation of a silence, for the status line.
    pub fn waiting_detail(&self) -> String {
        let what = match self.phase {
            Phase::AwaitingFirstToken if self.model_calls > 1 => "waiting for the model's next step",
            Phase::AwaitingFirstToken => "waiting for the first token (model loading or queued)",
            Phase::Reasoning => "reasoning paused",
            Phase::Writing => "answer paused (may be writing a tool call)",
            Phase::ToolsRequested => "preparing tools",
            Phase::RunningTools => "running tools",
            _ => "",
        };
        let probe = match self.probe() {
            Probe::Up(rtt) => format!(" · ollama up ({})", format_duration(rtt)),
            Probe::Down(_) => " · ollama NOT responding".to_string(),
            Probe::Pending => " · checking ollama…".to_string(),
            Probe::Unknown => String::new(),
        };
        format!("{what}{probe} · T details")
    }

    // ── rendering ──────────────────────────────────────────────────────────

    pub fn render(&self, f: &mut Frame, region: Rect, theme: &Theme) -> u16 {
        let inner = PopupFrame::new("Activity")
            .size(PopupSize::Large)
            .with_hint("j/k scroll · Esc close")
            .render(f, region, theme);
        if inner.height < 4 {
            return inner.height;
        }

        let show_reasoning = !self.reasoning.is_empty();
        let summary_rows = 3u16;
        let reasoning_rows = if show_reasoning { (inner.height / 3).max(4) } else { 0 };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(summary_rows),
                Constraint::Min(1),
                Constraint::Length(reasoning_rows),
            ])
            .split(inner);

        f.render_widget(Paragraph::new(self.summary_lines(theme)).style(style::base(theme)), chunks[0]);
        self.render_timeline(f, chunks[1], theme);
        if show_reasoning {
            self.render_reasoning(f, chunks[2], theme);
        }
        chunks[1].height
    }

    fn summary_lines(&self, theme: &Theme) -> Vec<Line<'static>> {
        let Some(started) = self.started else {
            return vec![Line::styled("No request yet.", style::muted(theme))];
        };
        let elapsed = self.finished.unwrap_or_else(Instant::now).duration_since(started);
        let (label, color) = match self.phase {
            Phase::AwaitingFirstToken => ("WAITING", theme.bar_runtime()),
            Phase::Reasoning => ("REASONING", theme.warning()),
            Phase::Writing => ("WRITING", theme.warning()),
            Phase::ToolsRequested | Phase::RunningTools => ("TOOLS", theme.warning()),
            Phase::Done => ("DONE", theme.success()),
            Phase::Cancelled => ("CANCELLED", theme.fg_dim()),
            Phase::Failed => ("FAILED", theme.error()),
            Phase::Idle => ("IDLE", theme.fg_dim()),
        };
        let mut first = vec![
            Span::styled(format!(" {label} "), Style::default().fg(theme.background()).bg(color).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {}", self.model), style::accent(theme)),
            Span::styled(format!("  {}", format_duration(elapsed)), style::muted(theme)),
        ];
        if self.model_calls > 0 {
            first.push(Span::styled(format!(" · {} model calls", self.model_calls), style::muted(theme)));
        }

        let mut second = vec![Span::styled(
            format!(
                " received: {} answer · {} reasoning",
                human_chars(self.answer_chars),
                human_chars(self.reasoning_chars)
            ),
            style::muted(theme),
        )];
        if let Some(silence) = self.silence() {
            let s = format!(" · last data {} ago", format_duration(silence));
            let st = if silence >= PROBE_AFTER { Style::default().fg(theme.bar_runtime()) } else { style::muted(theme) };
            second.push(Span::styled(s, st));
        }

        let third = match (self.phase.is_live(), self.probe(), self.probe_addr.is_some()) {
            (true, Probe::Up(rtt), _) => Line::styled(
                format!(" ollama daemon answers ({}) — your system is fine; the model is slow or queued", format_duration(rtt)),
                Style::default().fg(theme.success()),
            ),
            (true, Probe::Down(err), _) => Line::styled(
                format!(" ollama daemon does NOT answer ({err}) — the local side is stuck; Esc to cancel"),
                Style::default().fg(theme.error()),
            ),
            (true, Probe::Pending, _) => Line::styled(" checking the ollama daemon…", style::muted(theme)),
            (true, Probe::Unknown, true) => Line::styled(
                format!(" the daemon is checked after {}s of silence", PROBE_AFTER.as_secs()),
                style::dim(theme),
            ),
            _ => Line::default(),
        };
        vec![Line::from(first), Line::from(second), third]
    }

    fn render_timeline(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let visible = area.height as usize;
        let total = self.entries.len();
        let scroll = self.scroll.min(total.saturating_sub(visible));
        let end = total - scroll;
        let start = end.saturating_sub(visible);
        let lines: Vec<Line> = self
            .entries
            .iter()
            .skip(start)
            .take(end - start)
            .map(|e| {
                let color = match e.kind {
                    Kind::Info | Kind::Answer => theme.foreground(),
                    Kind::Model => theme.fg_ai(),
                    Kind::Reasoning => theme.fg_dim(),
                    Kind::Tool => theme.warning(),
                    Kind::Ok => theme.success(),
                    Kind::Warn => theme.bar_runtime(),
                    Kind::Error => theme.error(),
                };
                Line::from(vec![
                    Span::styled(format!("{:>7} ", format_duration(e.at)), style::dim(theme)),
                    Span::styled(e.text.clone(), Style::default().fg(color)),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines).style(style::base(theme)), area);
    }

    fn render_reasoning(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let width = area.width.max(1) as usize;
        let body_rows = area.height.saturating_sub(1) as usize;
        // Wrap only the tail that can be shown.
        let mut rows: Vec<String> = Vec::new();
        'outer: for line in self.reasoning.lines().rev() {
            let chars: Vec<char> = line.chars().collect();
            let mut chunks: Vec<String> = chars.chunks(width).map(|c| c.iter().collect()).collect();
            if chunks.is_empty() {
                chunks.push(String::new());
            }
            for c in chunks.into_iter().rev() {
                if rows.len() >= body_rows {
                    break 'outer;
                }
                rows.push(c);
            }
        }
        rows.reverse();
        let mut lines = vec![Line::styled(
            format!("─ reasoning ({}) ", human_chars(self.reasoning_chars)),
            style::dim(theme),
        )];
        lines.extend(
            rows.into_iter()
                .map(|r| Line::styled(r, Style::default().fg(theme.fg_dim()).add_modifier(Modifier::ITALIC))),
        );
        f.render_widget(Paragraph::new(lines).style(style::base(theme)).wrap(Wrap { trim: false }), area);
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.entries.len();
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
    }
}

/// `http://host:port/...` → `host:port` (plain HTTP only; https is skipped).
fn http_host_port(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(if host.contains(':') { host.to_string() } else { format!("{host}:80") })
}

/// `GET /api/version` over a raw TCP connection, with a short timeout.
async fn probe_ollama(addr: &str) -> Probe {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let started = Instant::now();
    let attempt = async {
        let mut stream = tokio::net::TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
        let req = format!("GET /api/version HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        let mut buf = [0u8; 32];
        let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
        let head = String::from_utf8_lossy(&buf[..n]);
        if head.starts_with("HTTP/") && head.contains(" 200") {
            Ok(())
        } else {
            Err(head.lines().next().unwrap_or("no reply").to_string())
        }
    };
    match tokio::time::timeout(PROBE_TIMEOUT, attempt).await {
        Ok(Ok(())) => Probe::Up(started.elapsed()),
        Ok(Err(e)) => Probe::Down(e),
        Err(_) => Probe::Down(format!("no reply in {}s", PROBE_TIMEOUT.as_secs())),
    }
}

fn human_chars(n: usize) -> String {
    if n >= 1000 {
        format!("{:.1}k chars", n as f64 / 1000.0)
    } else {
        format!("{n} chars")
    }
}

fn format_duration(d: Duration) -> String {
    let secs = d.as_secs_f64();
    if secs < 1.0 {
        format!("{}ms", d.as_millis())
    } else if secs < 60.0 {
        format!("{secs:.1}s")
    } else {
        format!("{}m{:02}s", d.as_secs() / 60, d.as_secs() % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_follow_the_request() {
        let mut log = ActivityLog::new();
        log.begin("kimi:cloud", None);
        assert_eq!(log.phase(), Phase::AwaitingFirstToken);
        log.on_agent(AgentActivity::ModelCall { iteration: 0, messages: 3, tools: 5, thinking: true, reuse: None });
        log.on_reasoning("let me think");
        assert_eq!(log.phase(), Phase::Reasoning);
        log.on_answer("hi");
        assert_eq!(log.phase(), Phase::Writing);
        log.on_agent(AgentActivity::ToolCalls(vec![("read_file".into(), "path=a.rs".into())]));
        log.on_tools_running(true);
        assert_eq!(log.phase(), Phase::RunningTools);
        log.on_tool_result("read_file", false, 12, "fn main() {}");
        log.on_agent(AgentActivity::ModelCall { iteration: 1, messages: 5, tools: 5, thinking: true, reuse: None });
        assert_eq!(log.phase(), Phase::AwaitingFirstToken);
        assert!(log.waiting_detail().starts_with("waiting for the model's next step"));
        log.on_end(10, 20);
        assert_eq!(log.phase(), Phase::Done);
        assert!(log.silence().is_none());
        // Late events after the end are ignored.
        log.on_answer("late");
        assert_eq!(log.answer_chars, 2);
    }

    #[test]
    fn cancel_freezes_the_log() {
        let mut log = ActivityLog::new();
        log.begin("m", None);
        log.on_cancel();
        assert_eq!(log.phase(), Phase::Cancelled);
        log.on_reasoning("late");
        assert!(log.reasoning.is_empty());
    }

    #[test]
    fn reasoning_buffer_is_bounded() {
        let mut log = ActivityLog::new();
        log.begin("m", None);
        for _ in 0..2000 {
            log.on_reasoning("ñandú pensando ");
        }
        assert!(log.reasoning.len() <= MAX_THINKING_BYTES);
    }

    #[test]
    fn probe_address_only_for_plain_http() {
        assert_eq!(http_host_port("http://localhost:11434"), Some("localhost:11434".into()));
        assert_eq!(http_host_port("http://box/api"), Some("box:80".into()));
        assert_eq!(http_host_port("https://ollama.com"), None);
    }

    #[tokio::test]
    async fn probe_reports_a_closed_port_as_down() {
        // Port 9 (discard) is essentially never listening on localhost.
        assert!(matches!(probe_ollama("127.0.0.1:9").await, Probe::Down(_)));
    }

    #[test]
    fn renders_without_panicking() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut log = ActivityLog::new();
        log.begin("qwen3:4b", Some("http://localhost:11434"));
        log.on_reasoning("step one\nstep two");
        log.on_agent(AgentActivity::ToolCalls(vec![("grep".into(), "pattern=foo".into())]));
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| {
            log.render(f, f.area(), &Theme::default());
        })
        .unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Activity"));
        assert!(screen.contains("grep"));
        assert!(screen.contains("reasoning"));
    }
}
