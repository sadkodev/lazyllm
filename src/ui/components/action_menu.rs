use crate::domain::config::IconConfig;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Clear, List, ListItem},
};

pub struct ActionItem {
    pub label: String,
    pub command: String,
    pub description: String,
}

pub struct ActionMenu {
    pub items: Vec<ActionItem>,
    pub selected_idx: usize,
    pub title: String,
}

impl ActionMenu {
    pub fn new(title: &str, items: Vec<ActionItem>) -> Self {
        Self {
            items,
            selected_idx: 0,
            title: title.to_string(),
        }
    }

    pub fn next(&mut self) {
        self.selected_idx = (self.selected_idx + 1) % self.items.len();
    }

    pub fn prev(&mut self) {
        if self.selected_idx == 0 {
            self.selected_idx = self.items.len() - 1;
        } else {
            self.selected_idx -= 1;
        }
    }

    pub fn get_selected(&self) -> Option<&ActionItem> {
        self.items.get(self.selected_idx)
    }

    pub fn render(&self, f: &mut Frame, area: Rect, icons: &IconConfig) {
        let menu_area = self.centered_rect(40, 40, area);
        f.render_widget(Clear, menu_area);

        let items: Vec<ListItem> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let style = if i == self.selected_idx {
                    Style::default()
                        .bg(Color::Rgb(12, 17, 23))
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray)
                };

                ListItem::new(format!(
                    " {}  {:<10}  •  {}",
                    icons.cursor, item.label, item.description
                ))
                .style(style)
            })
            .collect();

        let list = List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {} ", self.title))
                .border_style(Style::default().fg(Color::Rgb(60, 75, 95)))
                .style(Style::default().bg(Color::Rgb(2, 4, 8))),
        );

        f.render_widget(list, menu_area);
    }

    fn centered_rect(&self, percent_x: u16, percent_y: u16, r: Rect) -> Rect {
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
