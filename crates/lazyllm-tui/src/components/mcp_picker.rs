use lazyllm_core::events::McpServerItem;
use lazyllm_core::theme::Theme;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};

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

    pub fn render(&self, f: &mut Frame, area: Rect, theme: &Theme, input_rows: u16) {
        let inner = super::popup::PopupFrame::new("MCP Servers")
            .with_hint(" Esc: Close | /mcp update: Reconnect ")
            .render(f, area, input_rows, theme);

        if self.servers.is_empty() {
            self.render_empty(f, inner, theme);
        } else {
            self.render_server_list(f, inner, theme);
        }
    }

    fn render_empty(&self, f: &mut Frame, inner: Rect, theme: &Theme) {

        let text = Text::from(vec![
            Line::from(vec![
                Span::styled("No MCP servers configured.", Style::default().fg(theme.fg_bold())),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Add to ~/.config/lazyllm/lazyllm.toml:", Style::default().fg(theme.foreground())),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("[mcp]", Style::default().fg(theme.success())),
            ]),
            Line::from(vec![
                Span::styled("[[mcp.servers]]", Style::default().fg(theme.success())),
            ]),
            Line::from(vec![
                Span::styled("name = \"my-server\"", Style::default().fg(theme.fg_dim())),
            ]),
            Line::from(vec![
                Span::styled("transport = \"http\"", Style::default().fg(theme.fg_dim())),
            ]),
            Line::from(vec![
                Span::styled("url = \"http://localhost:3000/mcp\"", Style::default().fg(theme.fg_dim())),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Supported transports: http, sse, ws, stdio", Style::default().fg(theme.fg_dim())),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled(" Esc: Close ", Style::default().fg(theme.fg_bold())),
            ]),
        ]);

        f.render_widget(
            Paragraph::new(text).alignment(Alignment::Left),
            inner,
        );
    }

    fn render_server_list(&self, f: &mut Frame, inner: Rect, theme: &Theme) {
        let total_connected = self.servers.iter().filter(|s| s.connected).count();
        let title = Line::from(format!(
            " MCP Servers ({}/{} connected) ",
            total_connected,
            self.servers.len()
        ))
        .style(Style::default().fg(theme.fg_user()).add_modifier(Modifier::BOLD));

        let items: Vec<ListItem> = self
            .servers
            .iter()
            .map(|s| {
                let status = if s.connected {
                    Span::styled(" connected ", Style::default().fg(theme.success()))
                } else {
                    Span::styled(" disconnected ", Style::default().fg(theme.error()))
                };

                let line1 = Line::from(vec![
                    Span::styled(
                        format!(" {} ", s.name),
                        Style::default().fg(theme.foreground()).add_modifier(Modifier::BOLD),
                    ),
                    status,
                    Span::styled(
                        format!(" {} ", s.transport),
                        Style::default().fg(theme.fg_dim()),
                    ),
                ]);

                let detail = if !s.url.is_empty() {
                    format!(" {}", s.url)
                } else {
                    String::new()
                };

                let line2 = Line::from(vec![
                    Span::styled(detail, Style::default().fg(theme.fg_dim())),
                    Span::styled(
                        format!("  {} tools", s.tool_count),
                        Style::default()
                            .fg(if s.tool_count > 0 {
                                theme.success()
                            } else {
                                theme.fg_dim()
                            }),
                    ),
                ]);

                ListItem::new(Text::from(vec![line1, line2]))
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(theme.bg_cursor())
                    .fg(theme.foreground())
                    .add_modifier(Modifier::BOLD),
            );

        let list = list.style(Style::default().bg(theme.popup_bg()));
        f.render_widget(list, inner);
    }
}

impl Default for McpPicker {
    fn default() -> Self {
        Self::new()
    }
}
