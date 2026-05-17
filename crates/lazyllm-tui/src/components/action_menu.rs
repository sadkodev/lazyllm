use lazyllm_core::config::IconConfig;
use crate::components::centered_rect;
use super::{ EMULATOR_BG, POPUP_BORDER, BG_EMULATOR};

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
        let menu_area = centered_rect(40, 40, area);
        f.render_widget(Clear, menu_area);

        let items: Vec<ListItem> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let style = if i == self.selected_idx {
                    Style::default()
                        .bg(BG_EMULATOR)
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
                .border_style(Style::default().fg(POPUP_BORDER))
                .style(Style::default().bg(EMULATOR_BG)),
        );

        f.render_widget(list, menu_area);
    }
}
