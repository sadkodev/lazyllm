//! Screen layout: the base UI is drawn exactly once per frame, then at most
//! one overlay is drawn on top inside `MainAreas::overlay`.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::popup::{PopupFrame, PopupSize, style};
use super::{AgentStatus, ChatArea, Header, InputArea, StatusBar, ThinkingBar};
use lazyllm_core::theme::Theme;

/// Rects produced by the base layout that overlays need.
#[derive(Debug, Clone, Copy)]
pub struct MainAreas {
    /// Region overlays may cover: header + chat. Popups never hide the
    /// input line, the thinking bar or the status bar.
    pub overlay: Rect,
}

pub struct LayoutManager;

impl LayoutManager {
    /// Draw the base UI (header, chat, agent pipeline row, thinking bar,
    /// input, status bar).
    pub fn render_main_ui(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        agent_status: &AgentStatus,
    ) -> MainAreas {
        let pipeline_rows = if agent_status.is_active { 1 } else { 0 };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(super::header::HEADER_ROWS),  // Header
                Constraint::Min(1),                              // Chat
                Constraint::Length(pipeline_rows),               // Agent pipeline
                Constraint::Length(1),                           // Thinking bar
                Constraint::Length(input_area.desired_height()), // Input
                Constraint::Length(1),                           // Status bar
            ])
            .split(f.area());

        header.render(f, chunks[0]);
        chat_area.render(f, chunks[1]);
        if pipeline_rows > 0 {
            agent_status.render(f, chunks[2]);
        }
        thinking_bar.render(f, chunks[3]);
        input_area.render(f, chunks[4]);
        status_bar.render(f, chunks[5]);

        MainAreas { overlay: chunks[0].union(chunks[1]) }
    }

    /// Confirmation popup for tool execution.
    pub fn render_confirmation_popup(
        f: &mut Frame,
        region: Rect,
        pending_input: Option<&String>,
        tool_name: &str,
        theme: &Theme,
    ) {
        let body = pending_input.map(String::as_str).unwrap_or("No additional parameters.");
        let rows = (body.lines().count() as u16).clamp(1, 12);
        let title = format!("Run {}?", tool_name);
        let inner = PopupFrame::new(&title)
            .size(PopupSize::Small)
            .content_rows(rows)
            .with_hint("y approve · n block · Esc cancel")
            .render(f, region, theme);

        let paragraph = Paragraph::new(body)
            .wrap(Wrap { trim: false })
            .style(if pending_input.is_some() { style::base(theme) } else { style::dim(theme) });
        f.render_widget(paragraph, inner);
    }

    /// "Quit?" confirmation.
    pub fn render_quit_popup(f: &mut Frame, region: Rect, theme: &Theme) {
        let inner = PopupFrame::new("Quit LazyLLM?")
            .size(PopupSize::Small)
            .content_rows(1)
            .with_hint("y quit · n/Esc cancel")
            .render(f, region, theme);
        f.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(
                "Are you sure you want to quit?",
                style::base(theme),
            )]))
            .alignment(Alignment::Center),
            inner,
        );
    }
}
