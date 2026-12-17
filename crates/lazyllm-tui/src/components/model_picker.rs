use lazyllm_app::ports::llm_provider::ModelInfo;
use lazyllm_core::config::IconConfig;
use lazyllm_core::model::ModelProvider;
use lazyllm_core::theme::Theme;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::popup::{PopupFrame, PopupSize, SelectList, render_empty, style};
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

    pub fn render(&mut self, f: &mut Frame, region: Rect, theme: &Theme) {
        let tallest = self
            .providers
            .values()
            .map(Vec::len)
            .chain(std::iter::once(self.provider_order.len()))
            .max()
            .unwrap_or(0);
        let inner = PopupFrame::new("Models")
            .size(PopupSize::Medium)
            .content_rows(tallest.max(4) as u16 + 1)
            .with_hint("Tab/h/l switch column · j/k move · Enter select · Esc close")
            .render(f, region, theme);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(18), Constraint::Length(1), Constraint::Min(10)])
            .split(inner);

        // Column headers + lists.
        let section = |title: String, area: Rect| {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(1)])
                .split(area);
            (title, rows[0], rows[1])
        };

        // 1. Providers
        let (title, head, body) = section("PROVIDER".to_string(), cols[0]);
        f.render_widget(Paragraph::new(title).style(style::dim(theme)), head);
        let provider_rows: Vec<Line> = self
            .provider_order
            .iter()
            .map(|p| Line::from(p.to_string()))
            .collect();
        SelectList::new(provider_rows)
            .selected(Some(self.selected_provider_idx))
            .focused(!self.is_selecting_model)
            .render(f, body, theme);

        // Column divider
        let divider: Vec<Line> = (0..cols[1].height).map(|_| Line::from("\u{2502}")).collect();
        f.render_widget(Paragraph::new(divider).style(style::border(theme)), cols[1]);

        // 2. Models of the selected provider
        let current_provider = &self.provider_order[self.selected_provider_idx];
        let models: &[ModelInfo] = self
            .providers
            .get(current_provider)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let (title, head, body) = section(format!("MODELS · {}", models.len()), cols[2]);
        let body = Rect { x: body.x + 1, width: body.width.saturating_sub(1), ..body };
        let head = Rect { x: head.x + 1, width: head.width.saturating_sub(1), ..head };
        f.render_widget(Paragraph::new(title).style(style::dim(theme)), head);

        if models.is_empty() {
            render_empty(f, body, "No models found for this provider", theme);
            return;
        }
        let model_rows: Vec<Line> = models
            .iter()
            .map(|m| {
                let ctx = match m.context_length {
                    Some(len) if len >= 1_000_000 => format!("{}M", len / 1_000_000),
                    Some(len) if len >= 1_000 => format!("{}k", len / 1_000),
                    Some(len) => len.to_string(),
                    None => String::new(),
                };
                Line::from(vec![
                    Span::raw(m.name.clone()),
                    Span::styled(if ctx.is_empty() { String::new() } else { format!("  {ctx} ctx") }, style::dim(theme)),
                ])
            })
            .collect();
        SelectList::new(model_rows)
            .selected(self.is_selecting_model.then_some(self.selected_model_idx))
            .render(f, body, theme);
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
}
