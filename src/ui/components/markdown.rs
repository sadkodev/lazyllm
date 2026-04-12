use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub struct MarkdownRenderer {
    ps: SyntaxSet,
    ts: ThemeSet,
}

impl MarkdownRenderer {
    pub fn new() -> Self {
        Self {
            ps: SyntaxSet::load_defaults_newlines(),
            ts: ThemeSet::load_defaults(),
        }
    }

    pub fn parse_text<'a>(&self, text: &'a str, width: u16) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        let mut in_code_block = false;
        let mut current_lang = String::new();
        let mut current_path = String::new();
        let mut code_buffer = Vec::new();

        for raw_line in text.lines() {
            if raw_line.trim().starts_with("```") {
                if in_code_block {
                    let label = if current_path.is_empty() {
                        current_lang.clone()
                    } else {
                        format!(
                            "{} (./{})",
                            current_lang,
                            current_path.trim_start_matches("./")
                        )
                    };
                    lines.extend(self.render_boxed_code(&code_buffer, &label, width));
                    code_buffer.clear();
                    current_path.clear();
                    in_code_block = false;
                } else {
                    in_code_block = true;
                    let meta = raw_line.trim().replace("```", "");
                    let parts: Vec<&str> = meta.split(':').collect();
                    current_lang = parts.get(0).unwrap_or(&"txt").to_string();
                    current_path = parts.get(1).unwrap_or(&"").to_string();
                }
                continue;
            }

            if in_code_block {
                code_buffer.push(raw_line);
            } else {
                if raw_line.starts_with("# ") {
                    lines.push(Line::from(vec![Span::styled(
                        raw_line.replace("# ", "󰉫 "),
                        Style::default()
                            .fg(Color::Magenta)
                            .add_modifier(Modifier::BOLD),
                    )]));
                } else if raw_line.starts_with("## ") {
                    lines.push(Line::from(vec![Span::styled(
                        raw_line.replace("## ", "󰉫 "),
                        Style::default()
                            .fg(Color::Blue)
                            .add_modifier(Modifier::BOLD),
                    )]));
                } else if raw_line.starts_with("- ") || raw_line.starts_with("* ") {
                    lines.push(Line::from(vec![
                        Span::styled("  • ", Style::default().fg(Color::Yellow)),
                        Span::raw(&raw_line[2..]),
                    ]));
                } else {
                    lines.push(self.parse_rich_text(raw_line));
                }
            }
        }

        if in_code_block && !code_buffer.is_empty() {
            lines.extend(self.render_boxed_code(&code_buffer, &current_lang, width));
        }

        lines
    }

    fn render_boxed_code<'a>(
        &self,
        code_lines: &[&'a str],
        label: &str,
        width: u16,
    ) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        // Ajustamos el ancho total para que quepa bien en el área de chat
        let total_box_width = (width as usize).saturating_sub(4);
        if total_box_width < 20 {
            return Vec::new();
        }

        let code_bg = Color::Rgb(2, 4, 8); // #020408 - Emulator BG
        let border_color = Color::Rgb(60, 75, 95);
        let border_style = Style::default().fg(border_color).bg(code_bg);
        let bg_style = Style::default().bg(code_bg);

        // 1. TOP BORDER: ╭─ label ───────╮
        let display_label = if label.width() > total_box_width.saturating_sub(10) {
            format!("{}...", &label[..total_box_width.saturating_sub(13)])
        } else {
            label.to_string()
        };

        // Calculamos cuántos guiones poner para que la línea mida EXACTAMENTE total_box_width
        let label_w = display_label.width();
        let dashes = total_box_width.saturating_sub(label_w + 5);
        let top_line = format!("╭─ {} {:─<width$}╮", display_label, "", width = dashes);
        lines.push(Line::from(vec![Span::styled(top_line, border_style)]));

        // 2. CONTENT
        let lang = label.split(' ').next().unwrap_or("txt");
        let syntax = self
            .ps
            .find_syntax_by_token(lang)
            .unwrap_or_else(|| self.ps.find_syntax_plain_text());
        let mut h = HighlightLines::new(syntax, &self.ts.themes["base16-ocean.dark"]);

        // El contenido útil es total_box_width - 4 (los dos bordes y sus espacios laterales)
        let content_width = total_box_width.saturating_sub(4);

        for line in code_lines {
            let mut spans = vec![Span::styled("│ ", border_style)];

            // Truncar contenido si excede el ancho visual
            let mut current_w = 0;
            let mut end_idx = 0;
            for (idx, c) in line.char_indices() {
                let cw = c.width().unwrap_or(0);
                if current_w + cw > content_width {
                    break;
                }
                current_w += cw;
                end_idx = idx + c.len_utf8();
            }
            let truncated_line = &line[..end_idx];

            // Resaltar sintaxis
            let ranges: Vec<(syntect::highlighting::Style, &str)> =
                h.highlight_line(truncated_line, &self.ps).unwrap();
            let mut row_w = 0;

            for (style, content) in ranges {
                let color = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                spans.push(Span::styled(
                    content.to_string(),
                    Style::default().fg(color).bg(code_bg),
                ));
                row_w += content.width();
            }

            // Rellenar con espacios hasta el borde derecho exacto
            if row_w < content_width {
                spans.push(Span::styled(" ".repeat(content_width - row_w), bg_style));
            }

            spans.push(Span::styled(" │", border_style));
            lines.push(Line::from(spans));
        }

        // 3. BOTTOM BORDER: ╰──────────────╯
        let bottom_line = format!(
            "╰{:─<width$}╯",
            "",
            width = total_box_width.saturating_sub(2)
        );
        lines.push(Line::from(vec![Span::styled(bottom_line, border_style)]));

        lines
    }

    fn parse_rich_text<'a>(&self, text: &'a str) -> Line<'a> {
        let mut spans = Vec::new();
        let parts = text.split("**");
        let mut is_bold = false;

        for part in parts {
            if is_bold {
                spans.push(Span::styled(
                    part.to_string(),
                    Style::default()
                        .add_modifier(Modifier::BOLD)
                        .fg(Color::Rgb(255, 213, 128)),
                )); // Piponight Palette 3
            } else {
                spans.push(Span::raw(part.to_string()));
            }
            is_bold = !is_bold;
        }
        Line::from(spans)
    }
}
