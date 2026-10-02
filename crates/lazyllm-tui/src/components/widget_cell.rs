use lazyllm_core::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

/// A labeled icon + value widget used in header panels.
pub struct WidgetCell {
    pub icon: String,
    pub value: String,
    pub label: String,
}

impl WidgetCell {
    pub fn new(icon: impl Into<String>, value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            value: value.into(),
            label: label.into(),
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let text = vec![
            Line::from(vec![
                Span::styled(format!("{} ", self.icon), Style::default().fg(theme.fg_muted())),
                Span::styled(&self.value, Style::default().add_modifier(Modifier::BOLD)),
            ]),
            Line::from(vec![Span::styled(
                format!("/{}", self.label),
                Style::default()
                    .fg(theme.fg_dim())
                    .add_modifier(Modifier::DIM),
            )]),
        ];
        f.render_widget(Paragraph::new(text).alignment(Alignment::Center), area);
    }
}
