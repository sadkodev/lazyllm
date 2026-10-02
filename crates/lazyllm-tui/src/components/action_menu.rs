use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;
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

    pub fn render(&self, f: &mut Frame, area: Rect, icons: &IconConfig, input_rows: u16, theme: &Theme) {
        let inner = super::popup::PopupFrame::new(&self.title)
            .with_hint(" jk: Navigate | Enter: Select | Esc: Close ")
            .render(f, area, input_rows, theme);

        let items: Vec<ListItem> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let style = if i == self.selected_idx {
                    Style::default()
                        .bg(Color::Black)
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.fg_muted()).bg(theme.popup_bg())
                };

                ListItem::new(format!(
                    " {}  {:<10}  •  {}",
                    icons.cursor, item.label, item.description
                ))
                .style(style)
            })
            .collect();

        let list = List::new(items)
            .style(Style::default().bg(theme.popup_bg()));

        f.render_widget(list, inner);
    }
}
