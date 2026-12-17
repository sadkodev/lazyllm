use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};
use std::path::PathBuf;
use unicode_width::UnicodeWidthStr;

use super::{TuiMode, AgentMode};
use lazyllm_app::use_cases::shortcut_management::ShortcutEngine;
use lazyllm_core::config::{CommandsConfig, ShortcutConfig, ShortcutMode};
use lazyllm_core::context::{ContextTrigger, Suggestion};
use lazyllm_core::shortcut::ShortcutAction;
use lazyllm_app::context::analyzer::ContextAnalyzer;
use crate::event::AppEvent;
use crate::clipboard::{clipboard_copy, clipboard_paste};
use crate::components::input_buffer::InputBuffer;
use super::input::{InputArea, PasteMarker};

impl InputArea {
    pub(crate) fn wrap_spans_into_lines(
        spans: &[Span<'_>],
        max_width: u16,
    ) -> Vec<(Vec<Span<'static>>, bool)> {
        if max_width == 0 {
            return vec![(
                spans
                    .iter()
                    .cloned()
                    .map(|s| s.to_string())
                    .map(Span::from)
                    .collect(),
                false,
            )];
        }

        let mut lines: Vec<(Vec<Span<'static>>, bool)> = Vec::new();
        let mut current_line: Vec<Span<'static>> = Vec::new();
        let mut current_width: u16 = 0;

        for span in spans {
            let text = span.content.as_ref();
            let span_width = text.width() as u16;
            let span_style = span.style;

            if current_width + span_width <= max_width {
                current_line.push(Span::styled(text.to_string(), span_style));
                current_width += span_width;
            } else if current_width == 0 {
                if span_width <= max_width {
                    current_line.push(Span::styled(text.to_string(), span_style));
                    current_width = span_width;
                } else {
                    let mut chars_acc = String::new();
                    let mut w_acc: u16 = 0;
                    for ch in text.chars() {
                        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0) as u16;
                        if w_acc + cw > max_width && w_acc > 0 {
                            lines.push((vec![Span::styled(chars_acc.clone(), span_style)], false));
                            chars_acc.clear();
                            w_acc = 0;
                        }
                        chars_acc.push(ch);
                        w_acc += cw;
                    }
                    if !chars_acc.is_empty() {
                        current_line.push(Span::styled(chars_acc, span_style));
                        current_width = w_acc;
                    }
                }
            } else {
                lines.push((current_line.clone(), false));
                current_line.clear();
                current_width = 0;

                if span_width <= max_width {
                    current_line.push(Span::styled(text.to_string(), span_style));
                    current_width = span_width;
                } else {
                    let mut chars_acc = String::new();
                    let mut w_acc: u16 = 0;
                    for ch in text.chars() {
                        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0) as u16;
                        if w_acc + cw > max_width && w_acc > 0 {
                            lines.push((vec![Span::styled(chars_acc.clone(), span_style)], false));
                            chars_acc.clear();
                            w_acc = 0;
                        }
                        chars_acc.push(ch);
                        w_acc += cw;
                    }
                    if !chars_acc.is_empty() {
                        current_line.push(Span::styled(chars_acc, span_style));
                        current_width = w_acc;
                    }
                }
            }
        }

        if !current_line.is_empty() {
            lines.push((current_line, true));
        }

        lines
    }

    pub(crate) fn compute_cursor_visual_pos(&self, prefix_width: u16, available_width: u16) -> (u16, u16) {
        let text = self.buffer.as_str();
        let cursor_char = self.buffer.cursor();
        let avail_w = available_width as usize;
        let prefix_w = prefix_width as usize;

        let mut line = 0u16;
        let mut col = prefix_w as u16;

        for (i, ch) in text.chars().enumerate() {
            if i == cursor_char { break; }
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1) as u16;
            if ch == '\n' {
                line += 1;
                col = prefix_w as u16;
            } else if col + cw > avail_w as u16 {
                line += 1;
                col = cw;
            } else {
                col += cw;
            }
        }

