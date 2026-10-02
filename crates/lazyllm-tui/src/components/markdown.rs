use lazyllm_core::theme::Theme;
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use crate::icons::{ICON_LIST_BULLET, ICON_TERMINAL, ICON_TOOL_ACTION, ICON_HEADING, BOX_TOP_LEFT, BOX_TOP_RIGHT, BOX_BOTTOM_LEFT, BOX_BOTTOM_RIGHT, BOX_HORIZONTAL, BOX_VERTICAL};
use ratatui::style::Modifier as Mod;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const CODE_MIN_WIDTH: usize = 20;
const BOX_PADDING: usize = 5;
const BOX_INNER_PADDING: usize = 4;

pub struct MarkdownRenderer {
    ps: SyntaxSet,
    ts: ThemeSet,
    theme: Theme,
}

impl MarkdownRenderer {
    pub fn new(theme: Theme) -> Self {
        Self {
            ps: SyntaxSet::load_defaults_newlines(),
            ts: ThemeSet::load_defaults(),
            theme,
        }
    }

    pub fn parse_text(&self, text: &str, width: u16) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let mut in_code_block = false;
        let mut current_lang = String::new();
        let mut current_path = String::new();
        let mut code_buffer: Vec<String> = Vec::new();
        let mut table_buffer: Vec<String> = Vec::new();

        let content_width = (width as usize).saturating_sub(4);

        for raw_line in text.lines() {
            let trimmed = raw_line.trim();

            if in_code_block {
                if trimmed.starts_with("```") {
                    let label = if current_path.is_empty() {
                        current_lang.clone()
                    } else {
                        format!("{} (./{})", current_lang, current_path.trim_start_matches("./"))
                    };
                    let code_refs: Vec<&str> = code_buffer.iter().map(|s| s.as_str()).collect();
                    lines.extend(self.render_boxed_code(&code_refs, &label, width));
                    code_buffer.clear();
                    current_path.clear();
                    in_code_block = false;
                } else {
                    code_buffer.push(raw_line.to_string());
                }
                continue;
            }

            if trimmed.starts_with("```") {
                if !table_buffer.is_empty() {
                    lines.extend(Self::render_table_owned(&table_buffer, content_width, &self.theme));
                    table_buffer.clear();
                }
                in_code_block = true;
                let meta = trimmed.strip_prefix("```").unwrap_or("");
                let lang_part = meta.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or("txt");
                let inline_content = meta.trim_start_matches(lang_part).trim();
                if !inline_content.is_empty() {
                    code_buffer.push(inline_content.to_string());
                }
                if lang_part.contains(':') {
                    let parts: Vec<&str> = lang_part.split(':').collect();
                    current_lang = parts.get(0).unwrap_or(&"txt").trim().to_string();
                    current_path = parts.get(1).unwrap_or(&"").trim().to_string();
                } else {
                    current_lang = lang_part.trim().to_string();
                    current_path = String::new();
                }
                continue;
            }

            if Self::is_table_row(trimmed) {
                table_buffer.push(raw_line.to_string());
                continue;
            }

            if !table_buffer.is_empty() {
                lines.extend(Self::render_table_owned(&table_buffer, content_width, &self.theme));
                table_buffer.clear();
            }

            if raw_line.starts_with("# ") {
                let remainder = &raw_line[2..];
                lines.push(Line::from(vec![Span::styled(
                    format!("{}{}", ICON_HEADING, remainder),
                    Style::default().fg(self.theme.fg_h1()).add_modifier(Modifier::BOLD),
                )]));
            } else if raw_line.starts_with("## ") {
                let remainder = &raw_line[3..];
                lines.push(Line::from(vec![Span::styled(
                    format!("{}{}", ICON_HEADING, remainder),
                    Style::default().fg(self.theme.fg_h2()).add_modifier(Modifier::BOLD),
                )]));
            } else if raw_line.starts_with("> ") {
                lines.extend(Self::render_blockquote(&raw_line[2..], content_width, &self.theme));
            } else if raw_line.starts_with("- ") || raw_line.starts_with("* ") {
                lines.extend(Self::wrap_list_item_owned(&raw_line[2..], ICON_LIST_BULLET, content_width, &self.theme));
            } else if trimmed.chars().next().map_or(false, |c| c.is_ascii_digit()) && trimmed.contains(". ") {
                let dot_pos = trimmed.find(". ").unwrap_or(1);
                let num = &trimmed[..dot_pos];
                let remainder = &trimmed[dot_pos + 2..];
                let bullet = format!("{}.", num);
                lines.extend(Self::wrap_list_item_owned(remainder, &bullet, content_width, &self.theme));
            } else {
                lines.extend(Self::wrap_rich_text_owned(raw_line, content_width, &self.theme));
            }
        }

