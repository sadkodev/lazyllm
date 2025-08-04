use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph},
};

use crate::ui::icons::{ICON_LAZYLLM, ICON_READY};

pub struct HeaderData {
    pub provider: String,
    pub model: String,
    pub project: crate::util::Project,
}

pub struct Header {
    pub data: HeaderData,
    pub loading: bool,
}

//TODO: Implement a better status bar
impl Header {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let header_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(50),
                Constraint::Percentage(40),
                Constraint::Percentage(10),
            ])
            .split(area);

        let title = Paragraph::new(format!("{}{}", ICON_LAZYLLM, self.data.project.version))
            .style(
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::BOLD),
            )
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(self.data.project.name.as_str()),
            )
            .alignment(Alignment::Left);
        f.render_widget(title, header_chunks[0]);

        let provider = Paragraph::new(format!(
            "P -> {} M -> {}",
            self.data.provider, self.data.model
        ))
        .style(Style::default().fg(Color::Yellow))
        .block(Block::default().borders(Borders::ALL));
        f.render_widget(provider, header_chunks[1]);

        let loading = match self.loading {
            true => Paragraph::new(format!("{} ", ICON_READY))
                .style(Style::default().fg(Color::Green))
                .block(Block::default().borders(Borders::ALL).title("Status"))
                .alignment(Alignment::Center),
            false => Paragraph::new(format!("{} ", ICON_LAZYLLM))
                .style(Style::default().fg(Color::Red))
                .block(Block::default().borders(Borders::ALL).title("Status"))
                .alignment(Alignment::Center),
        };

        f.render_widget(loading, header_chunks[2]);
    }
}
