//! Markdown rendering for the chat area.
//!
//! Parsing is delegated to `pulldown-cmark` (CommonMark + GFM), which gives
//! us correct handling of all tags (headings h1-h6, emphasis, strong,
//! strikethrough, links, images, rules, nested lists, task lists, tables,
//! blockquotes, footnotes). We walk the event stream and map it to ratatui
//! `Line`/`Span` using the active `Theme`, so every colour is theme-aware.

use lazyllm_core::theme::Theme;
use crate::icons::{
    ICON_LIST_BULLET, ICON_TERMINAL, ICON_TOOL_ACTION,
    BOX_TOP_LEFT, BOX_TOP_RIGHT, BOX_BOTTOM_LEFT, BOX_BOTTOM_RIGHT,
    BOX_HORIZONTAL, BOX_VERTICAL,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, HeadingLevel};
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const CODE_MIN_WIDTH: usize = 20;
const BOX_PADDING: usize = 5;
const BOX_INNER_PADDING: usize = 4;

/// Heading icons by level (1-6) for visual hierarchy.
const HEADING_ICONS: [&str; 6] = ["󰉫 ", "󰉬 ", "󰉭 ", "󰉮 ", "󰉯 ", "󰉰 "];

/// Syntect assets are expensive to load (~tens of ms); load them once per
/// process and share them across every renderer instance.
static SYNTAX_SET: std::sync::LazyLock<SyntaxSet> =
    std::sync::LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: std::sync::LazyLock<ThemeSet> = std::sync::LazyLock::new(ThemeSet::load_defaults);

pub struct MarkdownRenderer {
    ps: &'static SyntaxSet,
    ts: &'static ThemeSet,
    theme: Theme,
}

/// Accumulated inline style state while walking the event stream.
#[derive(Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}

impl MarkdownRenderer {
    pub fn new(theme: Theme) -> Self {
        Self {
            ps: &SYNTAX_SET,
            ts: &THEME_SET,
            theme,
        }
    }

    /// Parse markdown `text` and produce styled, wrapped terminal lines.
    pub fn parse_text(&self, text: &str, width: u16) -> Vec<Line<'static>> {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);
        options.insert(Options::ENABLE_FOOTNOTES);

        let content_width = (width as usize).saturating_sub(4).max(1);
        let mut renderer = BlockRenderer::new(content_width, self);

        for event in Parser::new_ext(text, options) {
            renderer.handle(event);
        }
        renderer.finish()
    }

    /// Render a fenced code block with syntect highlighting inside a box.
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
        // Theme-aware syntect theme selection with fallback.
        let syntax_theme = self
            .ts
            .themes
            .get(self.theme.syntax_theme())
            .or_else(|| self.ts.themes.get("base16-ocean.dark"));
        let mut h = HighlightLines::new(syntax, syntax_theme.unwrap());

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
                spans.push(Span::styled(text, Style::default().fg(self.theme.fg_thinking()).add_modifier(Modifier::ITALIC)));
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            } else if is_terminal {
                let truncated = truncate_to_width(line, content_width);
                spans.push(Span::styled(truncated.clone(), Style::default().fg(self.theme.fg_terminal())));
                let row_w = truncated.chars().count();
                if row_w < content_width {
                    spans.push(Span::styled(" ".repeat(content_width - row_w), Style::default()));
                }
            } else {
                let truncated_line = truncate_to_width(line, content_width);
                let ranges: Vec<(syntect::highlighting::Style, &str)> =
                    h.highlight_line(&truncated_line, self.ps).unwrap();
                let mut row_w = 0;
                for (style, content) in ranges {
                    let color = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                    spans.push(Span::styled(content.to_string(), Style::default().fg(color)));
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

impl Default for MarkdownRenderer {
    fn default() -> Self {
        Self::new(Theme::default())
    }
}

/// Truncate a string to at most `max` display columns (char-boundary safe).
fn truncate_to_width(s: &str, max: usize) -> String {
    let mut count = 0;
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let w = UnicodeWidthChar::width(c).unwrap_or(1);
        if count + w > max {
            return format!("{}…", &s[..end]);
        }
        count += w;
        end = i + c.len_utf8();
    }
    s.to_string()
}

/// A running list of styled spans for one logical output line.
#[derive(Default)]
struct LineBuf {
    spans: Vec<Span<'static>>,
}

impl LineBuf {
    fn push(&mut self, text: &str, style: Style) {
        if !text.is_empty() {
            self.spans.push(Span::styled(text.to_string(), style));
        }
    }
    fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
    fn take(&mut self) -> Vec<Span<'static>> {
        std::mem::take(&mut self.spans)
    }
}

