use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    widgets::{Paragraph, Wrap},
    text::{Line, Span},
};

use lazyllm_core::security::RiskLevel;
use crate::components::popup::PopupFrame;

pub struct PermissionBar {
    pub tool_name: String,
    pub args_preview: String,
    pub risk_level: RiskLevel,
}

impl PermissionBar {
    pub fn new(tool_name: String, args_preview: String, risk_level: RiskLevel) -> Self {
        let preview = if args_preview.len() > 80 {
            format!("{}...", &args_preview[..args_preview.ceil_char_boundary(77)])
        } else {
            args_preview
        };
        Self { tool_name, args_preview: preview, risk_level }
    }

    pub fn render(&self, f: &mut Frame, area: Rect, input_rows: u16) {
        let risk_icon = match self.risk_level {
            RiskLevel::Medium => "\u{26a1}",
            RiskLevel::High => "\u{26a0}",
            RiskLevel::Critical => "\u{1f6ab}",
            _ => "\u{1f527}",
        };

        let risk_color = match self.risk_level {
            RiskLevel::Medium => Color::Yellow,
            RiskLevel::High => Color::LightRed,
            RiskLevel::Critical => Color::Red,
            _ => Color::Cyan,
        };

        let inner = PopupFrame::new(&format!("{} Permission Required", risk_icon))
            .with_hint(" [y] Allow once | [a] Always | [n] Never | [Esc] Deny ")
            .render(f, area, input_rows);

        let lines = vec![
            Line::from(vec![
                Span::styled(" Tool: ", Style::default().fg(Color::White).bg(Color::Black)),
                Span::styled(&self.tool_name, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD).bg(Color::Black)),
            ]),
            Line::from(vec![
                Span::styled(" Args: ", Style::default().fg(Color::White).bg(Color::Black)),
                Span::styled(&self.args_preview, Style::default().fg(Color::DarkGray).bg(Color::Black)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled(" Risk: ", Style::default().fg(Color::White).bg(Color::Black)),
                Span::styled(format!("{:?}", self.risk_level), Style::default().fg(risk_color).add_modifier(Modifier::BOLD).bg(Color::Black)),
            ]),
        ];

        let paragraph = Paragraph::new(lines)
            .style(Style::default().bg(Color::Black))
            .alignment(Alignment::Left)
            .wrap(Wrap { trim: true });

        f.render_widget(paragraph, inner);
    }

    pub fn desired_height() -> u16 {
        6
    }
}
