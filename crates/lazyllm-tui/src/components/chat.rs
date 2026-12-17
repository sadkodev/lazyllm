use crate::components::markdown::MarkdownRenderer;
use lazyllm_core::theme::Theme;
use crate::icons::SPINNER_FRAMES;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState},
};
use regex::Regex;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use lazyllm_core::config::IconConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMessageType {
    User,
    AI,
    System,
}

/// How the message content should be rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContentFormat {
    #[default]
    Markdown,
    Terminal,
    Diff,
    Shell,
    ToolCall,
}

#[derive(Debug, Clone)]
pub struct ChatEntry {
    pub msg_type: ChatMessageType,
    pub content: String,
    pub format: ContentFormat,
}

const MAX_MESSAGES: usize = 200;

/// Rendered form of one message at a given width: styled lines plus the
/// plain-text mirror of each line (empty for box-border lines).
struct CachedRender {
    width: u16,
    lines: Vec<Line<'static>>,
    clean: Vec<String>,
}

impl CachedRender {
    fn build(renderer: &MarkdownRenderer, content: &str, width: u16) -> Self {
        let lines = renderer.parse_text(content, width);
        let clean = lines.iter().map(clean_text_of).collect();
        Self { width, lines, clean }
    }
}

struct StoredMessage {
    entry: ChatEntry,
    cache: Option<CachedRender>,
}

impl StoredMessage {
    fn new(entry: ChatEntry) -> Self {
        Self { entry, cache: None }
    }
}

/// Plain text of a rendered line as used for search/yank: box borders are
/// dropped and box-side glyphs are stripped.
fn clean_text_of(line: &Line<'static>) -> String {
    let mut clean = String::new();
    for span in &line.spans {
        let c = span.content.as_ref();
        if c.starts_with('\u{256d}') || c.starts_with('\u{2570}') {
            return String::new();
        }
        if c != "\u{2502} " && c != " \u{2502}" {
            clean.push_str(c);
        }
    }
    clean
}

fn icon_for(icons: &IconConfig, t: ChatMessageType) -> &str {
    match t {
        ChatMessageType::User => &icons.user,
        ChatMessageType::AI => &icons.ai,
        ChatMessageType::System => &icons.system,
    }
}

/// Plain-text rows for one segment: header, content, divider, blank.
fn push_segment_display(out: &mut Vec<String>, icon: &str, clean: &[String], is_streaming: bool) {
    out.push(format!("{} {}", icon, if is_streaming { "thinking..." } else { "" }));
    out.extend(clean.iter().cloned());
    out.push("---".to_string());
    out.push(String::new());
}

pub struct ChatArea {
    messages: Vec<StoredMessage>,
    ai_buffer: String,
    last_input_tokens: u64,
    last_output_tokens: u64,
    renderer: MarkdownRenderer,
    pub list_state: ListState,
    auto_scroll: bool,
    spinner_frame: usize,
    pub theme: Theme,
    pub icons: IconConfig,
    scroll_offset: usize,
    visible_height: usize,
    pub total_items: usize,
    pub search_query: Option<String>,
    pub cursor_y: Option<usize>,
    pub cursor_x: Option<usize>,
    pub selection_anchor: Option<(usize, usize)>,
    pub linewise: bool,
    display_lines: Vec<String>,
    match_indices: Vec<usize>,
    current_match_idx: usize,
    is_thinking: bool,
    thinking_tick: usize,
    search_regex: Option<Regex>,
    /// Width the committed `display_lines` prefix was built for; `None`
    /// means it must be rebuilt (history or width changed).
    committed_width: Option<u16>,
    /// Length of the committed (non-streaming) prefix of `display_lines`.
    committed_len: usize,
}






impl ChatArea {
    pub fn new(theme: Theme, icons: IconConfig) -> Self {
        let mut state = ListState::default();
        state.select(None);
        Self {
            messages: Vec::new(),
            ai_buffer: String::new(),
            last_input_tokens: 0,
            last_output_tokens: 0,
            renderer: MarkdownRenderer::new(theme.clone()),
            list_state: state,
            auto_scroll: true,
            spinner_frame: 0,
            theme,
            icons,
            scroll_offset: 0,
            visible_height: 0,
            total_items: 0,
            search_query: None,
            cursor_y: None,
            cursor_x: None,
            selection_anchor: None,
            linewise: false,
            display_lines: Vec::new(),
            match_indices: Vec::new(),
            current_match_idx: 0,
            is_thinking: false,
            thinking_tick: 0,
            search_regex: None,
            committed_width: None,
            committed_len: 0,
        }
    }