/// Stateful event consumer that turns pulldown-cmark events into ratatui lines.
struct BlockRenderer<'a> {
    parent: &'a MarkdownRenderer,
    theme: &'a Theme,
    content_width: usize,
    // Output
    lines: Vec<Line<'static>>,
    current: LineBuf,
    // Inline style stack
    style: InlineStyle,
    // Block state
    heading_level: Option<u8>,
    list_stack: Vec<Option<u64>>, // None = unordered, Some(n) = ordered counter
    blockquote_depth: usize,
    in_code_block: bool,
    code_lang: String,
    code_buffer: Vec<String>,
    in_table: bool,
    table_rows: Vec<Vec<String>>,
    table_current_row: Vec<String>,
    table_cell: String,
    in_table_head: bool,
    link_text: String,
    in_image: bool,
    image_alt: String,
}

impl<'a> BlockRenderer<'a> {
    fn new(content_width: usize, parent: &'a MarkdownRenderer) -> Self {
        Self {
            parent,
            theme: &parent.theme,
            content_width,
            lines: Vec::new(),
            current: LineBuf::default(),
            style: InlineStyle::default(),
            heading_level: None,
            list_stack: Vec::new(),
            blockquote_depth: 0,
            in_code_block: false,
            code_lang: String::new(),
            code_buffer: Vec::new(),
            in_table: false,
            table_rows: Vec::new(),
            table_current_row: Vec::new(),
            table_cell: String::new(),
            in_table_head: false,
            link_text: String::new(),
            in_image: false,
            image_alt: String::new(),
        }
    }

    /// Current inline style resolved against the theme.
    fn style_for(&self) -> Style {
        let mut s = Style::default();
        if self.style.code {
            return Style::default()
                .fg(self.theme.fg_inline_code())
                .bg(self.theme.bg_inline_code());
        }
        if self.style.link {
            s = s.fg(self.theme.accent_primary()).add_modifier(Modifier::UNDERLINED);
        }
        if self.style.bold {
            s = s.add_modifier(Modifier::BOLD).fg(self.theme.fg_bold());
        }
        if self.style.italic {
            s = s.add_modifier(Modifier::ITALIC);
        }
        if self.style.strike {
            s = s.add_modifier(Modifier::CROSSED_OUT);
        }
        s
    }

    fn heading_color(&self, level: u8) -> Color {
        match level {
            1 => self.theme.fg_h1(),
            2 => self.theme.fg_h2(),
            3 => self.theme.fg_h3(),
            4 => self.theme.fg_h4(),
            5 => self.theme.fg_h5(),
            _ => self.theme.fg_h6(),
        }
    }

    fn flush_line(&mut self) {
        if !self.current.is_empty() {
            let spans = self.current.take();
            self.lines.push(Line::from(spans));
        }
    }

    fn ensure_line(&mut self) {
        // no-op; kept for symmetry
    }

    fn push_text(&mut self, text: &str) {
        // Soft/hard breaks are handled by callers; here we just append.
        let style = if let Some(level) = self.heading_level {
            Style::default()
                .fg(self.heading_color(level))
                .add_modifier(Modifier::BOLD)
        } else {
            self.style_for()
        };
        self.current.push(text, style);
    }

    /// Word-wrap the current logical line's spans and emit as terminal lines.
    fn wrap_and_emit_current(&mut self, indent: String, indent_style: Style) {
        // Reset heading on emit
        let spans = self.current.take();
        if spans.is_empty() {
            self.heading_level = None;
            return;
        }
        let avail = self.content_width.saturating_sub(indent.width());
        let wrapped = wrap_spans(&spans, avail.max(1));
        for (i, mut line_spans) in wrapped.into_iter().enumerate() {
            let mut out = Vec::new();
            if i == 0 && !indent.is_empty() {
                out.push(Span::styled(indent.clone(), indent_style));
            } else if !indent.is_empty() {
                out.push(Span::styled(" ".repeat(indent.width()), Style::default()));
            }
            out.append(&mut line_spans);
            self.lines.push(Line::from(out));
        }
        self.heading_level = None;
    }

