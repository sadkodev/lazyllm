use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Style},
    widgets::{Block, Borders, Paragraph},
};

pub struct StatusBar {
    pub hint: String,
}

impl StatusBar {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let text = format!("| {}", self.hint);
        let paragraph = Paragraph::new(text)
            .style(Style::default().fg(Color::Gray))
            .block(Block::default().borders(Borders::BOTTOM))
            .alignment(Alignment::Center);
        f.render_widget(paragraph, area);
    }
}
