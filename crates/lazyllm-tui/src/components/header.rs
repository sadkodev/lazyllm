//! Top bar: identity, agent mode, model and active agent on the left; only
//! actionable state (errors, nvim link) on the right.
//!
//! Request progress lives in the thinking bar and counts (agents, skills,
//! MCP) in their own popups, so the header shows each fact exactly once.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

use crate::icons::ICON_LAZYLLM;
use lazyllm_core::config::IconConfig;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::theme::Theme;

/// Rows used by the header: one content row plus a gradient rule.
pub const HEADER_ROWS: u16 = 2;

fn lerp_color(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    Color::Rgb(
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}

fn color_to_rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Cyan => (48, 181, 193),
        Color::Green => (48, 193, 145),
        Color::Yellow => (255, 255, 0),
        _ => (128, 128, 128),
    }
}

#[derive(Clone)]
pub struct HeaderData {
    pub name: String,
    pub version: String,
    pub model: String,
    pub agents_count: usize,
    pub skills_count: usize,
    pub mcp_count: usize,
    pub status: CallStatus,
    pub spinner_frame: usize,
    pub nvim_connected: bool,
    pub active_agent: Option<String>,
    pub agent_mode: lazyllm_core::mode::AgentMode,
}

#[derive(Clone, PartialEq)]
pub enum CallStatus {
    Idle,
    Active,
    Error(String),
}

pub struct Header {
    pub data: HeaderData,
    pub theme: Theme,
    pub icons: IconConfig,
    pub nvim_integration: bool,
}

