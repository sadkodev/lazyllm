use crate::application::ports::llm_provider::ModelInfo;
use crate::domain::config::IconConfig;
use crate::domain::model::ModelProvider;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};
use std::collections::HashMap;

pub struct ModelPicker {
    pub providers: HashMap<ModelProvider, Vec<ModelInfo>>,
    pub provider_order: Vec<ModelProvider>,
    pub selected_provider_idx: usize,
    pub selected_model_idx: usize,
    pub is_selecting_model: bool,
}

impl ModelPicker {
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
            provider_order: vec![
                ModelProvider::Ollama,
                ModelProvider::Gemini,
                ModelProvider::OpenAI,
            ],
            selected_provider_idx: 0,
            selected_model_idx: 0,
            is_selecting_model: false,
        }
    }

    pub fn set_models(&mut self, provider: ModelProvider, models: Vec<ModelInfo>) {
        self.providers.insert(provider, models);
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        if area.height < 10 || area.width < 30 {
            return;
        } // SAFETY: Area too small

        let picker_area = self.centered_rect(60, 60, area);
        f.render_widget(Clear, picker_area);

        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(40), // Providers
                Constraint::Percentage(60), // Models
            ])
            .split(picker_area);

        // 1. RENDER PROVIDERS
        let provider_items: Vec<ListItem> = self
            .provider_order
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let style = if !self.is_selecting_model && i == self.selected_provider_idx {
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                        .bg(Color::Rgb(30, 30, 30))
                } else if i == self.selected_provider_idx {
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray)
                };
                ListItem::new(format!(" - {}", p)).style(style)
            })
            .collect();

        let provider_list = List::new(provider_items)
            .block(Block::default().borders(Borders::ALL).title(" Providers "))
            .highlight_symbol(">> ");
        f.render_widget(provider_list, chunks[0]);

        // 2. RENDER MODELS
        let current_provider = &self.provider_order[self.selected_provider_idx];
        let models = self
            .providers
            .get(current_provider)
            .cloned()
            .unwrap_or_default();

        let model_items: Vec<ListItem> = models
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let style = if self.is_selecting_model && i == self.selected_model_idx {
                    Style::default()
                        .bg(Color::Rgb(40, 40, 80))
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };

                let ctx_info = match m.context_length {
                    Some(len) => {
                        if len >= 1000000 {
                            format!(" [{}M ctx]", len / 1000000)
                        } else if len >= 1000 {
                            format!(" [{}k ctx]", len / 1000)
                        } else {
                            format!(" [{} ctx]", len)
                        }
                    }
                    None => "".to_string(),
                };

                ListItem::new(format!("  {} {}", m.name, ctx_info)).style(style)
            })
            .collect();

        let model_title = format!(" Models: {} ", current_provider);
        let model_list =
            List::new(model_items).block(Block::default().borders(Borders::ALL).title(model_title));
        f.render_widget(model_list, chunks[1]);

        // 3. FOOTER HINT (SAFETY: Check if there is room below)
        if picker_area.y + picker_area.height < area.height {
            let footer_hint = Paragraph::new(
                " Tab / hl: Switch Side | jk: Navigate | Enter: Select | Esc: Close ",
            )
            .style(Style::default().fg(Color::DarkGray))
            .alignment(ratatui::layout::Alignment::Center);
            let footer_area = Rect {
                x: picker_area.x,
                y: picker_area.y + picker_area.height,
                width: picker_area.width,
                height: 1,
            };
            f.render_widget(footer_hint, footer_area);
        }
    }

    pub fn next_provider(&mut self) {
        self.selected_provider_idx = (self.selected_provider_idx + 1) % self.provider_order.len();
        self.selected_model_idx = 0;
    }

    pub fn prev_provider(&mut self) {
        if self.selected_provider_idx == 0 {
            self.selected_provider_idx = self.provider_order.len() - 1;
        } else {
            self.selected_provider_idx -= 1;
        }
        self.selected_model_idx = 0;
    }

    pub fn next_model(&mut self) {
        let current_provider = &self.provider_order[self.selected_provider_idx];
        if let Some(models) = self.providers.get(current_provider) {
            if !models.is_empty() {
                self.selected_model_idx = (self.selected_model_idx + 1) % models.len();
            }
        }
    }

    pub fn prev_model(&mut self) {
        let current_provider = &self.provider_order[self.selected_provider_idx];
        if let Some(models) = self.providers.get(current_provider) {
            if !models.is_empty() {
                if self.selected_model_idx == 0 {
                    self.selected_model_idx = models.len() - 1;
                } else {
                    self.selected_model_idx -= 1;
                }
            }
        }
    }

    pub fn get_selected(&self) -> Option<(ModelProvider, String)> {
        let provider = self.provider_order[self.selected_provider_idx].clone();
        let models = self.providers.get(&provider)?;
        if models.is_empty() {
            return None;
        }
        let model_info = models.get(self.selected_model_idx)?;
        Some((provider, model_info.name.clone()))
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
