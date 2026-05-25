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
        scroll: u16,
    ) {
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
            .title(" AGENT ACTION ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .style(Style::default().bg(Color::Black));

        let inner = block.inner(area);
        let _inner_height = inner.height as usize;

        let paragraph = Paragraph::new(content)
            .block(block)
            .style(Style::default().fg(Color::Gray))
            .wrap(ratatui::widgets::Wrap { trim: false })
            .scroll((scroll, 0));

        f.render_widget(paragraph, area);

        // Footer hint below the popup
        let hint_text = format!(
            " Esc: Close | j/k: Scroll | Lines: {} ",
            content.lines().count()
        );
        let hint = Paragraph::new(hint_text)
            .alignment(ratatui::layout::Alignment::Center)
            .style(Style::default().fg(Color::DarkGray));
        let hint_area = Rect {
            x: area.x,
            y: area.y + area.height,
            width: area.width,
            height: 1,
        };
        f.render_widget(hint, hint_area);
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
