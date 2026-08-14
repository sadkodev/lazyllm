use lazyllm_core::events::McpServerItem;
use lazyllm_core::theme::Theme;
use crate::components::centered_rect;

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

    pub fn render(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let picker_area = centered_rect(65, 60, area);
        let border_color = Theme::to_ratatui_color(theme.colors.border);

        f.render_widget(Clear, picker_area);

        if self.servers.is_empty() {
            self.render_empty(f, picker_area, border_color, theme);
        } else {
            self.render_server_list(f, picker_area, border_color, theme);
        }
    }

    fn render_empty(&self, f: &mut Frame, area: Rect, border_color: Color, _theme: &Theme) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(Line::from(" MCP Servers ").style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));

        let inner = block.inner(area);
        f.render_widget(&block, area);

        let text = Text::from(vec![
            Line::from(vec![
                Span::styled("No MCP servers configured.", Style::default().fg(Color::Yellow)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Add to ~/.config/lazyllm/lazyllm.toml:", Style::default().fg(Color::White)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("[mcp]", Style::default().fg(Color::Green)),
            ]),
            Line::from(vec![
                Span::styled("[[mcp.servers]]", Style::default().fg(Color::Green)),
            ]),
            Line::from(vec![
                Span::styled("name = \"my-server\"", Style::default().fg(Color::DarkGray)),
            ]),
            Line::from(vec![
                Span::styled("transport = \"http\"", Style::default().fg(Color::DarkGray)),
            ]),
            Line::from(vec![
                Span::styled("url = \"http://localhost:3000/mcp\"", Style::default().fg(Color::DarkGray)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Supported transports: http, sse, ws, stdio", Style::default().fg(Color::DarkGray)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled(" Esc: Close ", Style::default().fg(Color::Yellow)),
            ]),
        ]);

        f.render_widget(
            Paragraph::new(text).alignment(Alignment::Left),
            inner,
        );
    }

    fn render_server_list(&self, f: &mut Frame, area: Rect, border_color: Color, theme: &Theme) {
        let total_connected = self.servers.iter().filter(|s| s.connected).count();
        let title = Line::from(format!(
            " MCP Servers ({}/{} connected) ",
            total_connected,
            self.servers.len()
        ))
        .style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));

        let items: Vec<ListItem> = self
            .servers
            .iter()
            .map(|s| {
                let status = if s.connected {
                    Span::styled(" connected ", Style::default().fg(Color::Green))
                } else {
                    Span::styled(" disconnected ", Style::default().fg(Color::Red))
                };

                let line1 = Line::from(vec![
                    Span::styled(
                        format!(" {} ", s.name),
                        Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                    ),
                    status,
                    Span::styled(
                        format!(" {} ", s.transport),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]);

                let detail = if !s.url.is_empty() {
                    format!(" {}", s.url)
                } else {
                    String::new()
                };

                let line2 = Line::from(vec![
                    Span::styled(detail, Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("  {} tools", s.tool_count),
                        Style::default()
                            .fg(if s.tool_count > 0 {
                                Color::Green
                            } else {
                                Color::DarkGray
                            }),
                    ),
                ]);

                ListItem::new(Text::from(vec![line1, line2]))
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::Rgb(40, 50, 70))
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            );

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(title);
        let inner = block.inner(area);
        f.render_widget(&block, area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(inner);

        f.render_widget(list, chunks[0]);

        let hint = Paragraph::new(
            Line::from(vec![
                Span::styled(
                    " Esc: Close | /mcp update: Reconnect ",
                    Style::default().fg(Color::Yellow),
                ),
            ]),
        )
        .alignment(Alignment::Center);
        f.render_widget(hint, chunks[1]);
    }
}

impl Default for McpPicker {
    fn default() -> Self {
        Self::new()
    }
}
