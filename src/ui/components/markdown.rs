use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use crate::ui::icons::{ICON_LIST_BULLET, ICON_TERMINAL, ICON_TOOL_ACTION,BOX_TOP_LEFT, BOX_TOP_RIGHT, BOX_BOTTOM_LEFT, BOX_BOTTOM_RIGHT, BOX_HORIZONTAL, BOX_VERTICAL};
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

        let content_width = (width as usize).saturating_sub(4);

        for raw_line in text.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with("```") {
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
                    // FIX: Use slicing instead of replace() to keep the 'a lifetime
                    let meta = trimmed.strip_prefix("```").unwrap_or("");
                    
                    // Extract language and potential inline content
                    let lang_part = meta.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or("txt");
                    
                    // Capture anything after the language as the first line of the block
                    let inline_content = meta.trim_start_matches(lang_part).trim();
                    if !inline_content.is_empty() {
                        code_buffer.push(inline_content);
                    }

                    if lang_part.contains(':') {
                        let parts: Vec<&str> = lang_part.split(':').collect();
                        current_lang = parts.get(0).unwrap_or(&"txt").trim().to_string();
                        current_path = parts.get(1).unwrap_or(&"").trim().to_string();
                    } else {
                        current_lang = lang_part.trim().to_string();
                        current_path = String::new();
                    }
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
                    lines.extend(Self::wrap_list_item(&raw_line[2..], ICON_LIST_BULLET, content_width));
                } else {
                    lines.extend(Self::wrap_rich_text(raw_line, content_width));
                }
            }
        }

        if in_code_block && !code_buffer.is_empty() {
            lines.extend(self.render_boxed_code(&code_buffer, &current_lang, width));
        }

        lines
    }

    fn wrap_rich_text<'a>(text: &'a str, max_width: usize) -> Vec<Line<'a>> {
        if text.is_empty() {
            return vec![Line::raw("")];
        }
        if max_width == 0 {
            return vec![Line::from(Self::parse_bold_spans(text))];
        }

        let tokens = Self::tokenize_bold(text);

        let mut result_lines = Vec::new();
        let mut current_spans: Vec<Span<'a>> = Vec::new();
        let mut current_width: usize = 0;

        for token in &tokens {
            match token {
                RichToken::Space => {
                    if current_width + 1 <= max_width {
                        current_spans.push(Span::raw(" "));
                        current_width += 1;
                    } else if current_width > 0 {
                        result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                        current_width = 0;
                    }
                }
                RichToken::Word { text: w, style: s } => {
                    let ww = w.width();
                    if current_width == 0 {
                        current_spans.push(Span::styled(*w, *s));
                        current_width += ww;
                        if ww > max_width {
                            result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                            current_width = 0;
                        }
                    } else if current_width + ww <= max_width {
                        current_spans.push(Span::styled(*w, *s));
                        current_width += ww;
                    } else {
                        result_lines.push(Line::from(std::mem::take(&mut current_spans)));
                        current_spans.push(Span::styled(*w, *s));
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

    fn wrap_list_item<'a>(text: &'a str, bullet: &'a str, max_width: usize) -> Vec<Line<'a>> {
    #[allow(unused_assignments)]
        if max_width == 0 {
            return vec![Line::from(vec![
                Span::styled(bullet, Style::default().fg(Color::Yellow)),
                Span::raw(text),
            ])];
        }

        let bullet_width = bullet.width();
        let first_width = max_width.saturating_sub(bullet_width);
        let indent = "    ";
        let cont_width = max_width.saturating_sub(indent.width());

        let tokens = Self::tokenize_bold(text);

        let mut result_lines = Vec::new();
        let mut current_spans: Vec<Span<'a>> = vec![Span::styled(bullet, Style::default().fg(Color::Yellow))];
        let mut current_width: usize = bullet_width;
        let mut is_first_line = true;
        let mut token_idx = 0;

        while token_idx < tokens.len() {
            let available = if is_first_line { first_width } else { cont_width };
            let prefix: Span<'a> = if is_first_line {
                Span::styled(bullet, Style::default().fg(Color::Yellow))
            } else {
                Span::raw(indent)
            };
            let prefix_w = if is_first_line { bullet_width } else { indent.width() };

            current_spans = vec![prefix];
            current_width = prefix_w;

            while token_idx < tokens.len() {
                match &tokens[token_idx] {
                    RichToken::Space => {
                        if current_width + 1 <= max_width {
                            current_spans.push(Span::raw(" "));
                            current_width += 1;
                            token_idx += 1;
                        } else {
                            // Consume the space so it doesn't appear at start of next line
                            token_idx += 1;
                            break;
                        }
                    }
                    RichToken::Word { text: w, style: s } => {
                        let ww = w.width();
                        if current_width == prefix_w {
                            if ww <= available {
                                current_spans.push(Span::styled(*w, *s));
                                current_width += ww;
                                token_idx += 1;
                            } else {
                                current_spans.push(Span::styled(*w, *s));
                                current_width += ww;
                                token_idx += 1;
                                break;
                            }
                        } else if current_width + ww <= max_width {
                            current_spans.push(Span::styled(*w, *s));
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
                Span::styled(bullet, Style::default().fg(Color::Yellow)),
            ]));
        }

        result_lines
    }

    fn parse_bold_spans<'a>(text: &'a str) -> Vec<Span<'a>> {
        let mut spans = Vec::new();
        let mut is_bold = false;
        for part in text.split("**") {
            if !part.is_empty() {
                if is_bold {
                    spans.push(Span::styled(
                        part,
                        Style::default()
                            .add_modifier(Modifier::BOLD)
                            .fg(Color::Rgb(255, 213, 128)),
                    ));
                } else {
                    spans.push(Span::raw(part));
                }
            }
            is_bold = !is_bold;
        }
        spans
    }

    fn tokenize_bold<'a>(text: &'a str) -> Vec<RichToken<'a>> {
        let mut tokens = Vec::new();
        let mut is_bold = false;
        for part in text.split("**") {
            if !part.is_empty() {
                let style = if is_bold {
                    Style::default()
                        .add_modifier(Modifier::BOLD)
                        .fg(Color::Rgb(255, 213, 128))
                } else {
                    Style::default()
                };

                let mut current_pos = 0;
                let part_chars: Vec<char> = part.chars().collect();
                
                while current_pos < part_chars.len() {
                    if part_chars[current_pos].is_whitespace() {
                        let start = current_pos;
                        while current_pos < part_chars.len() && part_chars[current_pos].is_whitespace() {
                            current_pos += 1;
                        }
                        // For simplicity in wrapping, we emit a single Space token for any whitespace run
                        // but we could also preserve the exact string if needed.
                        tokens.push(RichToken::Space);
                    } else {
                        let start_byte = part.char_indices().nth(current_pos).unwrap().0;
                        while current_pos < part_chars.len() && !part_chars[current_pos].is_whitespace() {
                            current_pos += 1;
                        }
                        let end_byte = if current_pos < part_chars.len() {
                            part.char_indices().nth(current_pos).unwrap().0
                        } else {
                            part.len()
                        };
                        tokens.push(RichToken::Word { text: &part[start_byte..end_byte], style });
                    }
                }
            }
            is_bold = !is_bold;
        }
        tokens
    }

    fn render_boxed_code<'a>(
        &self,
        code_lines: &[&'a str],
        label: &str,
        width: u16,
    ) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        let total_box_width = (width as usize).saturating_sub(4);
        if total_box_width < 20 {
            return Vec::new();
        }

        let code_bg = Color::Rgb(2, 4, 8);
        let is_terminal = label.contains("tool_result") || label.contains("stdout") || label.contains("terminal") || label.contains("shell");
        let is_tool_call = label.contains("tool_call");
        let is_diff = label.starts_with("diff") || label.starts_with("patch");
        
        let border_color = if is_terminal {
            Color::Cyan
        } else if is_tool_call {
            Color::Yellow
        } else {
            Color::Rgb(60, 75, 95)
        };
        
        let border_style = Style::default().fg(border_color).bg(code_bg);
        let bg_style = Style::default().bg(code_bg);

        let display_label = if is_terminal {
            format!(" {}TERMINAL ", ICON_TERMINAL)
        } else if is_tool_call {
            format!(" {}AGENT ACTION ", ICON_TOOL_ACTION)
        } else if label.width() > total_box_width.saturating_sub(10) {
            format!("{}...", &label[..total_box_width.saturating_sub(13)])
        } else {
            label.to_string()
        };

        let label_w = display_label.width();
        let dashes = total_box_width.saturating_sub(label_w + 5);
        let top_line = format!("{}─ {} {:─<width$}{}", BOX_TOP_LEFT, display_label, "", BOX_TOP_RIGHT, width = dashes);
        lines.push(Line::from(vec![Span::styled(top_line, border_style)]));

        let lang = label.split(' ').next().unwrap_or("txt");
        let syntax = self
            .ps
            .find_syntax_by_token(lang)
            .unwrap_or_else(|| self.ps.find_syntax_plain_text());
        let mut h = HighlightLines::new(syntax, &self.ts.themes["base16-ocean.dark"]);

        let content_width = total_box_width.saturating_sub(4);

        for line in code_lines {
            let mut spans = vec![Span::styled(format!("{} ", BOX_VERTICAL), border_style)];

            if is_diff {
                // Delta-style diff rendering
                let trimmed = line.trim_start();
                let fg = if trimmed.starts_with("+") && !trimmed.starts_with("+++") {
                    Color::Rgb(80, 250, 123)
                } else if trimmed.starts_with("-") && !trimmed.starts_with("---") {
                    Color::Rgb(255, 85, 85)
                } else if trimmed.starts_with("@@") {
                    Color::Rgb(139, 233, 253)
                } else if trimmed.starts_with("diff ") || trimmed.starts_with("--- ") || trimmed.starts_with("+++ ") || trimmed.starts_with("index ") {
                    Color::Rgb(189, 147, 249)
                } else {
                    Color::Rgb(248, 248, 242)
                };
                let text = format!("  {}", line);
                let row_w = text.chars().count();
                spans.push(Span::styled(text, Style::default().fg(fg).bg(code_bg)));
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), bg_style));
                }
            } else if is_terminal {
                // Raw green terminal text for results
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
                
                spans.push(Span::styled(truncated.clone(), Style::default().fg(Color::LightGreen).bg(code_bg)));
                let row_w = truncated.chars().count();
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), bg_style));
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
                        Style::default().fg(color).bg(code_bg),
                    ));
                    row_w += content.width();
                }

                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), bg_style));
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

enum RichToken<'a> {
    Space,
    Word { text: &'a str, style: Style },
}