        if in_code_block && !code_buffer.is_empty() {
            let label = if current_path.is_empty() {
                current_lang.clone()
            } else {
                format!("{} (./{})", current_lang, current_path.trim_start_matches("./"))
            };
            let code_refs: Vec<&str> = code_buffer.iter().map(|s| s.as_str()).collect();
            lines.extend(self.render_boxed_code(&code_refs, &label, width));
        }
        if !table_buffer.is_empty() {
            lines.extend(Self::render_table_owned(&table_buffer, content_width, &self.theme));
        }

        lines
    }

    fn is_table_row(line: &str) -> bool {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') || !trimmed.ends_with('|') {
            return false;
        }
        let inner = trimmed.trim_start_matches('|').trim_end_matches('|');
        let pipe_count = inner.chars().filter(|c| *c == '|').count();
        pipe_count > 0
    }

    fn render_table_owned(rows: &[String], content_width: usize, theme: &Theme) -> Vec<Line<'static>> {
        if rows.is_empty() {
            return Vec::new();
        }

        let mut parsed_rows: Vec<Vec<String>> = Vec::new();
        let mut has_header = false;

        for row in rows.iter() {
            let trimmed = row.trim();
            let inner = trimmed.trim_start_matches('|').trim_end_matches('|');
            if inner.trim().chars().all(|c| c == '-' || c == ' ' || c == ':' || c == '|') {
                has_header = true;
                continue;
            }
            let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
            parsed_rows.push(cells);
        }

        if parsed_rows.is_empty() {
            return Vec::new();
        }

        let num_cols = parsed_rows.iter().map(|r| r.len()).max().unwrap_or(1);
        let mut col_widths = vec![3usize; num_cols];
        for row in &parsed_rows {
            for (i, cell) in row.iter().enumerate() {
                if i < num_cols {
                    col_widths[i] = col_widths[i].max(cell.width()).max(3);
                }
            }
        }

        let total_width: usize = col_widths.iter().sum::<usize>() + (num_cols - 1) * 3 + 2;
        if total_width > content_width {
            let scale = content_width as f64 / total_width as f64;
            col_widths = col_widths.iter().map(|w| ((*w as f64) * scale).max(3.0) as usize).collect();
        }

        let mut lines = Vec::new();

        for (row_idx, row) in parsed_rows.iter().enumerate() {
            let is_header = row_idx == 0 && has_header;
            let mut spans: Vec<Span<'static>> = Vec::new();
            spans.push(Span::styled("  ", Style::default()));

            for (col_idx, cell) in row.iter().enumerate() {
                if col_idx > 0 {
                    spans.push(Span::styled(" │ ", Style::default().fg(theme.fg_dim())));
                }
                let w = col_widths.get(col_idx).unwrap_or(&3);
                let padded = format!("{:width$}", cell, width = *w);
                let style = if is_header {
                    Style::default().fg(theme.fg_table_header()).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.fg_table_cell())
                };
                spans.push(Span::styled(padded, style));
            }

            lines.push(Line::from(spans));

            if is_header {
                let mut sep_spans: Vec<Span<'static>> = Vec::new();
                sep_spans.push(Span::styled("  ", Style::default()));
                for (col_idx, w) in col_widths.iter().enumerate() {
                    if col_idx > 0 {
                        sep_spans.push(Span::styled(" ─ ", Style::default().fg(theme.fg_dim())));
                    }
                    sep_spans.push(Span::styled("─".repeat(*w), Style::default().fg(theme.fg_dim())));
                }
                lines.push(Line::from(sep_spans));
            }
        }

        lines
    }

    fn render_blockquote(text: &str, content_width: usize, theme: &Theme) -> Vec<Line<'static>> {
        let indent = "   ┃ ";
        let indent_width = indent.width();
        let inner_width = content_width.saturating_sub(indent_width);
        let wrapped = Self::wrap_rich_text_owned(text, inner_width, theme);
        let mut lines = Vec::new();
        let border_style = Style::default().fg(theme.border_blockquote());
        let text_style = Style::default().fg(theme.fg_blockquote()).add_modifier(Mod::ITALIC);

        for line in &wrapped {
            let mut spans: Vec<Span<'static>> = vec![Span::styled(indent.to_string(), border_style)];
            for span in &line.spans {
                let content = span.content.as_ref();
                spans.push(Span::styled(content.to_string(), text_style));
            }
            lines.push(Line::from(spans));
        }

        if lines.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(indent.to_string(), border_style),
            ]));
        }

        lines
    }

    fn wrap_rich_text_owned(text: &str, max_width: usize, theme: &Theme) -> Vec<Line<'static>> {
        if text.is_empty() {
            return vec![Line::raw("")];
        }
        if max_width == 0 {
            return vec![Line::from(Self::parse_inline_spans_owned(text, theme))];
        }

        let tokens = Self::tokenize_inline_owned(text, theme);

        let mut result_lines = Vec::new();
        let mut current_spans: Vec<Span<'static>> = Vec::new();
        let mut current_width: usize = 0;

        for token in &tokens {
            match token {
                OwnedToken::Space => {
                    if current_width + 1 <= max_width {
                        current_spans.push(Span::raw(" "));
                        current_width += 1;
                    } else if current_width > 0 {
                        result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                        current_width = 0;
                    }
                }
                OwnedToken::Segment { text: w, style: s } => {
                    let ww = w.width();
                    if current_width == 0 {
                        current_spans.push(Span::styled(w.clone(), *s));
                        current_width += ww;
                        if ww > max_width {
                            result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                            current_width = 0;
                        }
                    } else if current_width + ww <= max_width {
                        current_spans.push(Span::styled(w.clone(), *s));
                        current_width += ww;
                    } else {
                        result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                        current_spans.push(Span::styled(w.clone(), *s));
                        current_width = ww;
                        if ww > max_width {
                            result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                            current_width = 0;
                        }
                    }
                }
            }
        }

        if !current_spans.is_empty() {
            result_lines.push(Line::from(current_spans));
        }

        if result_lines.is_empty() {
            result_lines.push(Line::raw(""));
        }

        result_lines
    }

    fn wrap_list_item_owned(text: &str, bullet: &str, max_width: usize, theme: &Theme) -> Vec<Line<'static>> {
        if max_width == 0 {
            return vec![Line::from(vec![
                Span::styled(bullet.to_string(), Style::default().fg(theme.fg_system())),
                Span::styled(text.to_string(), Style::default()),
            ])];
        }

        let bullet_width = bullet.width();
        let first_width = max_width.saturating_sub(bullet_width);
        let indent = "    ";
        let cont_width = max_width.saturating_sub(indent.width());

        let tokens = Self::tokenize_inline_owned(text, theme);

        let mut result_lines = Vec::new();
        let mut is_first_line = true;
        let mut token_idx = 0;

        while token_idx < tokens.len() {
            let available = if is_first_line { first_width } else { cont_width };
            let (prefix, prefix_w) = if is_first_line {
                (Span::styled(bullet.to_string(), Style::default().fg(theme.fg_system())), bullet_width)
            } else {
                (Span::raw(indent), indent.width())
            };

            let mut current_spans = vec![prefix];
            let mut current_width = prefix_w;

            while token_idx < tokens.len() {
                match &tokens[token_idx] {
                    OwnedToken::Space => {
                        if current_width + 1 <= max_width {
                            current_spans.push(Span::raw(" "));
                            current_width += 1;
                            token_idx += 1;
                        } else {
                            token_idx += 1;
                            break;
                        }
                    }
                    OwnedToken::Segment { text: w, style: s } => {
                        let ww = w.width();
                        if current_width == prefix_w {
                            if ww <= available {
                                current_spans.push(Span::styled(w.clone(), *s));
                                current_width += ww;
                                token_idx += 1;
                            } else {
                                current_spans.push(Span::styled(w.clone(), *s));
                                current_width += ww;
                                token_idx += 1;
                                break;
                            }
                        } else if current_width + ww <= max_width {
                            current_spans.push(Span::styled(w.clone(), *s));
                            current_width += ww;
                            token_idx += 1;
                        } else {
                            break;
                        }
                    }
                }
            }

            result_lines.push(Line::from(std::mem::take(&mut current_spans)));
            is_first_line = false;
        }

        if result_lines.is_empty() {
            result_lines.push(Line::from(vec![
                Span::styled(bullet.to_string(), Style::default().fg(theme.fg_system())),
            ]));
        }

        result_lines
    }

    fn parse_inline_spans_owned(text: &str, theme: &Theme) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        let mut is_bold = false;
        let mut in_code = false;
        let mut current = String::new();
        let mut chars = text.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '`' {
                if in_code {
                    in_code = false;
                    if !current.is_empty() {
                        spans.push(Span::styled(
                            format!(" {} ", current),
                            Style::default().fg(theme.fg_inline_code()).bg(theme.bg_inline_code()),
                        ));
                        current.clear();
                    }
                    continue;
                } else {
                    if !current.is_empty() {
                        let style = if is_bold {
                            Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
                        } else {
                            Style::default()
                        };
                        spans.push(Span::styled(current.clone(), style));
                        current.clear();
                    }
                    in_code = true;
                    continue;
                }
            }

            if in_code {
                current.push(c);
                continue;
            }

            if c == '*' && chars.peek() == Some(&'*') {
                if !current.is_empty() {
                    let style = if is_bold {
                        Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
                    } else {
                        Style::default()
                    };
                    spans.push(Span::styled(current.clone(), style));
                    current.clear();
                }
                chars.next();
                is_bold = !is_bold;
                continue;
            }

            current.push(c);
        }

        if !current.is_empty() {
            let style = if in_code {
                Style::default().fg(theme.fg_inline_code()).bg(theme.bg_inline_code())
            } else if is_bold {
                Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
            } else {
                Style::default()
            };
            if in_code {
                spans.push(Span::styled(format!(" {} ", current), style));
            } else {
                spans.push(Span::styled(current, style));
            }
        }

        spans
    }

    fn tokenize_inline_owned(text: &str, theme: &Theme) -> Vec<OwnedToken> {
        let mut tokens = Vec::new();
        let mut is_bold = false;
        let mut in_code = false;
        let mut current = String::new();
        let mut chars = text.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '`' {
                if in_code {
                    in_code = false;
                    if !current.is_empty() {
                        tokens.push(OwnedToken::Segment {
                            text: format!(" {} ", current),
                            style: Style::default().fg(theme.fg_inline_code()).bg(theme.bg_inline_code()),
                        });
                        current.clear();
                    }
                    continue;
                } else {
                    if !current.is_empty() {
                        let style = if is_bold {
                            Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
                        } else {
                            Style::default()
                        };
                        let words: Vec<&str> = current.split_whitespace().collect();
                        for (i, word) in words.iter().enumerate() {
                            if i > 0 || !tokens.is_empty() && !matches!(tokens.last(), Some(OwnedToken::Space)) {
                                tokens.push(OwnedToken::Space);
                            }
                            tokens.push(OwnedToken::Segment { text: word.to_string(), style });
                        }
                        current.clear();
                    }
                    in_code = true;
                    continue;
                }
            }

            if in_code {
                current.push(c);
                continue;
            }

            if c == '*' && chars.peek() == Some(&'*') {
                if !current.is_empty() {
                    let style = if is_bold {
                        Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
                    } else {
                        Style::default()
                    };
                    let words: Vec<&str> = current.split_whitespace().collect();
                    for (i, word) in words.iter().enumerate() {
                        if i > 0 || !tokens.is_empty() && !matches!(tokens.last(), Some(OwnedToken::Space)) {
                            tokens.push(OwnedToken::Space);
                        }
                        tokens.push(OwnedToken::Segment { text: word.to_string(), style });
                    }
                    current.clear();
                }
                chars.next();
                is_bold = !is_bold;
                continue;
            }

            if c.is_whitespace() {
                if !current.is_empty() {
                    let style = if is_bold {
                        Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
                    } else {
                        Style::default()
                    };
                    if !tokens.is_empty() && !matches!(tokens.last(), Some(OwnedToken::Space)) {
                        tokens.push(OwnedToken::Space);
                    }
                    tokens.push(OwnedToken::Segment { text: current.clone(), style });
                    current.clear();
                }
                if !tokens.is_empty() && !matches!(tokens.last(), Some(OwnedToken::Space)) {
                    tokens.push(OwnedToken::Space);
                }
            } else {
                current.push(c);
            }
        }

        if !current.is_empty() {
            let style = if in_code {
                Style::default().fg(theme.fg_inline_code()).bg(theme.bg_inline_code())
            } else if is_bold {
                Style::default().add_modifier(Modifier::BOLD).fg(theme.fg_bold())
            } else {
                Style::default()
            };
            if !tokens.is_empty() && !matches!(tokens.last(), Some(OwnedToken::Space)) {
                tokens.push(OwnedToken::Space);
            }
            if in_code {
                tokens.push(OwnedToken::Segment { text: format!(" {} ", current), style });
            } else {
                tokens.push(OwnedToken::Segment { text: current, style });
            }
        }

        tokens
    }

    fn render_boxed_code(
        &self,
        code_lines: &[&str],
        label: &str,
        width: u16,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let total_box_width = (width as usize).saturating_sub(4).min(width as usize);
        if total_box_width < CODE_MIN_WIDTH {
            return Vec::new();
        }

        let is_terminal = label.contains("tool_result") || label.contains("stdout") || label.contains("terminal") || label.contains("shell");
        let is_thinking = label.contains("thinking");
        let is_tool_call = label.contains("tool_call");
        let is_diff = label.starts_with("diff") || label.starts_with("patch");

        let border_color = if is_terminal {
            self.theme.border_terminal()
        } else if is_thinking {
            self.theme.border_thinking()
        } else if is_tool_call {
            self.theme.border_tool()
        } else {
            self.theme.border_code()
        };

        let border_style = Style::default().fg(border_color);

        let display_label = if is_terminal {
            format!(" {}SHELL ", ICON_TERMINAL)
        } else if is_thinking {
            " THINKING ".to_string()
        } else if is_tool_call {
            format!(" {}AGENT ACTION ", ICON_TOOL_ACTION)
        } else if label.width() > total_box_width.saturating_sub(10) {
            format!("{}...", &label[..total_box_width.saturating_sub(13)])
        } else {
            label.to_string()
        };

        let label_w = display_label.width();
        let dashes = total_box_width.saturating_sub(label_w + BOX_PADDING);
        let top_line = format!("{}─ {} {:─<width$}{}", BOX_TOP_LEFT, display_label, "", BOX_TOP_RIGHT, width = dashes);
        lines.push(Line::from(vec![Span::styled(top_line, border_style)]));

        let lang = label.split(' ').next().unwrap_or("txt");
        let syntax = self
            .ps
            .find_syntax_by_token(lang)
            .unwrap_or_else(|| self.ps.find_syntax_plain_text());
        let mut h = HighlightLines::new(syntax, &self.ts.themes["base16-ocean.dark"]);

        let content_width = total_box_width.saturating_sub(BOX_INNER_PADDING);

        for line in code_lines {
            let mut spans = vec![Span::styled(format!("{} ", BOX_VERTICAL), border_style)];

            if is_diff {
                let trimmed = line.trim_start();
                let fg = if trimmed.starts_with("+") && !trimmed.starts_with("+++") {
                    self.theme.diff_added()
                } else if trimmed.starts_with("-") && !trimmed.starts_with("---") {
                    self.theme.diff_removed()
                } else if trimmed.starts_with("@@") {
                    self.theme.diff_hunk()
                } else if trimmed.starts_with("diff ") || trimmed.starts_with("--- ") || trimmed.starts_with("+++ ") || trimmed.starts_with("index ") {
                    self.theme.diff_meta()
                } else {
                    self.theme.diff_default()
                };
                let text = format!("  {}", line);
                let row_w = text.chars().count();
                spans.push(Span::styled(text, Style::default().fg(fg)));
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            } else if is_thinking {
                let text = format!("  {}", line);
                let row_w = text.chars().count();
                spans.push(Span::styled(text, Style::default().fg(self.theme.fg_thinking()).add_modifier(Mod::ITALIC)));
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            } else if is_terminal {
                let truncated = if line.chars().count() > content_width {
                    let mut count = 0;
                    let mut end = 0;
                    for (i, c) in line.char_indices() {
                        if count >= content_width { break; }
                        count += 1;
                        end = i + c.len_utf8();
                    }
                    format!("{}…", &line[..end])
                } else {
                    line.to_string()
                };

                spans.push(Span::styled(truncated.clone(), Style::default().fg(self.theme.fg_terminal())));
                let row_w = truncated.chars().count();
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            } else {
                let mut char_count = 0;
                let mut end_idx = 0;
                for (idx, c) in line.char_indices() {
                    if char_count >= content_width {
                        break;
                    }
                    char_count += 1;
                    end_idx = idx + c.len_utf8();
                }
                let truncated_line = &line[..end_idx];

                let ranges: Vec<(syntect::highlighting::Style, &str)> =
                    h.highlight_line(truncated_line, &self.ps).unwrap();
                let mut row_w = 0;

                for (style, content) in ranges {
                    let color = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                    spans.push(Span::styled(
                        content.to_string(),
                        Style::default().fg(color),
                    ));
                    row_w += content.width();
                }

                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            }

            spans.push(Span::styled(format!(" {}", BOX_VERTICAL), border_style));
            lines.push(Line::from(spans));
        }

        let bottom_line = format!(
            "{}{:─<width$}{}",
            BOX_BOTTOM_LEFT, "", BOX_BOTTOM_RIGHT,
            width = total_box_width.saturating_sub(2)
        );
        lines.push(Line::from(vec![Span::styled(bottom_line, border_style)]));

        lines
    }
}

enum OwnedToken {
    Space,
    Segment { text: String, style: Style },
}