        if col == avail_w as u16 && cursor_char == text.chars().count() {
            line += 1;
            col = 0;
        }

        (line, col)
    }

    pub(crate) fn visual_line_starts(&self, prefix_width: usize, available_width: usize) -> Vec<usize> {
        let text = self.buffer.as_str();
        let mut starts = vec![0];
        let mut col = prefix_width;

        for (i, ch) in text.chars().enumerate() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
            if ch == '\n' {
                starts.push(i + 1);
                col = prefix_width;
            } else if col + cw > available_width {
                starts.push(i);
                col = cw;
            } else {
                col += cw;
            }
        }
        starts
    }

    pub(crate) fn move_cursor_vertical(&mut self, direction: i8) {
        let prefix_width = self.prefix_str().width();
        let available_width = self.available_width as usize;
        if available_width == 0 { return; }

        let (cur_line, cur_col) = self.compute_cursor_visual_pos(
            prefix_width as u16, available_width as u16
        );
        let line_starts = self.visual_line_starts(prefix_width, available_width);
        let total_lines = line_starts.len();
        if total_lines <= 1 { return; }

        let target_col = self.desired_col.unwrap_or(cur_col) as usize;
        self.desired_col = Some(target_col as u16);

        let target_line = match direction {
            -1 if cur_line > 0 => cur_line - 1,
            1 if (cur_line as usize) < total_lines - 1 => cur_line + 1,
            _ => return,
        };

        let start = line_starts[target_line as usize];
        let end = line_starts.get(target_line as usize + 1)
            .copied()
            .unwrap_or(self.buffer.as_str().chars().count());

        let text = self.buffer.as_str();
        let prefix_w = if target_line == 0 { prefix_width } else { 0 };
        let mut col = prefix_w;
        let mut cursor = start;

        for (i, ch) in text.chars().enumerate().skip(start) {
            if i >= end || ch == '\n' { break; }
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
            if col + cw > target_col + prefix_w { break; }
            col += cw;
            cursor = i + 1;
        }

        self.buffer.set_cursor(cursor);
        self.scroll_to_cursor();
    }

    pub(crate) fn current_shortcut_mode(&self) -> ShortcutMode {
        ShortcutMode::from(&self.mode)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }

        let input_bg = self.theme.background();
        let theme_fg = self.theme.foreground();
        let accent_color = self.theme.accent_primary();

        let border_color = match self.mode {
            TuiMode::Normal => self.theme.accent_primary(),
            TuiMode::Insert => self.theme.success(),
            TuiMode::Visual => self.theme.warning(),
            TuiMode::Command => self.theme.error(),
            TuiMode::Watch => self.theme.accent_primary(),
        };

        let block = Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(input_bg));

        let prefix = self.prefix_str();
        let prefix_width = prefix.width() as u16;

        let mut spans = Vec::new();
        spans.push(Span::styled(
            prefix,
            Style::default()
                .fg(border_color)
                .bg(input_bg)
                .add_modifier(Modifier::BOLD),
        ));

        if let Some(search_q) = &self.search_buffer {
            spans.push(Span::styled(
                "/",
                Style::default()
                    .fg(self.theme.fg_user())
                    .bg(input_bg)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                search_q.to_string(),
                Style::default().fg(self.theme.foreground()).bg(input_bg),
            ));
        } else {
            let text = self.buffer.as_str();
            let selection = self.buffer.get_selection_range();
            let mut current_word = String::new();
            let mut word_start_idx = 0;

            for (i, c) in text.chars().enumerate() {
                let is_last = i == text.chars().count() - 1;
                
                // Color badge text using marker info
                let mut style = Style::default().fg(theme_fg).bg(input_bg);
                for marker in &self.paste_markers {
                    if i >= marker.start && i < marker.end {
                        style = Style::default()
                            .fg(self.theme.popup_bg())
                            .bg(marker.color)
                            .add_modifier(Modifier::BOLD);
                        break;
                    }
                }
                
                if let Some((start, end)) = selection {
                    if i >= start && i < end {
                        style = style.bg(self.theme.bg_cursor()).fg(self.theme.foreground());
                    }
                }

                if c.is_whitespace() || is_last {
                    if is_last && !c.is_whitespace() {
                        current_word.push(c);
                    }
                    if current_word.starts_with('@') {
                        for (j, wc) in current_word.chars().enumerate() {
                            let char_idx = word_start_idx + j;
                            let mut w_style = style;
                            if selection.map_or(true, |(s, e)| char_idx < s || char_idx >= e) {
                                w_style = w_style.fg(accent_color).add_modifier(Modifier::BOLD);
                            }
                            spans.push(Span::styled(wc.to_string(), w_style));
                        }
                    } else {
                        for wc in current_word.chars() {
                            spans.push(Span::styled(wc.to_string(), style));
                        }
                    }
                    if !is_last || (is_last && c.is_whitespace()) {
                        spans.push(Span::styled(c.to_string(), style));
                    }
                    current_word.clear();
                    word_start_idx = i + 1;
                } else {
                    current_word.push(c);
                }
            }
        }

        let available_width = area.width.saturating_sub(2);
        self.available_width = available_width;
        self.available_height = area.height;
        let wrapped = Self::wrap_spans_into_lines(&spans, available_width);
        self.content_lines = wrapped.len();

        let inner_height = area.height.saturating_sub(1) as usize;
        let total_lines = wrapped.len();
        let scroll = self
            .scroll_offset
            .min(total_lines.saturating_sub(inner_height));
        let visible_wrapped: Vec<(Vec<Span<'static>>, bool)> = wrapped
            .into_iter()
            .skip(scroll)
            .take(inner_height)
            .collect();

        let lines: Vec<Line<'_>> = visible_wrapped
            .into_iter()
            .map(|(line_spans, _is_last)| Line::from(line_spans))
            .collect();

        let paragraph = Paragraph::new(lines).block(block);
        f.render_widget(paragraph, area);
        if !self.suggestions.is_empty() {
            self.render_suggestions(f, area);
        }

        if self.search_buffer.is_none() {
            self.render_cursor(f, area, prefix_width, available_width);
        } else {
            let cursor_x = area.x
                + self.search_buffer.as_ref().map_or(0, |s| s.len()) as u16
                + prefix_width
                + 1;
            if cursor_x < f.area().width {
                f.set_cursor_position((cursor_x, area.y));
            }
        }
    }

    pub(crate) fn render_suggestions(&self, f: &mut Frame, area: Rect) {
        let popup_width = 70.min(area.width.saturating_sub(4));
        let popup_height = self.suggestions.len().min(10) as u16 + 2;
        let y_pos = area.y.saturating_sub(popup_height);
        let popup_area = Rect {
            x: area.x + 4,
            y: y_pos,
            width: popup_width,
            height: popup_height,
        };

        // Same palette as every other overlay (see `popup::style`).
        let emulator_bg = self.theme.popup_bg();
        let selection_bg = self.theme.bg_selection();
        let border_color = self.theme.popup_border();
        let accent = self.theme.accent_primary();
        let desc_color = self.theme.fg_dim();

        f.render_widget(Clear, popup_area);

        let query = &self.current_file_query;
        let query_lower = query.to_lowercase();

        let items: Vec<ListItem> = self
            .suggestions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let is_selected = i == self.selected_suggestion;
                let icon = match s.trigger {
                    ContextTrigger::File => "@",
                    ContextTrigger::Command => "/",
                    ContextTrigger::Lsp => "$",
                    ContextTrigger::Tag => "#",
                };

                let trigger_style = if is_selected {
                    Style::default()
                        .fg(accent)
                        .bg(selection_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(accent).bg(emulator_bg)
                };

                let label = &s.label;
                let label_lower = label.to_lowercase();

                let mut spans = vec![Span::styled(format!(" {} ", icon), trigger_style)];

                if !query.is_empty() {
                    if let Some(match_start) = label_lower.find(&query_lower) {
                        let match_len = query.len().min(label.len().saturating_sub(match_start));
                        let before = &label[..match_start];
                        let matched = &label[match_start..match_start + match_len];
                        let after = &label[match_start + match_len..];

                        let base_style = if is_selected {
                            Style::default()
                                .fg(self.theme.foreground())
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(self.theme.fg_muted()).bg(emulator_bg)
                        };
                        let highlight_style = if is_selected {
                            Style::default()
                                .fg(self.theme.fg_bold())
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                                .fg(self.theme.fg_bold())
                                .bg(emulator_bg)
                                .add_modifier(Modifier::BOLD)
                        };

                        spans.push(Span::styled(before.to_string(), base_style));
                        spans.push(Span::styled(matched.to_string(), highlight_style));
                        spans.push(Span::styled(after.to_string(), base_style));
                    } else {
                        let style = if is_selected {
                            Style::default()
                                .fg(self.theme.foreground())
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(self.theme.fg_muted()).bg(emulator_bg)
                        };
                        spans.push(Span::styled(label.to_string(), style));
                    }
                } else {
                    let style = if is_selected {
                        Style::default()
                            .fg(self.theme.foreground())
                            .bg(selection_bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(self.theme.fg_muted()).bg(emulator_bg)
                    };
                    spans.push(Span::styled(label.to_string(), style));
                };

                if let Some(desc) = &s.description {
                    let desc_style = if is_selected {
                        Style::default().fg(desc_color).bg(selection_bg)
                    } else {
                        Style::default().fg(desc_color).bg(emulator_bg)
                    };
                    let sep_style = if is_selected {
                        Style::default().fg(self.theme.bg_cursor()).bg(selection_bg)
                    } else {
                        Style::default().fg(self.theme.border()).bg(emulator_bg)
                    };
                    spans.push(Span::styled(" \u{2502} ".to_string(), sep_style));
                    spans.push(Span::styled(desc.to_string(), desc_style));
                }

                let bg = if is_selected {
                    selection_bg
                } else {
                    emulator_bg
                };
                spans.push(Span::styled(" ".to_string(), Style::default().bg(bg)));

                ListItem::new(Line::from(spans))
            })
            .collect();

        let title = if self
            .suggestions
            .first()
            .map_or(false, |s| s.label.contains("model "))
        {
            " Select Model "
        } else if self
            .suggestions
            .first()
            .map_or(false, |s| matches!(s.trigger, ContextTrigger::File))
        {
            " Files "
        } else {
            " Suggestions "
        };
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .title(Span::styled(title, crate::components::popup::style::accent(&self.theme)))
                    .border_style(Style::default().fg(border_color).bg(emulator_bg))
                    .style(Style::default().bg(emulator_bg)),
            )
            .style(Style::default().bg(emulator_bg));
        f.render_widget(list, popup_area);
    }

    pub(crate) fn render_cursor(&self, f: &mut Frame, area: Rect, prefix_width: u16, available_width: u16) {
        if !matches!(
            self.mode,
            TuiMode::Insert | TuiMode::Command | TuiMode::Normal | TuiMode::Visual
        ) {
            return;
        }

        let (cursor_line, cursor_col) =
            self.compute_cursor_visual_pos(prefix_width, available_width);

        let visual_row = cursor_line as usize - self.scroll_offset;
        if visual_row >= area.height.saturating_sub(1) as usize {
            return;
        }

        let cursor_x = area.x + cursor_col;
        let cursor_y = area.y + visual_row as u16;

        if cursor_x < f.area().width && cursor_y < area.y + area.height {
            f.set_cursor_position((cursor_x, cursor_y));
        }
    }

}