impl Header {
    fn mode_badge(&self) -> (&'static str, Color) {
        match self.data.agent_mode {
            AgentMode::None => ("CHAT", self.theme.accent_primary()),
            AgentMode::Plan => ("PLAN", self.theme.fg_user()),
            AgentMode::Build => ("BUILD", self.theme.success()),
            AgentMode::Explore => ("EXPLORE", self.theme.warning()),
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        if area.height == 0 {
            return;
        }
        let theme = &self.theme;
        let bg = theme.background();
        let (mode_label, mode_color) = self.mode_badge();
        let base = Style::default().bg(bg);
        let dim = base.fg(theme.fg_dim());

        // Right side: only state the user can act on.
        let mut right: Vec<Span> = Vec::new();
        if let CallStatus::Error(_) = self.data.status {
            right.push(Span::styled(
                format!(" {}error ", self.icons.error),
                Style::default()
                    .fg(bg)
                    .bg(theme.error())
                    .add_modifier(Modifier::BOLD),
            ));
            right.push(Span::styled(" d details ", dim));
        }
        if self.nvim_integration {
            let (dot, color) = if self.data.nvim_connected {
                ("\u{25cf}", theme.success())
            } else {
                ("\u{25cb}", theme.fg_dim())
            };
            right.push(Span::styled(format!(" {dot}"), base.fg(color)));
            right.push(Span::styled(" nvim ", dim));
        }
        let right_w: usize = right.iter().map(|s| s.content.width()).sum();

        // Left side: identity · mode · model · agent.
        let mut left: Vec<Span> = vec![
            Span::styled(
                format!(" {}{} ", ICON_LAZYLLM, self.data.name.to_lowercase()),
                base.fg(theme.accent_primary()).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {} ", mode_label),
                Style::default()
                    .fg(bg)
                    .bg(mode_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ", base),
        ];
        let fixed_w: usize = left.iter().map(|s| s.content.width()).sum();

        let agent = self
            .data
            .active_agent
            .as_deref()
            .map(|a| format!("  {}{}", self.icons.agent, a))
            .unwrap_or_default();
        let model_prefix = format!("{}", self.icons.model);
        let budget = (area.width as usize).saturating_sub(fixed_w + right_w + 1);

        // Drop the agent before truncating the model name.
        let agent = if model_prefix.width() + self.data.model.width() + agent.width() <= budget {
            agent
        } else {
            String::new()
        };
        let model_room = budget.saturating_sub(model_prefix.width() + agent.width());
        left.push(Span::styled(model_prefix, base.fg(theme.fg_muted())));
        left.push(Span::styled(
            truncate_width(&self.data.model, model_room),
            base.fg(theme.foreground()).add_modifier(Modifier::BOLD),
        ));
        if !agent.is_empty() {
            left.push(Span::styled(agent, base.fg(theme.fg_muted())));
        }

        let left_w: usize = left.iter().map(|s| s.content.width()).sum();
        let gap = (area.width as usize).saturating_sub(left_w + right_w);
        left.push(Span::styled(" ".repeat(gap), base));
        left.extend(right);

        f.render_widget(
            Paragraph::new(Line::from(left)).style(base),
            Rect { height: 1, ..area },
        );

        if area.height >= 2 {
            self.render_rule(f, Rect { y: area.y + 1, height: 1, ..area }, mode_color, bg);
        }
    }

    /// Thin rule fading from the mode colour into the background.
    fn render_rule(&self, f: &mut Frame, area: Rect, from: Color, to: Color) {
        let width = area.width as usize;
        if width == 0 {
            return;
        }
        let (a, b) = (color_to_rgb(from), color_to_rgb(to));
        let steps = 8.min(width);
        let step_width = width / steps;
        let mut spans: Vec<Span> = Vec::with_capacity(steps);
        for i in 0..steps {
            let t = i as f32 / (steps.saturating_sub(1)).max(1) as f32;
            let n = if i < steps - 1 { step_width } else { width - i * step_width };
            spans.push(Span::styled(
                "\u{2500}".repeat(n),
                Style::default().fg(lerp_color(a, b, t)).bg(to),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }
}

/// `s` cut to at most `max` display columns, with `…` when shortened.
fn truncate_width(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn header(model: &str, agent: Option<&str>) -> Header {
        Header {
            data: HeaderData {
                name: "LazyLLM".into(),
                version: "0.0.0".into(),
                model: model.into(),
                agents_count: 3,
                skills_count: 7,
                mcp_count: 2,
                status: CallStatus::Idle,
                spinner_frame: 0,
                nvim_connected: true,
                active_agent: agent.map(String::from),
                agent_mode: AgentMode::Build,
            },
            theme: Theme::default(),
            icons: IconConfig::default(),
            nvim_integration: false,
        }
    }

    fn row0(h: &Header, w: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, HEADER_ROWS)).unwrap();
        term.draw(|f| h.render(f, f.area())).unwrap();
        let buf = term.backend().buffer().clone();
        (0..w).map(|x| buf[(x, 0)].symbol().to_string()).collect()
    }

    #[test]
    fn shows_mode_model_and_agent_but_no_counts_or_version() {
        let out = row0(&header("qwen3-coder:30b", Some("reviewer")), 100);
        assert!(out.contains("BUILD") && out.contains("qwen3-coder:30b") && out.contains("reviewer"), "{out}");
        assert!(!out.contains("0.0.0") && !out.contains("READY") && !out.contains("skill"), "{out}");
    }

    #[test]
    fn narrow_terminal_drops_agent_then_truncates_model() {
        let out = row0(&header("a-very-long-model-name:70b-instruct", Some("reviewer")), 40);
        assert!(!out.contains("reviewer"), "{out}");
        assert!(out.contains('…'), "{out}");
        assert!(out.contains("BUILD"), "{out}");
    }

    #[test]
    fn error_state_is_shown_on_the_right() {
        let mut h = header("m", None);
        h.data.status = CallStatus::Error("boom".into());
        let out = row0(&h, 80);
        assert!(out.contains("error") && out.contains("d details"), "{out}");
    }

    #[test]
    fn truncate_width_respects_columns() {
        assert_eq!(truncate_width("abcdef", 10), "abcdef");
        assert_eq!(truncate_width("abcdef", 4), "abc…");
        assert_eq!(truncate_width("abcdef", 0), "");
    }
}
