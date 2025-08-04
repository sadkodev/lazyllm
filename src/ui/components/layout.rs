use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
};

use super::{ChatArea, Header, InputArea, StatusBar};

pub struct LayoutManager;

impl LayoutManager {
    pub fn render_main_ui(
        f: &mut Frame,
        input_area: &InputArea,
        chat_area: &ChatArea,
        header: &Header,
        status_bar: &StatusBar,
    ) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // Header
                Constraint::Min(1),    // Chat
                Constraint::Length(3), // Input
                Constraint::Length(2), // Status
            ])
            .split(f.area());

        header.render(f, chunks[0]);
        chat_area.render(f, chunks[1]);
        input_area.render(f, chunks[2]);
        status_bar.render(f, chunks[3]);
    }

    pub fn render_help_screen(f: &mut Frame, help_text: &str) {
        use ratatui::{
            style::{Color, Style},
            widgets::{Block, Borders, Paragraph, Wrap},
        };

        let help = Paragraph::new(help_text)
            .block(Block::default().title("Help").borders(Borders::ALL))
            .style(Style::default().fg(Color::White))
            .wrap(Wrap { trim: true });

        f.render_widget(help, f.area());
    }

    pub fn render_with_popup(
        f: &mut Frame,
        input_area: &InputArea,
        chat_area: &ChatArea,
        header: &Header,
        status_bar: &StatusBar,
        popup_content: &str,
    ) {
        Self::render_main_ui(f, input_area, chat_area, header, status_bar);

        let popup_area = Self::centered_rect(60, 20, f.area());
        Self::render_popup(f, popup_area, popup_content);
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

    fn render_popup(f: &mut Frame, area: Rect, content: &str) {
        use ratatui::{
            style::{Color, Style},
            widgets::{Block, Borders, Clear, Paragraph},
        };

        f.render_widget(Clear, area);
        let popup = Paragraph::new(content)
            .block(Block::default().title("Popup").borders(Borders::ALL))
            .style(Style::default().fg(Color::White));
        f.render_widget(popup, area);
    }
}
