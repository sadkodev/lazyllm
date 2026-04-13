use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, Paragraph},
};

use super::{ChatArea, Header, InputArea, StatusBar, ThinkingBar};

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

        let area = Self::centered_rect(80, 60, f.area());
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

    fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
        let popup_layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage((100 - percent_y) / 2),
                Constraint::Percentage(percent_y),
                Constraint::Percentage((100 - percent_y) / 2),
            ])
            .split(r);

        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage((100 - percent_x) / 2),
                Constraint::Percentage(percent_x),
                Constraint::Percentage((100 - percent_x) / 2),
            ])
            .split(popup_layout[1])[1]
    }
}
