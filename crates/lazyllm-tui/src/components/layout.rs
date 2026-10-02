use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, List, ListItem, ListDirection, Paragraph, Wrap},
};

use std::borrow::Cow;

use super::{ChatArea, Header, InputArea, StatusBar, ThinkingBar};
use super::popup::{PopupFrame, ScrollableContent};
use lazyllm_core::theme::Theme;

pub struct LayoutManager;

impl LayoutManager {
    pub fn render_main_ui(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        _chat_width: u16,
    ) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // Header
                Constraint::Min(1),    // Chat
                Constraint::Length(1), // Thinking Bar
                Constraint::Length(input_area.desired_height()), // Input
                Constraint::Length(1), // Status Bar
            ])
            .split(f.area());

        header.render(f, chunks[0]);
        chat_area.render(f, chunks[1]);
        thinking_bar.render(f, chunks[2]);
        input_area.render(f, chunks[3]);
        status_bar.render(f, chunks[4]);
    }

    /// Render the help screen as a scrollable popup (was fullscreen).
    pub fn render_help_screen(f: &mut Frame, help_text: &str, input_rows: u16, scroll_offset: usize, theme: &Theme) {
        let inner = PopupFrame::new("Help")
            .with_hint(" j/k: Scroll | Esc: Close ")
            .render(f, f.area(), input_rows, theme);

        let total_lines = help_text.lines().count();
        ScrollableContent::render(f, inner, help_text, scroll_offset, theme);

        let _ = total_lines; // caller uses handle_key for bounds
    }

    /// Render a secondary view popup (explanation, shell output, generic info).
    /// Content is scrollable.
    pub fn render_secondary_view(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        title: &str,
        content: &str,
        scroll_offset: usize,
        theme: &Theme,
    ) {
        Self::render_main_ui(
            f,
            input_area,
            chat_area,
            header,
            status_bar,
            thinking_bar,
            f.area().width,
        );

        let input_rows = input_area.desired_height() + 3;
        let inner = PopupFrame::new(title)
            .with_hint(" j/k: Scroll | Esc: Close ")
            .render(f, f.area(), input_rows, theme);

        ScrollableContent::render(f, inner, content, scroll_offset, theme);
    }

    /// Convenience wrapper for generic "Info" popups (delegates to secondary view).
    pub fn render_with_popup(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        popup_content: &str,
        theme: &Theme,
    ) {
        Self::render_secondary_view(
            f,
            input_area,
            chat_area,
            header,
            status_bar,
            thinking_bar,
            "Info",
            popup_content,
            0,
            theme,
        );
    }

    /// Agent action popup — shows a tail-mode list inside the canonical frame.
    pub fn render_agent_action_popup(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        content: &str,
        theme: &Theme,
    ) {
        Self::render_main_ui(
            f, input_area, chat_area, header, status_bar, thinking_bar,
            f.area().width,
        );

        let input_rows = input_area.desired_height() + 3;
        let inner = PopupFrame::new("Agent Actions")
            .with_hint(" Esc: Close ")
            .render(f, f.area(), input_rows, theme);

        let inner_width = inner.width as usize;
        let visible_lines = inner.height as usize;

        // Pre-wrap long lines so nothing overflows
        let safe_width = inner_width.max(1);
        let wrapped: Vec<Cow<str>> = content
            .lines()
            .flat_map(|line| {
                if line.len() <= safe_width {
                    vec![Cow::Borrowed(line)]
                } else {
                    let mut parts = Vec::new();
                    let mut remaining = line;
                    while !remaining.is_empty() {
                        let boundary = remaining
                            .char_indices()
                            .take(safe_width)
                            .last()
                            .map(|(i, _)| i)
                            .unwrap_or(remaining.len());
                        let boundary = boundary.min(remaining.len()).max(1);
                        parts.push(Cow::Owned(remaining[..boundary].to_string()));
                        remaining = &remaining[boundary..];
                    }
                    parts
                }
            })
            .collect();

        // Tail mode: show only last N lines that fit
        let show_start = wrapped.len().saturating_sub(visible_lines);
        let visible: Vec<_> = wrapped[show_start..]
            .iter()
            .map(|line| {
                ListItem::new(line.as_ref().to_string())
                    .style(Style::default().fg(theme.fg_dim()).bg(theme.popup_bg()))
            })
            .collect();

        let list = List::new(visible)
            .style(Style::default().bg(theme.popup_bg()))
            .direction(ListDirection::BottomToTop);

        f.render_widget(list, inner);
    }

    /// Confirmation popup for tool execution.
    pub fn render_confirmation_popup(
        f: &mut Frame,
        pending_input: Option<&String>,
        tool_name: &str,
        area: Rect,
        input_rows: u16,
        theme: &Theme,
    ) {
        let inner = PopupFrame::new(&format!("Confirm Tool: {}", tool_name))
            .with_hint(" [y] Approve | [n] Block | [Esc] Cancel ")
            .render(f, area, input_rows, theme);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
            ])
            .split(inner);

        if let Some(input) = pending_input {
            let paragraph = Paragraph::new(input.as_str())
                .style(Style::default().fg(theme.foreground()).bg(theme.popup_bg()));
            f.render_widget(paragraph, chunks[0]);
        } else {
            let paragraph = Paragraph::new("No additional parameters.")
                .alignment(Alignment::Center)
                .style(Style::default().fg(theme.fg_dim()).bg(theme.popup_bg()));
            f.render_widget(paragraph, chunks[0]);
        }
    }
}
