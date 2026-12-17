use ratatui::{
    Frame,
    layout::Rect,
    style::Modifier,
    widgets::{Paragraph, Wrap},
    text::{Line, Span},
};

use lazyllm_core::security::RiskLevel;
use lazyllm_core::theme::Theme;
use crate::components::popup::{PopupFrame, PopupSize, style};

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

    pub fn render(&self, f: &mut Frame, region: Rect, theme: &Theme) {
        let risk_icon = match self.risk_level {
            RiskLevel::Medium => "\u{26a1}",
            RiskLevel::High => "\u{26a0}",
            RiskLevel::Critical => "\u{1f6ab}",
            _ => "\u{1f527}",
        };

        let risk_color = match self.risk_level {
            RiskLevel::Medium => theme.warning(),
            RiskLevel::High => theme.error(),
            RiskLevel::Critical => theme.error(),
            _ => theme.fg_user(),
        };

        let title = format!("{} Permission required", risk_icon);
        let inner = PopupFrame::new(&title)
            .size(PopupSize::Small)
            .content_rows(4)
            .with_hint("y once · a always · n never · Esc deny")
            .render(f, region, theme);

        let label = |t: &'static str| Span::styled(t, style::dim(theme));
        let lines = vec![
            Line::from(vec![label("Tool  "), Span::styled(&self.tool_name, style::accent(theme))]),
            Line::from(vec![label("Args  "), Span::styled(&self.args_preview, style::base(theme))]),
            Line::from(""),
            Line::from(vec![
                label("Risk  "),
                Span::styled(
                    format!("{:?}", self.risk_level),
                    style::base(theme).fg(risk_color).add_modifier(Modifier::BOLD),
                ),
            ]),
        ];

        f.render_widget(
            Paragraph::new(lines).style(style::base(theme)).wrap(Wrap { trim: false }),
            inner,
        );
    }

    pub fn desired_height() -> u16 {
        6
    }
}
