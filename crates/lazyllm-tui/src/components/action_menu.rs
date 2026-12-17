use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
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
        if self.items.is_empty() {
            return;
        }
        self.selected_idx = (self.selected_idx + 1) % self.items.len();
    }

    pub fn prev(&mut self) {
        if self.items.is_empty() {
            return;
        }
        if self.selected_idx == 0 {
            self.selected_idx = self.items.len() - 1;
        } else {
            self.selected_idx -= 1;
        }
    }

    pub fn get_selected(&self) -> Option<&ActionItem> {
        self.items.get(self.selected_idx)
    }

    pub fn render(&self, f: &mut Frame, region: Rect, _icons: &IconConfig, theme: &Theme) {
        use super::popup::{PopupFrame, PopupSize, SelectList, style};

        let inner = PopupFrame::new(&self.title)
            .size(PopupSize::Small)
            .content_rows(self.items.len().min(12) as u16)
            .with_hint("j/k move · Enter select · Esc close")
            .render(f, region, theme);

        let label_w = self.items.iter().map(|i| i.label.chars().count()).max().unwrap_or(0);
        let rows: Vec<Line> = self
            .items
            .iter()
            .map(|item| {
                Line::from(vec![
                    Span::raw(format!("{:<label_w$}", item.label)),
                    Span::styled(format!("  {}", item.description), style::dim(theme)),
                ])
            })
            .collect();

        SelectList::new(rows)
            .selected(Some(self.selected_idx))
            .render(f, inner, theme);
    }
}
