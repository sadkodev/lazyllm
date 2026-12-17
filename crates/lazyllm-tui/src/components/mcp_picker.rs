use lazyllm_core::events::McpServerItem;
use lazyllm_core::theme::Theme;

use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span, Text},
    widgets::Paragraph,
};

use super::popup::{PopupFrame, PopupSize, style};

pub struct McpPicker {
    pub servers: Vec<McpServerItem>,
}

impl McpPicker {
    pub fn new() -> Self {
        Self { servers: Vec::new() }
    }

    pub fn set_servers(&mut self, servers: Vec<McpServerItem>) {
        self.servers = servers;
    }

    pub fn render(&self, f: &mut Frame, region: Rect, theme: &Theme) {
        let connected = self.servers.iter().filter(|s| s.connected).count();
        let title = format!("MCP Servers · {}/{} connected", connected, self.servers.len());
        let rows = if self.servers.is_empty() { 10 } else { self.servers.len() as u16 };
        let inner = PopupFrame::new(&title)
            .size(PopupSize::Medium)
            .content_rows(rows)
            .with_hint("/mcp update reconnect · Esc close")
            .render(f, region, theme);

        if self.servers.is_empty() {
            self.render_empty(f, inner, theme);
        } else {
            self.render_server_list(f, inner, theme);
        }
    }

    fn render_empty(&self, f: &mut Frame, inner: Rect, theme: &Theme) {
        let code = |t: &'static str| Line::from(Span::styled(t, style::muted(theme)));
        let text = Text::from(vec![
            Line::from(Span::styled("No MCP servers configured.", style::accent(theme))),
            Line::from(""),
            Line::from(Span::styled("Add to ~/.config/lazyllm/lazyllm.toml:", style::base(theme))),
            Line::from(""),
            code("[[mcp.servers]]"),
            code("name = \"my-server\""),
            code("transport = \"http\""),
            code("url = \"http://localhost:3000/mcp\""),
            Line::from(""),
            Line::from(Span::styled("Transports: http, sse, ws, stdio", style::dim(theme))),
        ]);
        f.render_widget(Paragraph::new(text).style(style::base(theme)), inner);
    }

    fn render_server_list(&self, f: &mut Frame, inner: Rect, theme: &Theme) {
        let name_w = self.servers.iter().map(|s| s.name.chars().count()).max().unwrap_or(0).min(24);
        let lines: Vec<Line> = self
            .servers
            .iter()
            .map(|s| {
                let (dot, dot_style) = if s.connected {
                    ("\u{25cf}", style::base(theme).fg(theme.success()))
                } else {
                    ("\u{25cb}", style::base(theme).fg(theme.error()))
                };
                let tools_style = if s.tool_count > 0 { style::base(theme) } else { style::dim(theme) };
                Line::from(vec![
                    Span::styled(format!("{dot} "), dot_style),
                    Span::styled(format!("{:<name_w$}", s.name), style::base(theme)),
                    Span::styled(format!("  {:<6}", s.transport), style::accent(theme)),
                    Span::styled(format!("  {:>3} tools", s.tool_count), tools_style),
                    Span::styled(
                        if s.url.is_empty() { String::new() } else { format!("  {}", s.url) },
                        style::dim(theme),
                    ),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines).style(style::base(theme)), inner);
    }
}

impl Default for McpPicker {
    fn default() -> Self {
        Self::new()
    }
}
