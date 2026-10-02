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

pub struct ChatArea {
    messages: Vec<ChatEntry>,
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
        let mut items = Vec::new();
        let width = area.width.saturating_sub(6);

        self.display_lines.clear();
        let new_height = area.height as usize;
        if new_height != self.visible_height && !self.auto_scroll {
            self.scroll_offset = self.scroll_offset.min(self.total_items.saturating_sub(new_height));
        }
        self.visible_height = new_height;

        f.render_widget(
            Block::default().style(Style::default().bg(self.theme.background())),
            area,
        );

        let regex = self
            .search_query
            .as_ref()
            .and_then(|q| Regex::new(&format!("(?i){}", q)).ok());

        let messages = self.messages.clone();
        let ai_buffer = self.ai_buffer.clone();

        for entry in &messages {
            self.add_message_to_items(&mut items, &entry.msg_type, &entry.content, width, false, &regex);
        }

        // Show thinking indicator inside chat content area
        if self.is_thinking && ai_buffer.is_empty() {
            // Add a temporary "thinking..." line at the bottom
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

        if !ai_buffer.is_empty() {
            self.add_message_to_items(
                &mut items,
                &ChatMessageType::AI,
                &ai_buffer,
                width,
                true,
                &regex,
            );
        }

        self.update_match_indices(&regex);
        self.total_items = items.len();

        if self.cursor_y.is_some() {
            if let Some(cy) = self.cursor_y {
                self.list_state.select(Some(cy));
            }

            let list = List::new(items)
                .block(Block::default().borders(Borders::NONE))
                .highlight_style(
                    Style::default()
                        .bg(self.theme.bg_highlight())
                        .add_modifier(Modifier::BOLD),
                )
                .highlight_symbol(&self.icons.cursor);

            f.render_stateful_widget(list, area, &mut self.list_state);
        } else {
            if self.auto_scroll {
                self.scroll_offset = self.total_items.saturating_sub(self.visible_height);
            } else {
                self.scroll_offset = self
                    .scroll_offset
                    .min(self.total_items.saturating_sub(self.visible_height));
            }

            *self.list_state.offset_mut() = self.scroll_offset;
            *self.list_state.selected_mut() = None;

            let list = List::new(items).block(Block::default().borders(Borders::NONE));

            f.render_stateful_widget(list, area, &mut self.list_state);
        }
    }

    fn update_match_indices(&mut self, regex: &Option<Regex>) {
        self.match_indices.clear();
        if let Some(re) = regex {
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

    pub fn set_search_query(&mut self, query: Option<String>) {
        self.search_query = query;
        self.current_match_idx = 0;
        if let Some(q) = &self.search_query {
            if let Ok(re) = Regex::new(&format!("(?i){}", q)) {
                let mut first_match = None;
                for (idx, line) in self.display_lines.iter().enumerate() {
                    if re.is_match(line) {
                        first_match = Some(idx);
                        break;
                    }
                }
                if let Some(idx) = first_match {
                    self.cursor_y = Some(idx);
                    self.auto_scroll = false;
                }
            }
        }
    }

    fn add_message_to_items<'a>(
        &mut self,
        items: &mut Vec<ListItem<'a>>,
        msg_type: &ChatMessageType,
        content: &'a str,
        width: u16,
        is_streaming: bool,
        regex: &Option<Regex>,
    ) {
        let (icon, color, block_bg) = match msg_type {
            ChatMessageType::User => (&self.icons.user, self.theme.fg_user(), self.theme.background()),
            ChatMessageType::AI => (&self.icons.ai, self.theme.fg_ai(), self.theme.background()),
            ChatMessageType::System => (&self.icons.system, self.theme.fg_system(), self.theme.background()),
        };

        let header_idx = items.len();
        let mut header_spans = if self.cursor_y.is_some() {
            vec![self.make_line_num_span(header_idx)]
        } else {
            vec![]
        };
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

        let is_header_selected = self.is_line_selected(header_idx);
        if is_header_selected {
            for span in &mut header_spans {
                span.style = span.style.bg(self.theme.bg_selection());
            }
        }

        items.push(ListItem::new(Line::from(header_spans)).style(Style::default().bg(block_bg)));
        self.display_lines.push(format!(
            "{} {}",
            icon,
            if is_streaming { "thinking..." } else { "" }
        ));

        let rendered_lines = self.renderer.parse_text(content, width);
        for line in rendered_lines {
            let item_idx = items.len();
            let is_selected = self.is_line_selected(item_idx);
            let is_cursor = Some(item_idx) == self.cursor_y;

            let mut final_spans = if self.cursor_y.is_some() {
                vec![self.make_line_num_span(item_idx)]
            } else {
                vec![]
            };
            final_spans.push(Span::styled(
                "    ",
                Style::default().bg(if is_selected { self.theme.bg_selection() } else { block_bg }),
            ));
            let mut clean_text = String::new();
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

                if counts_toward_clean {
                    clean_text.push_str(span_content);
                }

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

                if let Some(re) = regex {
                    let text = span.content.as_ref();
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
                    final_spans.push(Span::styled(span.content.to_string(), span_style));
                }
            }

            items.push(ListItem::new(Line::from(final_spans)).style(Style::default().bg(block_bg)));
            self.display_lines.push(if is_border_line {
                String::new()
            } else {
                clean_text
            });
        }

        let divider_idx = items.len();
        let is_divider_selected = self.is_line_selected(divider_idx);
        let separator = format!("{:width$}", "", width = width as usize + 6);

        let mut divider_spans = if self.cursor_y.is_some() {
            vec![self.make_line_num_span(divider_idx)]
        } else {
            vec![]
        };
        divider_spans.push(Span::styled(
            separator,
            Style::default()
                .fg(self.theme.fg_divider())
                .bg(if is_divider_selected {
                    self.theme.bg_selection()
                } else {
                    block_bg
                })
                .add_modifier(Modifier::DIM),
        ));
        items.push(ListItem::new(Line::from(divider_spans)));
        self.display_lines.push("---".to_string());

        // Blank line
        let blank_idx = items.len();
        let mut blank_spans = if self.cursor_y.is_some() {
            vec![self.make_line_num_span(blank_idx)]
        } else {
            vec![]
        };
        blank_spans.push(Span::styled("", Style::default().bg(self.theme.background())));
        items.push(ListItem::new(Line::from(blank_spans)).style(Style::default().bg(self.theme.background())));
        self.display_lines.push("".to_string());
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
        self.messages.push(ChatEntry { msg_type, content: clean_msg, format: ContentFormat::default() });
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
        self.messages.push(ChatEntry { msg_type, content: wrapped, format: out_fmt });
        if self.messages.len() > MAX_MESSAGES {
            self.messages.drain(0..self.messages.len() - MAX_MESSAGES);
        }
    }

    pub fn clear(&mut self) {
        self.messages.clear();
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