    fn make_line_num_span(&self, idx: usize) -> Span<'static> {
        if let Some(cy) = self.cursor_y {
            let line_num = idx + 1;
            let rel = (idx as isize - cy as isize).unsigned_abs();
            let is_cursor = idx == cy;
            let text = if is_cursor {
                format!("{:>4}", line_num)
            } else {
                format!("{:>4}", rel)
            };
            let fg = if is_cursor {
                self.theme.fg_line_num_active()
            } else {
                self.theme.fg_line_num()
            };
            Span::styled(
                format!("{}\u{2502}", text),
                Style::default().fg(fg).bg(self.theme.background()),
            )
        } else {
            Span::styled("", Style::default())
        }
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let width = area.width.saturating_sub(6);

        let new_height = area.height as usize;
        if new_height != self.visible_height && !self.auto_scroll {
            self.scroll_offset = self.scroll_offset.min(self.total_items.saturating_sub(new_height));
        }
        self.visible_height = new_height;

        f.render_widget(
            Block::default().style(Style::default().bg(self.theme.background())),
            area,
        );

        // 1. Per-message markdown cache: a finished message is parsed (and
        //    syntax-highlighted) once per width, never on every frame.
        for m in &mut self.messages {
            if m.cache.as_ref().map(|c| c.width) != Some(width) {
                m.cache = Some(CachedRender::build(&self.renderer, &m.entry.content, width));
                self.committed_width = None;
            }
        }

        // 2. Plain-text mirror of the committed history (used by search,
        //    cursor motions and yank). Rebuilt only when history/width change.
        if self.committed_width != Some(width) {
            self.display_lines.clear();
            for m in &self.messages {
                let icon = icon_for(&self.icons, m.entry.msg_type);
                let cache = m.cache.as_ref().expect("cache filled above");
                push_segment_display(&mut self.display_lines, icon, &cache.clean, false);
            }
            self.committed_len = self.display_lines.len();
            self.committed_width = Some(width);
        } else {
            self.display_lines.truncate(self.committed_len);
        }

        // 3. Live tail: thinking indicator and the streaming buffer — the only
        //    content parsed every frame.
        let show_thinking = self.is_thinking && self.ai_buffer.is_empty();
        if show_thinking {
            self.display_lines.push(String::new());
        }
        let stream = if self.ai_buffer.is_empty() {
            None
        } else {
            Some(CachedRender::build(&self.renderer, &self.ai_buffer, width))
        };
        if let Some(s) = &stream {
            push_segment_display(&mut self.display_lines, &self.icons.ai, &s.clean, true);
        }

        self.total_items = self.display_lines.len();
        self.update_match_indices();

        // 4. Visible window.
        let total = self.total_items;
        let height = self.visible_height;
        let (start, selected) = if let Some(cy) = self.cursor_y {
            let cy = cy.min(total.saturating_sub(1));
            self.list_state.select(Some(cy));
            let mut off = self.list_state.offset();
            if cy < off {
                off = cy;
            } else if height > 0 && cy >= off + height {
                off = cy + 1 - height;
            }
            *self.list_state.offset_mut() = off;
            (off, Some(cy - off))
        } else {
            if self.auto_scroll {
                self.scroll_offset = total.saturating_sub(height);
            } else {
                self.scroll_offset = self.scroll_offset.min(total.saturating_sub(height));
            }
            *self.list_state.offset_mut() = self.scroll_offset;
            *self.list_state.selected_mut() = None;
            (self.scroll_offset, None)
        };
        let end = (start + height).min(total);

        // 5. Build styled items only for the rows that are actually on screen.
        let mut items: Vec<ListItem<'static>> = Vec::with_capacity(end.saturating_sub(start));
        let mut base = 0usize;
        for m in &self.messages {
            if base >= end {
                break;
            }
            let cache = m.cache.as_ref().expect("cache filled above");
            let seg_len = cache.lines.len() + 3;
            if base + seg_len > start {
                self.push_segment_items(&mut items, m.entry.msg_type, &cache.lines, false, base, start, end);
            }
            base += seg_len;
        }
        if show_thinking {
            if base >= start && base < end {
                let think_icon = SPINNER_FRAMES[self.thinking_tick % SPINNER_FRAMES.len()];
                let think_style = Style::default()
                    .fg(self.theme.fg_dim())
                    .bg(self.theme.background())
                    .add_modifier(Modifier::ITALIC);
                let think_line = Line::from(vec![
                    Span::styled("  ", Style::default()),
                    Span::styled(format!("{} thinking...", think_icon), think_style),
                ]);
                items.push(ListItem::new(think_line).style(Style::default().bg(self.theme.background())));
            }
            base += 1;
        }
        if let Some(s) = &stream {
            self.push_segment_items(&mut items, ChatMessageType::AI, &s.lines, true, base, start, end);
        }

