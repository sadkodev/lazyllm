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

use super::chat_vim::{BufView, Nav, Outcome, Pos, Region, VisualKind};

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
    out.push(String::new());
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
    /// Cursor/selection state while navigating the chat (vim-style).
    nav: Option<Nav>,
    /// Selection resolved once per frame for row painting.
    frame_selection: Option<Region>,
    /// Plain text of every row, as rendered.
    display_lines: Vec<String>,
    /// First row of each message (its header row).
    message_starts: Vec<usize>,
    /// Search hits as (row, char col).
    matches: Vec<Pos>,
    /// Cursor position when search typing started (search-as-you-type).
    search_origin: Option<Pos>,
    is_thinking: bool,
    thinking_tick: usize,
    search_regex: Option<Regex>,
    /// Width the committed `display_lines` prefix was built for; `None`
    /// means it must be rebuilt (history or width changed).
    committed_width: Option<u16>,
    /// Length of the committed (non-streaming) prefix of `display_lines`.
    committed_len: usize,
    /// Length of the committed prefix of `message_starts`.
    committed_starts: usize,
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
            nav: None,
            frame_selection: None,
            display_lines: Vec::new(),
            message_starts: Vec::new(),
            matches: Vec::new(),
            search_origin: None,
            is_thinking: false,
            thinking_tick: 0,
            search_regex: None,
            committed_width: None,
            committed_len: 0,
            committed_starts: 0,
        }
    }

    /// Gutter with relative line numbers while navigating the chat.
    fn make_line_num_span(&self, idx: usize) -> Span<'static> {
        let Some(cy) = self.cursor_row() else {
            return Span::styled("", Style::default());
        };
        let is_cursor = idx == cy;
        let text = if is_cursor {
            format!("{:>4}", idx + 1)
        } else {
            format!("{:>4}", (idx as isize - cy as isize).unsigned_abs())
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

        // 2. Plain-text mirror of the committed history (used by navigation,
        //    search and yank). Rebuilt only when history/width change.
        if self.committed_width != Some(width) {
            self.display_lines.clear();
            self.message_starts.clear();
            for m in &self.messages {
                let icon = icon_for(&self.icons, m.entry.msg_type);
                let cache = m.cache.as_ref().expect("cache filled above");
                self.message_starts.push(self.display_lines.len());
                push_segment_display(&mut self.display_lines, icon, &cache.clean, false);
            }
            self.committed_len = self.display_lines.len();
            self.committed_starts = self.message_starts.len();
            self.committed_width = Some(width);
        } else {
            self.display_lines.truncate(self.committed_len);
            self.message_starts.truncate(self.committed_starts);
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
            self.message_starts.push(self.display_lines.len());
            push_segment_display(&mut self.display_lines, &self.icons.ai, &s.clean, true);
        }

        self.total_items = self.display_lines.len();
        self.update_matches();

        // 4. Visible window: driven by the navigation cursor when active,
        //    otherwise by scroll/auto-scroll.
        let total = self.total_items;
        let height = self.visible_height;
        let start = if let Some(nav) = self.nav.as_mut() {
            nav.clamp(&BufView {
                lines: &self.display_lines,
                height,
                message_starts: &self.message_starts,
            });
            nav.view_top
        } else {
            if self.auto_scroll {
                self.scroll_offset = total.saturating_sub(height);
            } else {
                self.scroll_offset = self.scroll_offset.min(total.saturating_sub(height));
            }
            self.scroll_offset
        };
        let end = (start + height).min(total);
        // Selection is resolved once per frame, not per row.
        self.frame_selection = self.nav.as_ref().and_then(|n| n.selection(&self.display_lines));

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

        // Rows are already windowed; the cursor line and cursor cell are
        // painted per row, so the list needs no selection/highlight.
        let mut state = ListState::default();
        f.render_stateful_widget(
            List::new(items).block(Block::default().borders(Borders::NONE)),
            area,
            &mut state,
        );
    }

    // ── search ─────────────────────────────────────────────────────────────

    /// Recompute match positions (row, char col) for the current query.
    fn update_matches(&mut self) {
        self.matches.clear();
        if let Some(re) = &self.search_regex {
            for (row, line) in self.display_lines.iter().enumerate() {
                for m in re.find_iter(line) {
                    self.matches.push(Pos::new(row, line[..m.start()].chars().count()));
                }
            }
        }
    }

    /// Move the navigation cursor to the next (or previous) match, wrapping
    /// around the transcript like vim's `n` / `N`.
    pub fn jump_to_match(&mut self, forward: bool) {
        let Some(nav) = self.nav.as_mut() else { return };
        if self.matches.is_empty() {
            return;
        }
        let cur = nav.cursor;
        let target = if forward {
            self.matches.iter().find(|p| **p > cur).or(self.matches.first())
        } else {
            self.matches.iter().rev().find(|p| **p < cur).or(self.matches.last())
        };
        if let Some(&p) = target {
            nav.cursor = p;
            nav.want_col = p.col;
        }
    }

    pub fn jump_to_next_match(&mut self) {
        self.jump_to_match(true);
    }

    pub fn jump_to_prev_match(&mut self) {
        self.jump_to_match(false);
    }

    /// Set (or clear) the search query. The query is matched literally and
    /// case-insensitively; the regex is compiled once here, not per frame.
    /// While navigating, the cursor jumps to the first match from the cursor
    /// (search-as-you-type).
    pub fn set_search_query(&mut self, query: Option<String>) {
        self.search_regex = query
            .as_deref()
            .filter(|q| !q.is_empty())
            .and_then(|q| Regex::new(&format!("(?i){}", regex::escape(q))).ok());
        self.search_query = query;
        self.update_matches();
        if let Some(nav) = self.nav.as_mut() {
            let origin = self.search_origin.get_or_insert(nav.cursor);
            let origin = *origin;
            if let Some(&p) = self.matches.iter().find(|p| **p >= origin).or(self.matches.first()) {
                nav.cursor = p;
                nav.want_col = p.col;
            }
        }
    }

    /// Accept the typed search (Enter): keep the cursor on the match.
    pub fn end_search_input(&mut self) {
        self.search_origin = None;
    }

    /// Abandon the typed search (Esc): clear it and restore the cursor.
    pub fn cancel_search_input(&mut self) {
        let origin = self.search_origin.take();
        self.set_search_query(None);
        self.search_origin = None;
        if let (Some(origin), Some(nav)) = (origin, self.nav.as_mut()) {
            nav.cursor = origin;
            nav.want_col = origin.col;
        }
    }

    // ── navigation (vim-style buffer mode) ─────────────────────────────────

    /// Whether the chat is being navigated with the cursor.
    pub fn in_buffer(&self) -> bool {
        self.nav.is_some()
    }

    pub fn cursor_row(&self) -> Option<usize> {
        self.nav.as_ref().map(|n| n.cursor.row)
    }

    /// 1-based (line, column) of the cursor, for the status bar ruler.
    pub fn ruler(&self) -> Option<(usize, usize)> {
        self.nav.as_ref().map(|n| (n.cursor.row + 1, n.cursor.col + 1))
    }

    /// `CHAT`, `VISUAL`, `V-LINE`, `V-BLOCK` while navigating.
    pub fn mode_label(&self) -> Option<&'static str> {
        self.nav.as_ref().map(Nav::mode_label)
    }

    /// Partially typed command (count, operator, prefix), vim's `showcmd`.
    pub fn showcmd(&self) -> &str {
        self.nav.as_ref().map_or("", |n| n.showcmd.as_str())
    }

    /// Start navigating. The cursor starts on the last visible row, so the
    /// view does not jump.
    pub fn enter_buffer(&mut self, visual: Option<VisualKind>) {
        if self.nav.is_none() {
            let total = self.total_items;
            let top = if self.auto_scroll {
                total.saturating_sub(self.visible_height)
            } else {
                self.scroll_offset
            };
            let row = (top + self.visible_height.saturating_sub(1)).min(total.saturating_sub(1));
            self.nav = Some(Nav::new(Pos::new(row, 0), top));
            self.auto_scroll = false;
        }
        if let (Some(kind), Some(nav)) = (visual, self.nav.as_mut()) {
            if nav.visual.is_none() {
                nav.start_visual(kind);
            }
        }
    }

    /// Stop navigating; the view stays where it was.
    pub fn exit_buffer(&mut self) {
        if let Some(nav) = self.nav.take() {
            self.scroll_offset = nav.view_top;
            self.auto_scroll = false;
        }
        self.set_search_query(None);
        self.search_origin = None;
    }

    /// Feed a key to the navigation engine. Search jumps (`n N * #`) are
    /// resolved here; everything else is returned for the TUI to act on.
    pub fn buffer_key(&mut self, key: crossterm::event::KeyEvent) -> Outcome {
        let Some(nav) = self.nav.as_mut() else {
            return Outcome::Exit;
        };
        let view = BufView {
            lines: &self.display_lines,
            height: self.visible_height,
            message_starts: &self.message_starts,
        };
        match nav.handle_key(key, &view) {
            Outcome::NextMatch => {
                self.jump_to_match(true);
                Outcome::Handled
            }
            Outcome::PrevMatch => {
                self.jump_to_match(false);
                Outcome::Handled
            }
            Outcome::SearchWord(word) => {
                // Like `*`: highlight every occurrence, go to the next one.
                self.search_regex = Regex::new(&format!(r"(?i)\b{}\b", regex::escape(&word))).ok();
                self.search_query = Some(word);
                self.update_matches();
                self.jump_to_match(true);
                Outcome::Handled
            }
            other => other,
        }
    }

    /// Selected text, or the cursor line when nothing is selected (used as
    /// context for the action menu).
    pub fn get_selected_text(&self) -> String {
        let Some(nav) = self.nav.as_ref() else {
            return String::new();
        };
        match nav.selection(&self.display_lines) {
            Some(region) => region.text(&self.display_lines),
            None => self.display_lines.get(nav.cursor.row).cloned().unwrap_or_default(),
        }
    }

    // ── row rendering ──────────────────────────────────────────────────────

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
            } else {
                self.plain_row_item(idx, block_bg, local == n + 1)
            };
            items.push(item);
        }
    }

    fn line_prefix(&self, idx: usize) -> Vec<Span<'static>> {
        if self.nav.is_some() {
            vec![self.make_line_num_span(idx)]
        } else {
            Vec::new()
        }
    }

    /// Background for a whole row: selection, cursor line, or default.
    fn row_bg(&self, idx: usize, default: Color) -> Color {
        if self.row_selected(idx) {
            self.theme.bg_selection()
        } else if self.cursor_row() == Some(idx) {
            self.theme.bg_cursor()
        } else {
            default
        }
    }

    fn row_selected(&self, idx: usize) -> bool {
        self.frame_selection.is_some_and(|r| {
            let (s, e) = r.rows();
            idx >= s && idx <= e
        })
    }

    fn cursor_style(&self) -> Style {
        Style::default()
            .fg(self.theme.background())
            .bg(self.theme.foreground())
    }

    fn header_item(
        &self,
        idx: usize,
        icon: &str,
        color: Color,
        block_bg: Color,
        is_streaming: bool,
    ) -> ListItem<'static> {
        let bg = self.row_bg(idx, block_bg);
        let mut spans = self.line_prefix(idx);
        spans.push(Span::styled(
            format!(" {} ", icon),
            Style::default().fg(color).bg(bg).add_modifier(Modifier::BOLD),
        ));
        if is_streaming {
            let frame = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            spans.push(Span::styled(
                format!(" {} thinking...", frame),
                Style::default()
                    .fg(self.theme.fg_dim())
                    .bg(bg)
                    .add_modifier(Modifier::ITALIC),
            ));
        }
        ListItem::new(Line::from(spans)).style(Style::default().bg(bg))
    }

    /// Divider (`is_divider`) or blank spacer row of a message segment.
    fn plain_row_item(&self, idx: usize, block_bg: Color, is_divider: bool) -> ListItem<'static> {
        let bg = self.row_bg(idx, block_bg);
        let mut spans = self.line_prefix(idx);
        if self.cursor_row() == Some(idx) {
            // Show where the cursor is even on an empty row.
            spans.push(Span::styled("    ", Style::default().bg(bg)));
            spans.push(Span::styled(" ", self.cursor_style()));
        } else if is_divider {
            let width = self.committed_width.unwrap_or(0) as usize;
            spans.push(Span::styled(
                " ".repeat(width + 6),
                Style::default().fg(self.theme.fg_divider()).bg(bg).add_modifier(Modifier::DIM),
            ));
        }
        ListItem::new(Line::from(spans)).style(Style::default().bg(bg))
    }

    /// A rendered markdown row with search hits, selection and the block
    /// cursor painted per character (in clean-text char coordinates).
    fn content_item(&self, idx: usize, line: &Line<'static>, block_bg: Color) -> ListItem<'static> {
        let cursor_col = self
            .nav
            .as_ref()
            .filter(|n| n.cursor.row == idx)
            .map(|n| n.cursor.col);
        let is_cursor_row = cursor_col.is_some();
        let line_len = self.display_lines.get(idx).map_or(0, |l| l.chars().count());
        let sel = self.frame_selection.and_then(|r| r.cols_on_row(idx, line_len));
        let row_bg = if is_cursor_row { self.theme.bg_cursor() } else { block_bg };

        let search_style = Style::default()
            .bg(self.theme.fg_search_hit())
            .fg(self.theme.foreground())
            .add_modifier(Modifier::BOLD);
        let cursor_style = self.cursor_style();
        let sel_bg = self.theme.bg_selection();

        let mut out = self.line_prefix(idx);
        out.push(Span::styled("    ", Style::default().bg(row_bg)));

        let mut ci = 0usize; // index into the clean text of this row
        let mut is_border_line = false;
        for span in &line.spans {
            let text = span.content.as_ref();
            if text.starts_with('\u{256d}') || text.starts_with('\u{2570}') {
                is_border_line = true;
            }
            let counts = !is_border_line && text != "\u{2502} " && text != " \u{2502}";

            let mut base = span.style;
            if is_cursor_row || base.bg.is_none() {
                base = base.bg(row_bg);
            }

            if !counts {
                out.push(Span::styled(span.content.clone(), base));
                continue;
            }

            // Fast path: nothing to paint inside this span.
            let span_chars = text.chars().count();
            let touches_sel = sel.is_some_and(|(s, e)| s < ci + span_chars && e > ci);
            let touches_cursor = cursor_col.is_some_and(|c| c >= ci && c < ci + span_chars);
            let hits: Vec<(usize, usize)> = self
                .search_regex
                .as_ref()
                .map(|re| re.find_iter(text).map(|m| (m.start(), m.end())).collect())
                .unwrap_or_default();
            if !touches_sel && !touches_cursor && hits.is_empty() {
                out.push(Span::styled(span.content.clone(), base));
                ci += span_chars;
                continue;
            }

            // Slow path: style each char and merge equal neighbours.
            let mut run = String::new();
            let mut run_style = base;
            for (bi, ch) in text.char_indices() {
                let mut st = base;
                if hits.iter().any(|&(s, e)| bi >= s && bi < e) {
                    st = st.patch(search_style);
                }
                if sel.is_some_and(|(s, e)| ci >= s && ci < e) {
                    st = st.bg(sel_bg);
                }
                if cursor_col == Some(ci) {
                    st = cursor_style;
                }
                if st != run_style && !run.is_empty() {
                    out.push(Span::styled(std::mem::take(&mut run), run_style));
                }
                run_style = st;
                run.push(ch);
                ci += 1;
            }
            if !run.is_empty() {
                out.push(Span::styled(run, run_style));
            }
        }

        // Cursor or selection on an empty (or border) row: one visible cell.
        if let Some(c) = cursor_col {
            if c >= ci {
                out.push(Span::styled(" ", cursor_style));
            }
        } else if sel.is_some() && ci == 0 {
            out.push(Span::styled(" ", Style::default().bg(sel_bg)));
        }

        ListItem::new(Line::from(out)).style(Style::default().bg(row_bg))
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
        self.nav = None;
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

    /// Length of the streaming buffer, to mark where a model call began.
    pub fn ai_buffer_len(&self) -> usize {
        self.ai_buffer.len()
    }

    /// Drop everything streamed after `len` (a rejected model reply).
    pub fn truncate_ai_buffer(&mut self, len: usize) {
        if len <= self.ai_buffer.len() && self.ai_buffer.is_char_boundary(len) {
            self.ai_buffer.truncate(len);
        }
    }

    /// Separate the next model call's text from the previous one's, so
    /// narration across tool calls does not run together ("…git.Primera…").
    pub fn ai_paragraph_break(&mut self) {
        if self.ai_buffer.trim_end_matches(' ').is_empty() || self.ai_buffer.ends_with("\n\n") {
            return;
        }
        let sep = if self.ai_buffer.ends_with('\n') { "\n" } else { "\n\n" };
        self.ai_buffer.push_str(sep);
    }

    pub fn ai_buffer_content(&self) -> String {
        self.ai_buffer.clone()
    }

    /// Scroll the view while navigating, like `Ctrl+e`/`Ctrl+y` (the cursor
    /// is dragged along so it stays visible).
    fn nav_scroll(&mut self, n: usize, down: bool) {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let c = if down { 'e' } else { 'y' };
        for _ in 0..n {
            self.buffer_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        }
    }

    pub fn scroll_up_lines(&mut self, n: usize) {
        if self.nav.is_some() {
            return self.nav_scroll(n, false);
        }
        self.auto_scroll = false;
        self.scroll_offset = self.scroll_offset.saturating_sub(n);
    }

    pub fn scroll_down_lines(&mut self, n: usize) {
        if self.nav.is_some() {
            return self.nav_scroll(n, true);
        }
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
    fn narration_across_model_calls_gets_a_paragraph_break() {
        let mut chat = chat_with(0);
        chat.ai_paragraph_break();
        assert_eq!(chat.ai_buffer_content(), "");
        chat.append_to_ai_buffer("Voy a revisar git.");
        chat.ai_paragraph_break();
        chat.append_to_ai_buffer("Primera llamada OK.");
        chat.ai_paragraph_break();
        chat.ai_paragraph_break();
        assert_eq!(chat.ai_buffer_content(), "Voy a revisar git.\n\nPrimera llamada OK.\n\n");
    }

    fn keys(chat: &mut ChatArea, keys: &str) -> Vec<Outcome> {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        keys.chars()
            .map(|c| chat.buffer_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))
            .collect()
    }

    #[test]
    fn search_is_literal_case_insensitive_and_moves_cursor() {
        let mut chat = ChatArea::new(Theme::default(), IconConfig::default());
        chat.push_message(ChatMessageType::User, "call foo( here".into());
        chat.push_message(ChatMessageType::User, "nothing".into());
        draw(&mut chat, 60, 10);
        chat.enter_buffer(None);
        keys(&mut chat, "gg");
        chat.set_search_query(Some("FOO(".into()));
        assert_eq!(chat.matches, vec![Pos::new(1, 5)]);
        assert_eq!(chat.ruler(), Some((2, 6)));
        chat.end_search_input();
        chat.set_search_query(None);
        assert!(chat.matches.is_empty());
    }

    #[test]
    fn buffer_navigation_moves_the_view() {
        let mut chat = chat_with(30);
        draw(&mut chat, 60, 8);
        chat.enter_buffer(None);
        assert_eq!(chat.mode_label(), Some("CHAT"));
        keys(&mut chat, "gg");
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 0"), "{screen}");
        keys(&mut chat, "G");
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 29"), "{screen}");
        // Leaving keeps the view where navigation left it.
        keys(&mut chat, "gg");
        draw(&mut chat, 60, 8);
        chat.exit_buffer();
        let screen = draw(&mut chat, 60, 8);
        assert!(screen.contains("message number 0"), "{screen}");
    }

    #[test]
    fn message_jumps_and_yank_text_objects() {
        let mut chat = chat_with(3);
        draw(&mut chat, 60, 20);
        chat.enter_buffer(None);
        keys(&mut chat, "gg]]j");
        assert_eq!(chat.get_selected_text(), "message number 1");
        assert_eq!(
            keys(&mut chat, "yiw").pop(),
            Some(Outcome::Yank { text: "message".into(), lines: 1 })
        );
        assert_eq!(
            keys(&mut chat, "yim").pop(),
            Some(Outcome::Yank { text: "message number 1".into(), lines: 1 })
        );
        keys(&mut chat, "vjj");
        assert_eq!(chat.mode_label(), Some("VISUAL"));
    }

    #[test]
    fn star_searches_word_under_cursor() {
        let mut chat = chat_with(3);
        draw(&mut chat, 60, 20);
        chat.enter_buffer(None);
        keys(&mut chat, "ggjw*");
        assert_eq!(chat.search_query.as_deref(), Some("number"));
        assert_eq!(chat.matches.len(), 3);
        assert_eq!(chat.ruler(), Some((6, 9)), "jumped to the next 'number'");
    }

    #[test]
    fn cursor_and_selection_are_painted() {
        let mut chat = chat_with(1);
        let theme = Theme::default();
        let mut term = Terminal::new(TestBackend::new(40, 6)).unwrap();
        term.draw(|f| chat.render(f, f.area())).unwrap();
        chat.enter_buffer(None);
        keys(&mut chat, "ggjvl");
        term.draw(|f| chat.render(f, f.area())).unwrap();
        let buf = term.backend().buffer().clone();
        // Row 1 holds "message number 0" after the 5-col gutter + 4 spaces.
        let x0 = 9;
        assert_eq!(buf[(x0, 1)].symbol(), "m");
        assert_eq!(buf[(x0, 1)].bg, theme.bg_selection(), "anchor cell selected");
        assert_eq!(buf[(x0 + 1, 1)].bg, theme.foreground(), "block cursor");
        assert_eq!(buf[(x0 + 2, 1)].bg, theme.bg_cursor(), "rest of cursor line");
    }

    #[test]
    fn get_selected_text_without_buffer_is_empty() {
        let chat = chat_with(1);
        assert_eq!(chat.get_selected_text(), "");
    }
}
