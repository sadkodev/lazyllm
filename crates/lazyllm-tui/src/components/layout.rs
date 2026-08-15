use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, Paragraph},
};

use super::{ChatArea, Header, InputArea, StatusBar, ThinkingBar};
use crate::components::centered_rect;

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

    pub fn render_help_screen(f: &mut Frame, help_text: &str) {
        use ratatui::widgets::Wrap;
use crate::components::centered_rect;

        let help = Paragraph::new(help_text)
            .block(Block::default().title("Help").borders(Borders::ALL))
            .style(Style::default().fg(Color::White))
            .wrap(Wrap { trim: true });

        f.render_widget(help, f.area());
    }

    pub fn render_secondary_view(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        title: &str,
        content: &str,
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

        // Cap popup so it never overlaps the input area
        let input_rows = input_area.desired_height() + 3;
        let max_popup_h = f.area().height.saturating_sub(input_rows);
        let pct = ((max_popup_h as f32 / f.area().height as f32) * 100.0).min(60.0) as u16;
        let area = centered_rect(80, pct, f.area());
        f.render_widget(Clear, area);

        let block = Block::default()
            .title(format!(" {} ", title))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .style(Style::default().bg(Color::Black));

        let paragraph = Paragraph::new(content)
            .block(block)
            .wrap(ratatui::widgets::Wrap { trim: true });

        f.render_widget(paragraph, area);
    }

    pub fn render_with_popup(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        popup_content: &str,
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
        );
    }


    pub fn render_agent_action_popup(
        f: &mut Frame,
        input_area: &mut InputArea,
        chat_area: &mut ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        thinking_bar: &mut ThinkingBar,
        content: &str,
    ) {
        use ratatui::widgets::{ListItem, List, ListDirection};
        use std::borrow::Cow;

        Self::render_main_ui(
            f, input_area, chat_area, header, status_bar, thinking_bar,
            f.area().width,
        );

        let input_rows = input_area.desired_height() + 3;
        let max_popup_h = f.area().height.saturating_sub(input_rows);
        let pct = ((max_popup_h as f32 / f.area().height as f32) * 100.0).min(60.0) as u16;
        let area = centered_rect(80, pct, f.area());
        f.render_widget(Clear, area);

        let block = Block::default()
            .title(format!(" Agent Actions ({}) [Esc: close] ", content.lines().count()))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .style(Style::default().bg(Color::Black));

        let inner = block.inner(area);
        let inner_width = inner.width as usize;
        let visible_lines = inner.height as usize;

        // Pre-wrap long lines so nothing overflows
        // Guard against inner_width=0 (tiny terminal) which would cause
        // an infinite loop: boundary=0 means remaining never advances.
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
            .map(|line| ListItem::new(line.as_ref().to_string()).style(Style::default().fg(Color::Gray)))
            .collect();

        let list = List::new(visible)
            .block(block)
            .direction(ListDirection::BottomToTop);

        f.render_widget(list, area);
    }

    pub fn render_confirmation_popup(
        f: &mut Frame,
        pending_input: Option<&String>,
        tool_name: &str,
        area: Rect,
    ) {
        let popup_area = centered_rect(60, 40, area);
        f.render_widget(Clear, popup_area);

        let block = Block::default()
            .title(format!(" Confirm Tool: {} ", tool_name))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::LightYellow));
        f.render_widget(&block, popup_area);

        let inner_area = block.inner(popup_area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(inner_area);

        if let Some(input) = pending_input {
            let paragraph = Paragraph::new(input.as_str())
                .style(Style::default().fg(Color::White));
            f.render_widget(paragraph, chunks[0]);
        } else {
            let paragraph = Paragraph::new("No additional parameters.")
                .alignment(ratatui::layout::Alignment::Center)
                .style(Style::default().fg(Color::DarkGray));
            f.render_widget(paragraph, chunks[0]);
        }

        let hint = Paragraph::new(" [y] Approve | [n] Block | [Esc] Cancel ")
            .alignment(ratatui::layout::Alignment::Center)
            .style(Style::default().fg(Color::Yellow));
        f.render_widget(hint, chunks[1]);
    }
}