        let mut state = ListState::default();
        state.select(selected);
        let list = if self.cursor_y.is_some() {
            List::new(items)
                .block(Block::default().borders(Borders::NONE))
                .highlight_style(
                    Style::default()
                        .bg(self.theme.bg_highlight())
                        .add_modifier(Modifier::BOLD),
                )
                .highlight_symbol(&self.icons.cursor)
        } else {
            List::new(items).block(Block::default().borders(Borders::NONE))
        };
        f.render_stateful_widget(list, area, &mut state);
    }

    fn update_match_indices(&mut self) {
        self.match_indices.clear();
        if let Some(re) = &self.search_regex {
            for (idx, line) in self.display_lines.iter().enumerate() {
                if re.is_match(line) {
                    self.match_indices.push(idx);
                }
            }
        }
    }

    pub fn jump_to_next_match(&mut self) {
        if self.match_indices.is_empty() {
            return;
        }
        self.current_match_idx = (self.current_match_idx + 1) % self.match_indices.len();
        self.cursor_y = Some(self.match_indices[self.current_match_idx]);
        self.auto_scroll = false;
    }

    pub fn jump_to_prev_match(&mut self) {
        if self.match_indices.is_empty() {
            return;
        }
        if self.current_match_idx == 0 {
            self.current_match_idx = self.match_indices.len() - 1;
        } else {
            self.current_match_idx -= 1;
        }
        self.cursor_y = Some(self.match_indices[self.current_match_idx]);
        self.auto_scroll = false;
    }

    /// Set (or clear) the search query. The query is matched literally and
    /// case-insensitively; the regex is compiled once here, not per frame.
    pub fn set_search_query(&mut self, query: Option<String>) {
        self.search_regex = query
            .as_deref()
            .filter(|q| !q.is_empty())
            .and_then(|q| Regex::new(&format!("(?i){}", regex::escape(q))).ok());
        self.search_query = query;
        self.current_match_idx = 0;
        if let Some(re) = &self.search_regex {
            let first_match = self.display_lines.iter().position(|line| re.is_match(line));
            if let Some(idx) = first_match {
                self.cursor_y = Some(idx);
                self.auto_scroll = false;
            }
        }
    }

    /// Push the on-screen items of one message segment
    /// (header, content lines, divider, blank) whose global row index falls
    /// within `[start, end)`. `base` is the segment's first global row.
    #[allow(clippy::too_many_arguments)]
    fn push_segment_items(
        &self,
        items: &mut Vec<ListItem<'static>>,
        msg_type: ChatMessageType,
        lines: &[Line<'static>],
        is_streaming: bool,
        base: usize,
        start: usize,
        end: usize,
    ) {
        let (icon, color) = match msg_type {
            ChatMessageType::User => (&self.icons.user, self.theme.fg_user()),
            ChatMessageType::AI => (&self.icons.ai, self.theme.fg_ai()),
            ChatMessageType::System => (&self.icons.system, self.theme.fg_system()),
        };
        let block_bg = self.theme.background();
        let n = lines.len();

        for local in 0..n + 3 {
            let idx = base + local;
            if idx < start {
                continue;
            }
            if idx >= end {
                break;
            }
            let item = if local == 0 {
                self.header_item(idx, icon, color, block_bg, is_streaming)
            } else if local <= n {
                self.content_item(idx, &lines[local - 1], block_bg)
            } else if local == n + 1 {
                self.divider_item(idx, block_bg)
            } else {
                self.blank_item(idx)
            };
            items.push(item);
        }
    }

    fn line_prefix(&self, idx: usize) -> Vec<Span<'static>> {
        if self.cursor_y.is_some() {
            vec![self.make_line_num_span(idx)]
        } else {
            Vec::new()
        }
    }

    fn header_item(
        &self,
        idx: usize,
        icon: &str,
        color: Color,
        block_bg: Color,
        is_streaming: bool,
    ) -> ListItem<'static> {
        let mut header_spans = self.line_prefix(idx);
        header_spans.push(Span::styled(
            format!(" {} ", icon),
            Style::default()
                .fg(color)
                .bg(block_bg)
                .add_modifier(Modifier::BOLD),
        ));

        if is_streaming {
            let frame = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            header_spans.push(Span::styled(
                format!(" {} thinking...", frame),
                Style::default()
                    .fg(self.theme.fg_dim())
                    .bg(block_bg)
                    .add_modifier(Modifier::ITALIC),
            ));
        }

        if self.is_line_selected(idx) {
            for span in &mut header_spans {
                span.style = span.style.bg(self.theme.bg_selection());
            }
        }

        ListItem::new(Line::from(header_spans)).style(Style::default().bg(block_bg))
    }

    fn content_item(&self, item_idx: usize, line: &Line<'static>, block_bg: Color) -> ListItem<'static> {
        let is_selected = self.is_line_selected(item_idx);
        let is_cursor = Some(item_idx) == self.cursor_y;

        let mut final_spans = self.line_prefix(item_idx);
        final_spans.push(Span::styled(
            "    ",
            Style::default().bg(if is_selected { self.theme.bg_selection() } else { block_bg }),
        ));
        let mut is_border_line = false;
        // Column selection range for this line in clean-text column space.
        let sel_cols = self.selected_cols(item_idx);
        let mut clean_col = 0usize;

        for span in &line.spans {
            let span_content = span.content.as_ref();

            if span_content.starts_with('\u{256d}') || span_content.starts_with('\u{2570}') {
                is_border_line = true;
            }
            let counts_toward_clean =
                !is_border_line && span_content != "\u{2502} " && span_content != " \u{2502}";

            let mut span_style = span.style;
            if is_cursor {
                span_style = span_style.bg(self.theme.bg_cursor());
            } else if span_style.bg.is_none() {
                span_style = span_style.bg(block_bg);
            }

            let span_w = span_content.width();
            let span_start = clean_col;
            let span_end = clean_col + if counts_toward_clean { span_w } else { 0 };

            // Partial (or full) selection highlight for this span.
            if let Some((sel_s, sel_e)) = sel_cols {
                if counts_toward_clean {
                    let ov_s = span_start.max(sel_s);
                    let ov_e = span_end.min(sel_e);
                    if ov_s < ov_e {
                        // Split span into before | selected | after by columns.
                        let rel_s = ov_s - span_start;
                        let rel_e = ov_e - span_start;
                        push_span_split(
                            &mut final_spans,
                            span_content,
                            span_style,
                            rel_s,
                            rel_e,
                            self.theme.bg_selection(),
                        );
                        clean_col = span_end;
                        continue;
                    }
                }
            }

            clean_col = span_end;

            if let Some(re) = &self.search_regex {
                let text = span_content;
                let mut last_idx = 0;
                for mat in re.find_iter(text) {
                    if mat.start() > last_idx {
                        final_spans.push(Span::styled(
                            text[last_idx..mat.start()].to_string(),
                            span_style,
                        ));
                    }
                    final_spans.push(Span::styled(
                        text[mat.start()..mat.end()].to_string(),
                        span_style
                            .bg(self.theme.fg_search_hit())
                            .fg(self.theme.foreground())
                            .add_modifier(Modifier::BOLD),
                    ));
                    last_idx = mat.end();
                }
                if last_idx < text.len() {
                    final_spans.push(Span::styled(text[last_idx..].to_string(), span_style));
                }
            } else {
                final_spans.push(Span::styled(span.content.clone(), span_style));
            }
        }

        ListItem::new(Line::from(final_spans)).style(Style::default().bg(block_bg))
    }

    fn divider_item(&self, idx: usize, block_bg: Color) -> ListItem<'static> {
        let width = self.committed_width.unwrap_or(0) as usize;
        let separator = format!("{:width$}", "", width = width + 6);
        let mut divider_spans = self.line_prefix(idx);
        divider_spans.push(Span::styled(
            separator,
            Style::default()
                .fg(self.theme.fg_divider())
                .bg(if self.is_line_selected(idx) {
                    self.theme.bg_selection()
                } else {
                    block_bg
                })
                .add_modifier(Modifier::DIM),
        ));
        ListItem::new(Line::from(divider_spans))
    }

    fn blank_item(&self, idx: usize) -> ListItem<'static> {
        let mut blank_spans = self.line_prefix(idx);
        blank_spans.push(Span::styled("", Style::default().bg(self.theme.background())));
        ListItem::new(Line::from(blank_spans)).style(Style::default().bg(self.theme.background()))
    }

    /// Width (in display columns) of the given display line.
    fn line_width(&self, idx: usize) -> usize {
        self.display_lines
            .get(idx)
            .map(|l| l.width())
            .unwrap_or(0)
    }

    /// Normalised selection range in row/column space:
    /// returns ((start_y, start_x), (end_y, end_x)).
    fn selection_range(&self) -> Option<((usize, usize), (usize, usize))> {
        let (ay, ax) = self.selection_anchor?;
        let cy = self.cursor_y?;
        let cx = self.cursor_x.unwrap_or(0);
        if self.linewise {
            let (sy, ey) = if ay <= cy { (ay, cy) } else { (cy, ay) };
            Some(((sy, 0), (ey, self.line_width(ey))))
        } else if (ay, ax) <= (cy, cx) {
            Some(((ay, ax), (cy, cx)))
        } else {
            Some(((cy, cx), (ay, ax)))
        }
    }

    /// Whether any part of line `idx` is selected (drives line-number/row highlight).
    fn is_line_selected(&self, idx: usize) -> bool {
        if let Some(((sy, _), (ey, _))) = self.selection_range() {
            idx >= sy && idx <= ey
        } else {
            false
        }
    }

    /// Column range selected within `idx`, or None if the whole line is not
    /// partially selected.
    fn selected_cols(&self, idx: usize) -> Option<(usize, usize)> {
        let ((sy, sx), (ey, ex)) = self.selection_range()?;
        if idx < sy || idx > ey {
            return None;
        }
        let w = self.line_width(idx);
        let start = if idx == sy { sx } else { 0 };
        let end = if idx == ey { ex } else { w };
        Some((start.min(w), end.min(w)))
    }

    pub fn get_selected_text(&self) -> String {
        let Some(((sy, sx), (ey, ex))) = self.selection_range() else {
            return match self.cursor_y {
                Some(cy) => self.display_lines.get(cy).cloned().unwrap_or_default(),
                None => String::new(),
            };
        };

        if sy == ey {
            let line = self.display_lines.get(sy).cloned().unwrap_or_default();
            return substring_by_columns(&line, sx, ex);
        }

        let mut out = Vec::new();
        for i in sy..=ey {
            let line = self.display_lines.get(i).cloned().unwrap_or_default();
            let start = if i == sy { sx } else { 0 };
            let end = if i == ey { ex } else { line.width() };
            out.push(substring_by_columns(&line, start, end));
        }
        out.join("\n")
    }

    pub fn enter_visual_mode(&mut self) {
        if self.cursor_y.is_none() {
            let cursor_pos = if self.scroll_offset < self.total_items {
                let pos = self.scroll_offset + self.visible_height.saturating_sub(1);
                pos.min(self.total_items.saturating_sub(1))
            } else {
                self.total_items.saturating_sub(1)
            };
            self.cursor_y = Some(cursor_pos);
            self.cursor_x = Some(0);
            self.auto_scroll = false;
        }
    }

    /// Enter visual mode anchored at the current cursor (line-wise variant).
    pub fn enter_visual_mode_linewise(&mut self) {
        self.enter_visual_mode();
        self.linewise = true;
        self.selection_anchor = self.cursor_y.map(|cy| (cy, 0));
    }

    /// Begin a char/word-wise selection anchored at the cursor.
    pub fn start_selection(&mut self) {
        self.linewise = false;
        self.selection_anchor = self.cursor_y.map(|cy| (cy, self.cursor_x.unwrap_or(0)));
    }

    pub fn toggle_linewise(&mut self) {
        self.linewise = !self.linewise;
    }

    pub fn exit_visual_mode(&mut self) {
        if let Some(cy) = self.cursor_y {
            self.scroll_offset = cy.saturating_sub(self.visible_height.saturating_sub(1) / 2);
        }
        self.cursor_y = None;
        self.cursor_x = None;
        self.selection_anchor = None;
        self.linewise = false;
        self.auto_scroll = false;
    }

    pub fn move_cursor_up(&mut self) {
        if let Some(cy) = self.cursor_y {
            if cy > 0 {
                self.cursor_y = Some(cy - 1);
                self.clamp_cursor_x();
            }
        }
    }

    pub fn move_cursor_down(&mut self, total_items: usize) {
        if let Some(cy) = self.cursor_y {
            if cy + 1 < total_items.max(self.total_items) {
                self.cursor_y = Some(cy + 1);
                self.clamp_cursor_x();
            }
        }
    }

    fn clamp_cursor_x(&mut self) {
        if let Some(cy) = self.cursor_y {
            let w = self.line_width(cy);
            let cx = self.cursor_x.unwrap_or(0);
            self.cursor_x = Some(cx.min(w));
        }
    }

    pub fn move_cursor_left(&mut self) {
        let cx = self.cursor_x.unwrap_or(0);
        self.cursor_x = Some(cx.saturating_sub(1));
    }

    pub fn move_cursor_right(&mut self) {
        if let Some(cy) = self.cursor_y {
            let w = self.line_width(cy);
            let cx = self.cursor_x.unwrap_or(0);
            self.cursor_x = Some((cx + 1).min(w));
        }
    }

    pub fn move_word_forward(&mut self) {
        let Some(cy) = self.cursor_y else { return };
        let line = self.display_lines.get(cy).cloned().unwrap_or_default();
        let cx = self.cursor_x.unwrap_or(0);
        let bounds = word_boundaries(&line);
        let mut target = self.line_width(cy);
        for (_, end) in &bounds {
            if *end > cx {
                target = *end;
                break;
            }
        }
        self.cursor_x = Some(target.min(self.line_width(cy)));
    }

    pub fn move_word_backward(&mut self) {
        let Some(cy) = self.cursor_y else { return };
        let line = self.display_lines.get(cy).cloned().unwrap_or_default();
        let cx = self.cursor_x.unwrap_or(0);
        let bounds = word_boundaries(&line);
        let mut target = 0;
        for (start, _) in &bounds {
            if *start < cx {
                target = *start;
            } else {
                break;
            }
        }
        self.cursor_x = Some(target);
    }

    pub fn move_to_line_start(&mut self) {
        self.cursor_x = Some(0);
    }

    pub fn move_to_line_end(&mut self) {
        if let Some(cy) = self.cursor_y {
            self.cursor_x = Some(self.line_width(cy));
        }
    }

    pub fn goto_line(&mut self, line: usize) {
        if self.total_items == 0 {
            return;
        }
        let idx = line
            .saturating_sub(1)
            .min(self.total_items.saturating_sub(1));
        self.cursor_y = Some(idx);
        self.cursor_x = Some(0);
        self.selection_anchor = None;
        self.auto_scroll = false;
    }

    pub fn set_spinner_frame(&mut self, frame: usize) {
        self.spinner_frame = frame;
    }

    pub fn set_thinking(&mut self, thinking: bool) {
        self.is_thinking = thinking;
        if thinking {
            self.thinking_tick = self.thinking_tick.wrapping_add(1);
        }
    }

    pub fn tick_thinking(&mut self) {
        if self.is_thinking {
            self.thinking_tick = self.thinking_tick.wrapping_add(1);
        }
    }

    /// Add a temporary thinking indicator message
    pub fn show_thinking_indicator(&mut self) {
        self.is_thinking = true;
    }

    pub fn hide_thinking_indicator(&mut self) {
        self.is_thinking = false;
    }

    pub fn is_thinking(&self) -> bool {
        self.is_thinking
    }

    pub fn push_message(&mut self, msg_type: ChatMessageType, msg: String) {
        let clean_msg = msg.trim().to_string();
        self.messages.push(StoredMessage::new(ChatEntry { msg_type, content: clean_msg, format: ContentFormat::default() }));
        self.committed_width = None;
        if self.messages.len() > MAX_MESSAGES {
            self.messages.drain(0..self.messages.len() - MAX_MESSAGES);
        }
    }

    pub fn push_formatted(&mut self, msg_type: ChatMessageType, msg: String, format: ContentFormat) {
        let clean_msg = msg.trim().to_string();
        let (wrapped, out_fmt) = match format {
            ContentFormat::Terminal => (format!("```tool_result\n{}\n```", clean_msg), ContentFormat::Markdown),
            ContentFormat::Diff => (format!("```diff\n{}\n```", clean_msg), ContentFormat::Markdown),
            ContentFormat::Shell => (format!("```shell\n{}\n```", clean_msg), ContentFormat::Markdown),
            ContentFormat::ToolCall => {
                // Wrap as fenced code block for boxed Gemini CLI-style rendering
                // The markdown renderer detects "tool_call" label → Yellow border
                (format!("```tool_call\n{}\n```", clean_msg), ContentFormat::Markdown)
            }
            ContentFormat::Markdown => (clean_msg, ContentFormat::Markdown),
        };
        self.messages.push(StoredMessage::new(ChatEntry { msg_type, content: wrapped, format: out_fmt }));
        self.committed_width = None;
        if self.messages.len() > MAX_MESSAGES {
            self.messages.drain(0..self.messages.len() - MAX_MESSAGES);
        }
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.committed_width = None;
        self.ai_buffer.clear();
        self.list_state.select(None);
        self.scroll_offset = 0;
    }

    /// Append to AI buffer. Metrics are now handled via StreamChunk, not embedded text.
    pub fn append_to_ai_buffer(&mut self, text: &str) -> (u64, u64) {
        self.ai_buffer.push_str(text);
        const AI_BUFFER_MAX: usize = 64_000;
        if self.ai_buffer.len() > AI_BUFFER_MAX {
            let start = self.ai_buffer.len() - AI_BUFFER_MAX;
            self.ai_buffer = self.ai_buffer[start..].to_string();
        }
        (0, 0)
    }

    pub fn last_token_counts(&self) -> (u64, u64) {
        (self.last_input_tokens, self.last_output_tokens)
    }

    pub fn clear_ai_buffer(&mut self) {
        self.ai_buffer.clear();
    }

    pub fn ai_buffer_content(&self) -> String {
        self.ai_buffer.clone()
    }

    pub fn scroll_up_lines(&mut self, n: usize) {
        self.auto_scroll = false;
        self.scroll_offset = self.scroll_offset.saturating_sub(n);
    }

    pub fn scroll_down_lines(&mut self, n: usize) {
        self.auto_scroll = false;
        let max_offset = self.total_items.saturating_sub(self.visible_height);
        self.scroll_offset = (self.scroll_offset + n).min(max_offset);
    }

    pub fn scroll_to_top(&mut self) {
        self.auto_scroll = false;
        self.scroll_offset = 0;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.auto_scroll = true;
    }

    pub fn half_page_up(&mut self) {
        self.scroll_up_lines(self.visible_height / 2);
    }

    pub fn half_page_down(&mut self) {
        self.scroll_down_lines(self.visible_height / 2);
    }

    pub fn scroll_up(&mut self) {
        self.scroll_up_lines(1);
    }

    pub fn scroll_down(&mut self) {
        self.scroll_down_lines(1);
    }

    pub fn enable_auto_scroll(&mut self) {
        self.auto_scroll = true;
    }
}