    fn handle(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag) => self.end_tag(tag),
            Event::Text(text) => {
                if self.in_code_block {
                    // handled by text accumulation below
                    for l in text.split('\n') {
                        self.code_buffer.push(l.to_string());
                    }
                } else if self.in_table {
                    self.table_cell.push_str(&text);
                } else if self.in_image {
                    self.image_alt.push_str(&text);
                } else if self.heading_level.is_some() {
                    self.push_text(&text);
                    self.wrap_and_emit_current(String::new(), Style::default());
                } else {
                    self.push_text(&text);
                }
            }
            Event::Code(code) if self.in_table => {
                // Cells are collected as plain text; pushing to `current`
                // made the code spans escape the table.
                self.table_cell.push_str(&code);
            }
            Event::Code(code) => {
                let style = Style::default()
                    .fg(self.theme.fg_inline_code())
                    .bg(self.theme.bg_inline_code());
                self.current.push(&format!(" {} ", code), style);
            }
            Event::SoftBreak => {
                self.current.push(" ", Style::default());
            }
            Event::HardBreak => {
                self.wrap_and_emit_current(self.current_indent_prefix(), self.current_indent_style());
            }
            Event::Rule => {
                self.flush_line();
                let w = self.content_width.min(60);
                self.lines.push(Line::from(vec![Span::styled(
                    BOX_HORIZONTAL.repeat(w),
                    Style::default().fg(self.theme.fg_divider()),
                )]));
            }
            Event::TaskListMarker(checked) => {
                let mark = if checked { "☑ " } else { "☐ " };
                self.current.push(mark, Style::default().fg(self.theme.fg_list_marker()));
            }
            Event::FootnoteReference(name) => {
                self.current.push(&format!("[^{}]", name), Style::default().fg(self.theme.fg_dim()));
            }
            Event::Html(_) | Event::InlineHtml(_) => {
                // Raw HTML is not rendered in the terminal.
            }
            _ => {}
        }
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.flush_line();
                self.heading_level = Some(heading_level_num(level));
                let icon = HEADING_ICONS[(heading_level_num(level) as usize - 1).min(5)];
                let style = Style::default()
                    .fg(self.heading_color(heading_level_num(level)))
                    .add_modifier(Modifier::BOLD);
                self.current.push(icon, style);
            }
            Tag::BlockQuote(_) => {
                self.flush_line();
                self.blockquote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush_line();
                self.in_code_block = true;
                self.code_buffer.clear();
                self.code_lang = match kind {
                    pulldown_cmark::CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("txt").to_string()
                    }
                    pulldown_cmark::CodeBlockKind::Indented => "txt".to_string(),
                };
            }
            Tag::List(start) => {
                self.flush_line();
                self.list_stack.push(start);
            }
            Tag::Item => {
                self.flush_line();
                let depth = self.list_stack.len().saturating_sub(1);
                let indent = "  ".repeat(depth);
                let marker = match self.list_stack.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{}. ", n);
                        *n += 1;
                        m
                    }
                    _ => format!("{} ", ICON_LIST_BULLET),
                };
                self.current.push(
                    &format!("{}{}", indent, marker),
                    Style::default().fg(self.theme.fg_list_marker()),
                );
            }
            Tag::Emphasis => self.style.italic = true,
            Tag::Strong => self.style.bold = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { .. } => {
                self.style.link = true;
                self.link_text.clear();
            }
            Tag::Image { .. } => {
                self.in_image = true;
                self.image_alt.clear();
            }
            Tag::Table(_) => {
                self.flush_line();
                self.in_table = true;
                self.table_rows.clear();
            }
            Tag::TableHead => {
                self.in_table_head = true;
                self.table_current_row.clear();
            }
            Tag::TableRow => {
                self.table_current_row.clear();
            }
            Tag::TableCell => {
                self.table_cell.clear();
            }
            _ => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.wrap_and_emit_current(self.current_indent_prefix(), self.current_indent_style());
            }
            TagEnd::Heading(_) => {
                self.wrap_and_emit_current(String::new(), Style::default());
            }
            TagEnd::BlockQuote(_) => {
                self.wrap_and_emit_current(self.current_indent_prefix(), self.current_indent_style());
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                let label = self.code_lang.clone();
                let refs: Vec<&str> = self.code_buffer.iter().map(|s| s.as_str()).collect();
                let rendered = self.render_code_block_via(&refs, &label);
                self.lines.extend(rendered);
                self.code_buffer.clear();
            }
            TagEnd::List(_) => {
                self.list_stack.pop();
                self.flush_line();
            }
            TagEnd::Item => {
                self.wrap_and_emit_current(self.current_indent_prefix(), self.current_indent_style());
            }
            TagEnd::Emphasis => self.style.italic = false,
            TagEnd::Strong => self.style.bold = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => {
                self.style.link = false;
            }
            TagEnd::Image => {
                // We don't have a real URL here (End doesn't carry it), so emit alt.
                let alt = std::mem::take(&mut self.image_alt);
                self.current.push(
                    &format!("[img: {}]", alt),
                    Style::default().fg(self.theme.fg_dim()),
                );
                self.in_image = false;
            }
            TagEnd::Table => {
                self.render_table();
                self.in_table = false;
            }
            TagEnd::TableHead => {
                if !self.table_current_row.is_empty() {
                    self.table_rows.push(self.table_current_row.clone());
                }
                self.table_current_row.clear();
                self.in_table_head = false;
            }
            TagEnd::TableRow => {
                if !self.table_current_row.is_empty() {
                    self.table_rows.push(self.table_current_row.clone());
                }
                self.table_current_row.clear();
            }
            TagEnd::TableCell => {
                self.table_current_row.push(std::mem::take(&mut self.table_cell));
            }
            _ => {}
        }
    }

    fn current_indent_prefix(&self) -> String {
        let list_indent = "  ".repeat(self.list_stack.len().saturating_sub(1));
        let quote_indent = "┃ ".repeat(self.blockquote_depth);
        format!("{}{}", quote_indent, list_indent)
    }

    fn current_indent_style(&self) -> Style {
        if self.blockquote_depth > 0 {
            Style::default().fg(self.theme.fg_blockquote())
        } else {
            Style::default()
        }
    }

    fn render_code_block_via(&self, code_lines: &[&str], label: &str) -> Vec<Line<'static>> {
        self.parent.render_boxed_code(code_lines, label, self.content_width as u16 + 4)
    }

    fn render_table(&mut self) {
        let rows = std::mem::take(&mut self.table_rows);
        if rows.is_empty() {
            return;
        }
        let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if num_cols == 0 {
            return;
        }
        // Column widths
        let mut widths = vec![3usize; num_cols];
        for row in &rows {
            for (i, cell) in row.iter().enumerate() {
                widths[i] = widths[i].max(cell.width());
            }
        }
        // Cap total width
        let total: usize = widths.iter().sum::<usize>() + num_cols * 3 + 1;
        let max_w = self.content_width;
        if total > max_w {
            let scale = max_w as f32 / total as f32;
            for w in &mut widths {
                *w = ((*w as f32) * scale).floor().max(3.0) as usize;
            }
        }

        for (ri, row) in rows.iter().enumerate() {
            let is_header = ri == 0;
            let mut spans = Vec::new();
            spans.push(Span::styled("│", Style::default().fg(self.theme.fg_dim())));
            for (i, cell) in row.iter().enumerate() {
                let text = pad_or_truncate(cell, widths[i]);
                let style = if is_header {
                    Style::default().fg(self.theme.fg_table_header()).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(self.theme.fg_table_cell())
                };
                spans.push(Span::styled(format!(" {} ", text), style));
                spans.push(Span::styled("│", Style::default().fg(self.theme.fg_dim())));
            }
            self.lines.push(Line::from(spans));
            if is_header {
                let sep: String = widths
                    .iter()
                    .map(|w| BOX_HORIZONTAL.repeat(w + 2))
                    .collect::<Vec<_>>()
                    .join("┼");
                self.lines.push(Line::from(vec![Span::styled(
                    format!("├{}┤", sep),
                    Style::default().fg(self.theme.fg_dim()),
                )]));
            }
        }
    }

    fn finish(mut self) -> Vec<Line<'static>> {
        self.flush_line();
        self.lines
    }
}