/// Compute word boundary ranges (start_col, end_col) for a display line.
/// Words are runs of non-whitespace; whitespace is skipped.
fn word_boundaries(line: &str) -> Vec<(usize, usize)> {
    let mut bounds = Vec::new();
    let mut col = 0usize;
    let mut run_start: Option<usize> = None;

    for ch in line.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        if ch.is_whitespace() {
            if let Some(s) = run_start.take() {
                bounds.push((s, col));
            }
        } else if run_start.is_none() {
            run_start = Some(col);
        }
        col += w;
    }
    if let Some(s) = run_start {
        bounds.push((s, col));
    }
    bounds
}

/// Extract the substring of `line` spanning display columns [start, end).
/// Char-boundary and unicode-width safe.
fn substring_by_columns(line: &str, start: usize, end: usize) -> String {
    if start >= end {
        return String::new();
    }
    let mut out = String::new();
    let mut col = 0usize;
    for ch in line.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        let ch_start = col;
        let ch_end = col + w;
        // Include the char if its span overlaps [start, end).
        if ch_end > start && ch_start < end {
            out.push(ch);
        }
        col = ch_end;
        if col >= end {
            break;
        }
    }
    out
}

/// Push `text` as up to three spans: [0, rel_s) plain, [rel_s, rel_e) with the
/// selection background, [rel_e, ..) plain. Column indices are display columns.
fn push_span_split(
    out: &mut Vec<Span<'static>>,
    text: &str,
    base_style: Style,
    rel_s: usize,
    rel_e: usize,
    sel_bg: Color,
) {
    if rel_s == 0 && rel_e >= text.width() {
        out.push(Span::styled(text.to_string(), base_style.bg(sel_bg)));
        return;
    }
    let mut before = String::new();
    let mut inside = String::new();
    let mut after = String::new();
    let mut col = 0usize;
    for ch in text.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        let ch_end = col + w;
        if ch_end <= rel_s {
            before.push(ch);
        } else if col >= rel_e {
            after.push(ch);
        } else {
            inside.push(ch);
        }
        col = ch_end;
    }
    if !before.is_empty() {
        out.push(Span::styled(before, base_style));
    }
    if !inside.is_empty() {
        out.push(Span::styled(inside, base_style.bg(sel_bg)));
    }
    if !after.is_empty() {
        out.push(Span::styled(after, base_style));
    }
}
#[cfg(test)]
mod selection_tests {
    //! Tests for editor-style visual selection (char/word/line-wise).

    use super::*;

    fn area_with_lines(lines: &[&str]) -> ChatArea {
        let mut area = ChatArea::new(Theme::default(), IconConfig::default());
        area.display_lines = lines.iter().map(|s| s.to_string()).collect();
        area.total_items = lines.len();
        area
    }

    #[test]
    fn get_selected_text_should_return_substring_not_full_lines() {
        let mut area = area_with_lines(&["hello world"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(6);          // end at "world"
        area.selection_anchor = Some((0, 0));
        area.linewise = false;
        assert_eq!(area.get_selected_text(), "hello ");
    }

    #[test]
    fn get_selected_text_should_handle_mid_line_range() {
        let mut area = area_with_lines(&["abcdef"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(4);
        area.selection_anchor = Some((0, 2));
        area.linewise = false;
        assert_eq!(area.get_selected_text(), "cd");
    }

    #[test]
    fn get_selected_text_should_join_partial_multiline() {
        let mut area = area_with_lines(&["header", "body text", "footer"]);
        area.cursor_y = Some(2);
        area.cursor_x = Some(3);
        area.selection_anchor = Some((0, 2));
        area.linewise = false;
        // line0 from col2, full line1, line2 up to col3
        assert_eq!(area.get_selected_text(), "ader\nbody text\nfoo");
    }

    #[test]
    fn linewise_selection_should_return_full_lines() {
        let mut area = area_with_lines(&["one", "two", "three"]);
        area.cursor_y = Some(2);
        area.cursor_x = Some(1);
        area.selection_anchor = Some((0, 0));
        area.linewise = true;
        assert_eq!(area.get_selected_text(), "one\ntwo\nthree");
    }

    #[test]
    fn cursor_x_should_clamp_to_line_width() {
        let mut area = area_with_lines(&["abc"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(1);
        area.move_to_line_end();
        assert_eq!(area.cursor_x, Some(3));
        area.move_cursor_right(); // already at end, stays clamped
        assert_eq!(area.cursor_x, Some(3));
    }

    #[test]
    fn word_forward_should_jump_to_next_word_boundary() {
        let mut area = area_with_lines(&["hello world"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(0);
        area.move_word_forward();
        assert_eq!(area.cursor_x, Some(5)); // end of "hello"
        area.move_word_forward();
        assert_eq!(area.cursor_x, Some(11)); // end of "world"
    }

    #[test]
    fn word_backward_should_jump_to_previous_word_start() {
        let mut area = area_with_lines(&["hello world"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(11);
        area.move_word_backward();
        assert_eq!(area.cursor_x, Some(6)); // start of "world"
        area.move_word_backward();
        assert_eq!(area.cursor_x, Some(0)); // start of "hello"
    }

    #[test]
    fn toggle_linewise_should_switch_mode() {
        let mut area = area_with_lines(&["a"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(0);
        area.selection_anchor = Some((0, 0));
        assert!(!area.linewise);
        area.toggle_linewise();
        assert!(area.linewise);
        area.toggle_linewise();
        assert!(!area.linewise);
    }

    #[test]
    fn selection_range_should_cover_partial_columns() {
        let mut area = area_with_lines(&["abcdef"]);
        area.cursor_y = Some(0);
        area.cursor_x = Some(4);
        area.selection_anchor = Some((0, 1));
        area.linewise = false;
        assert_eq!(area.selected_cols(0), Some((1, 4)));
    }

    #[test]
    fn substring_by_columns_should_handle_multibyte() {
        // "café" — é is one display column but 2 bytes.
        assert_eq!(substring_by_columns("café!", 0, 4), "café");
        assert_eq!(substring_by_columns("café!", 3, 5), "é!");
    }

    #[test]
    fn word_boundaries_should_split_on_whitespace() {
        let b = word_boundaries("foo bar  baz");
        assert_eq!(b, vec![(0, 3), (4, 7), (9, 12)]);
    }
}

#[cfg(test)]
mod render_tests {
    //! Tests for the cached, windowed chat renderer.

    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn draw(chat: &mut ChatArea, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| chat.render(f, f.area())).unwrap();
        let buf = term.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn chat_with(n: usize) -> ChatArea {
        let mut chat = ChatArea::new(Theme::default(), IconConfig::default());
        for i in 0..n {
            chat.push_message(ChatMessageType::User, format!("message number {i}"));
        }
        chat
    }

    #[test]
    fn auto_scroll_shows_latest_message_and_counts_all_rows() {
        let mut chat = chat_with(30);
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 29"), "{screen}");
        assert!(!screen.contains("message number 0 "), "{screen}");
        // header + 1 content line + divider + blank per message
        assert_eq!(chat.total_items, 30 * 4);
        assert_eq!(chat.display_lines[1], "message number 0");
    }

    #[test]
    fn scrolled_to_top_shows_first_message() {
        let mut chat = chat_with(30);
        draw(&mut chat, 60, 8);
        chat.scroll_to_top();
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 0"), "{screen}");
        assert!(!screen.contains("message number 29"), "{screen}");
    }

    #[test]
    fn new_messages_and_width_changes_refresh_display_lines() {
        let mut chat = chat_with(2);
        draw(&mut chat, 60, 10);
        assert_eq!(chat.total_items, 8);
        chat.push_message(ChatMessageType::AI, "fresh".into());
        draw(&mut chat, 60, 10);
        assert_eq!(chat.total_items, 12);
        assert!(chat.display_lines.iter().any(|l| l == "fresh"));

        // A narrow width wraps long lines into more rows.
        chat.push_message(ChatMessageType::User, "word ".repeat(40));
        draw(&mut chat, 120, 10);
        let wide = chat.total_items;
        draw(&mut chat, 30, 10);
        assert!(chat.total_items > wide);
    }

    #[test]
    fn streaming_buffer_is_rendered_after_history() {
        let mut chat = chat_with(1);
        chat.append_to_ai_buffer("partial answer");
        let screen = draw(&mut chat, 60, 12);
        assert!(screen.contains("partial answer"), "{screen}");
        assert_eq!(chat.display_lines.last().map(String::as_str), Some(""));
        chat.clear_ai_buffer();
        draw(&mut chat, 60, 12);
        assert_eq!(chat.total_items, 4);
    }

    #[test]
    fn search_is_literal_and_case_insensitive() {
        let mut chat = ChatArea::new(Theme::default(), IconConfig::default());
        chat.push_message(ChatMessageType::User, "call foo( here".into());
        chat.push_message(ChatMessageType::User, "nothing".into());
        draw(&mut chat, 60, 10);
        chat.set_search_query(Some("FOO(".into()));
        assert_eq!(chat.cursor_y, Some(1));
        draw(&mut chat, 60, 10);
        assert_eq!(chat.match_indices, vec![1]);
        chat.set_search_query(None);
        draw(&mut chat, 60, 10);
        assert!(chat.match_indices.is_empty());
    }

    #[test]
    fn cursor_below_window_scrolls_into_view() {
        let mut chat = chat_with(30);
        draw(&mut chat, 60, 8);
        chat.goto_line(1);
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 0"), "{screen}");
        chat.goto_line(120);
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 29"), "{screen}");
    }
}