/// Wrap a list of styled spans into lines of at most `max_width` columns.
fn wrap_spans(spans: &[Span<'static>], max_width: usize) -> Vec<Vec<Span<'static>>> {
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut current_w = 0usize;

    for span in spans {
        let style = span.style;
        let text = span.content.as_ref();
        for token in tokenize_for_wrap(text) {
            let tw = token.width();
            if current_w + tw > max_width && current_w > 0 {
                lines.push(std::mem::take(&mut current));
                current_w = 0;
            }
            current.push(Span::styled(token, style));
            current_w += tw;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

/// Split text into wrap tokens: words plus their trailing space, preserving
/// existing whitespace runs at word boundaries.
fn tokenize_for_wrap(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        word.push(c);
        if c == ' ' {
            tokens.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }
    tokens
}

fn pad_or_truncate(s: &str, width: usize) -> String {
    let w = s.width();
    if w > width {
        truncate_to_width(s, width)
    } else {
        format!("{}{}", s, " ".repeat(width - w))
    }
}

fn heading_level_num(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests {
    //! Tests for the pulldown-cmark based markdown renderer.

    use super::*;

    fn renderer() -> MarkdownRenderer {
        MarkdownRenderer::new(Theme::default())
    }

    fn rendered_text(md: &str) -> String {
        let lines = renderer().parse_text(md, 80);
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn inline_code_stays_inside_table_cells() {
        let out = rendered_text("| Capa | Crate |\n|---|---|\n| Dominio | `lazyllm-core` |\n| Infra | `lazyllm-llm`, `lazyllm-storage` |");
        let row = out.lines().find(|l| l.contains("Dominio")).unwrap_or_default();
        assert!(row.contains("lazyllm-core"), "code escaped the cell: {out}");
        let infra = out.lines().find(|l| l.contains("Infra")).unwrap_or_default();
        assert!(infra.contains("lazyllm-llm, lazyllm-storage"), "{out}");
    }

    #[test]
    fn heading_should_render_all_six_levels() {
        let out = rendered_text("# H1\n\n## H2\n\n### H3\n\n#### H4\n\n##### H5\n\n###### H6");
        // Each heading level produces its icon + text.
        assert!(out.contains("H1"), "h1 text missing: {out}");
        assert!(out.contains("H2"), "h2 text missing: {out}");
        assert!(out.contains("H3"), "h3 text missing: {out}");
        assert!(out.contains("H4"), "h4 text missing: {out}");
        assert!(out.contains("H5"), "h5 text missing: {out}");
        assert!(out.contains("H6"), "h6 text missing: {out}");
    }

    #[test]
    fn heading_should_use_distinct_level_colors() {
        let r = renderer();
        let lines = r.parse_text("# one", 80);
        let h1_style = lines[0].spans.iter().find(|s| s.content.contains("one")).map(|s| s.style);
        assert!(h1_style.is_some(), "h1 span not found");
        // h1 default is accent_primary
        assert_eq!(h1_style.unwrap().fg, Some(Theme::default().fg_h1()));
    }

    #[test]
    fn strong_should_apply_bold() {
        let lines = renderer().parse_text("this is **bold** text", 80);
        let has_bold = lines.iter().any(|l| {
            l.spans.iter().any(|s| s.content.contains("bold") && s.style.add_modifier.contains(Modifier::BOLD))
        });
        assert!(has_bold, "bold modifier not applied");
    }

    #[test]
    fn emphasis_should_apply_italic() {
        let lines = renderer().parse_text("this is *italic* text", 80);
        let has_italic = lines.iter().any(|l| {
            l.spans.iter().any(|s| s.content.contains("italic") && s.style.add_modifier.contains(Modifier::ITALIC))
        });
        assert!(has_italic, "italic modifier not applied");
    }

    #[test]
    fn strikethrough_should_apply_crossed_out() {
        let lines = renderer().parse_text("this is ~~gone~~ text", 80);
        let has_strike = lines.iter().any(|l| {
            l.spans.iter().any(|s| s.content.contains("gone") && s.style.add_modifier.contains(Modifier::CROSSED_OUT))
        });
        assert!(has_strike, "strikethrough modifier not applied");
    }

    #[test]
    fn link_should_render_text_with_accent_and_underline() {
        let lines = renderer().parse_text("see [docs](https://example.com) here", 80);
        let link_span = lines.iter().flat_map(|l| l.spans.iter()).find(|s| s.content.contains("docs"));
        let link_span = link_span.expect("link text not rendered");
        assert!(link_span.style.add_modifier.contains(Modifier::UNDERLINED), "link should be underlined");
        assert_eq!(link_span.style.fg, Some(Theme::default().accent_primary()));
    }

    #[test]
    fn image_should_render_placeholder() {
        let out = rendered_text("![alt text](image.png)");
        assert!(out.contains("[img: alt text]"), "image placeholder missing: {out}");
    }

    #[test]
    fn rule_should_render_divider() {
        let lines = renderer().parse_text("above\n\n---\n\nbelow", 80);
        let has_rule = lines.iter().any(|l| {
            l.spans.iter().any(|s| s.content.chars().all(|c| c == '─') && !s.content.is_empty())
        });
        assert!(has_rule, "horizontal rule not rendered");
    }

    #[test]
    fn task_list_should_render_checkboxes() {
        let out = rendered_text("- [x] done\n- [ ] todo");
        assert!(out.contains("☑"), "checked box missing: {out}");
        assert!(out.contains("☐"), "unchecked box missing: {out}");
    }

    #[test]
    fn nested_list_should_indent() {
        let out = rendered_text("- outer\n  - inner");
        assert!(out.contains("outer"), "outer item missing");
        assert!(out.contains("inner"), "inner item missing");
        // Inner item should be indented more than outer.
        let outer_line = out.lines().find(|l| l.contains("outer")).unwrap();
        let inner_line = out.lines().find(|l| l.contains("inner")).unwrap();
        let outer_indent = outer_line.len() - outer_line.trim_start().len();
        let inner_indent = inner_line.len() - inner_line.trim_start().len();
        assert!(inner_indent > outer_indent, "inner list not indented more ({inner_indent} vs {outer_indent})");
    }

    #[test]
    fn inline_code_should_render_with_background() {
        let lines = renderer().parse_text("use `cargo build` now", 80);
        // Wrapping may split the code span on spaces, so look for any span
        // carrying the inline-code background.
        let code_span = lines
            .iter()
            .flat_map(|l| l.spans.iter())
            .find(|s| s.content.contains("cargo") && s.style.bg.is_some());
        let code_span = code_span.expect("inline code not rendered");
        assert_eq!(code_span.style.bg, Some(Theme::default().bg_inline_code()));
    }

    #[test]
    fn table_should_render_rows() {
        let out = rendered_text("| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(out.contains("a"), "table header missing: {out}");
        assert!(out.contains("1"), "table cell missing: {out}");
    }

    #[test]
    fn blockquote_should_render_text() {
        let out = rendered_text("> quoted line");
        assert!(out.contains("quoted line"), "blockquote text missing: {out}");
    }

    #[test]
    fn list_marker_should_use_fg_list_marker() {
        let lines = renderer().parse_text("1. first\n2. second", 80);
        // The "1. " marker span should carry fg_list_marker (accent_secondary),
        // NOT fg_system (which is reserved for chat system messages).
        let marker_span = lines
            .iter()
            .flat_map(|l| l.spans.iter())
            .find(|s| s.content.contains("1."));
        let marker_span = marker_span.expect("ordered list marker not rendered");
        assert_eq!(marker_span.style.fg, Some(Theme::default().fg_list_marker()));
        assert_ne!(marker_span.style.fg, Some(Theme::default().fg_system()));
    }

    #[test]
    fn code_block_should_render_box() {
        let out = rendered_text("```rust\nfn main() {}\n```");
        assert!(out.contains("fn main"), "code content missing: {out}");
        assert!(out.contains(BOX_TOP_LEFT), "code box top missing: {out}");
    }
}
