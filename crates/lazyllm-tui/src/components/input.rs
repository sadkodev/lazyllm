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
use super::{EMULATOR_BG, SELECTION_BG, BORDER_COLOR};
use lazyllm_app::use_cases::shortcut_management::ShortcutEngine;
use lazyllm_core::config::{CommandsConfig, ShortcutConfig, ShortcutMode};
use lazyllm_core::context::{ContextTrigger, Suggestion};
use lazyllm_core::shortcut::ShortcutAction;
use lazyllm_core::theme::Theme;
use lazyllm_app::context::analyzer::ContextAnalyzer;
use crate::event::AppEvent;
use crate::clipboard::{clipboard_copy, clipboard_paste};
use crate::components::input_buffer::InputBuffer;


pub struct InputArea {
    buffer: InputBuffer,
    mode: TuiMode,
    suggestions: Vec<Suggestion>,
    selected_suggestion: usize,
    root_path: PathBuf,
    pub available_models: Vec<String>,
    agent_mode: AgentMode,
    pub shortcut_engine: ShortcutEngine,
    pub theme: Theme,
    pub icons: lazyllm_core::config::IconConfig,
    pub commands_config: CommandsConfig,
    pub search_buffer: Option<String>,
    current_file_query: String,
    scroll_offset: usize,
    available_width: u16,
    available_height: u16,
    content_lines: usize,
    desired_col: Option<u16>,
    paste_markers: Vec<PasteMarker>,
}

#[derive(Debug, Clone)]
struct PasteMarker {
    start: usize,
    end: usize,
    badge_text: String,
    content: String,
    color: Color,
}

impl InputArea {
    pub fn new(
        root_path: PathBuf,
        shortcut_config: ShortcutConfig,
        theme: Theme,
        icons: lazyllm_core::config::IconConfig,
        commands_config: CommandsConfig,
    ) -> Self {
        Self {
            buffer: InputBuffer::new(),
            mode: TuiMode::Normal,
            suggestions: Vec::new(),
            selected_suggestion: 0,
            root_path,
            available_models: Vec::new(),
            agent_mode: AgentMode::None,
            shortcut_engine: ShortcutEngine::new(shortcut_config),
            theme,
            icons,
            commands_config,
            search_buffer: None,
            current_file_query: String::new(),
            scroll_offset: 0,
            available_width: 80,
            available_height: 3,
            content_lines: 1,
            desired_col: None,
            paste_markers: Vec::new(),
        }
    }

    pub fn desired_height(&self) -> u16 {
        (self.content_lines as u16).saturating_add(1).clamp(3, 10)
    }

    fn prefix_str(&self) -> String {
        match self.mode {
            TuiMode::Insert => format!(" {} ", self.icons.prompt),
            TuiMode::Command => format!(" {} ", self.icons.command),
            TuiMode::Visual => format!(" {} ", self.icons.visual),
            _ => "  ".to_string(),
        }
    }

    fn wrap_spans_into_lines(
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

    fn compute_cursor_visual_pos(&self, prefix_width: u16, available_width: u16) -> (u16, u16) {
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

        if col == avail_w as u16 && cursor_char == text.len() {
            line += 1;
            col = 0;
        }

        (line, col)
    }

    fn visual_line_starts(&self, prefix_width: usize, available_width: usize) -> Vec<usize> {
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

    fn move_cursor_vertical(&mut self, direction: i8) {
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
            .unwrap_or(self.buffer.as_str().len());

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

    fn current_shortcut_mode(&self) -> ShortcutMode {
        ShortcutMode::from(&self.mode)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }

        let input_bg = Color::Rgb(15, 20, 25);
        let theme_fg = Theme::to_ratatui_color(self.theme.colors.foreground);
        let accent_color = Theme::to_ratatui_color(self.theme.colors.accent_primary);

        let border_color = match self.mode {
            TuiMode::Normal => Theme::to_ratatui_color(self.theme.colors.accent_primary),
            TuiMode::Insert => Theme::to_ratatui_color(self.theme.colors.success),
            TuiMode::Visual => Theme::to_ratatui_color(self.theme.colors.warning),
            TuiMode::Command => Theme::to_ratatui_color(self.theme.colors.error),
            TuiMode::Watch => Theme::to_ratatui_color(self.theme.colors.accent_primary),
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
                    .fg(Color::Cyan)
                    .bg(input_bg)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                search_q.to_string(),
                Style::default().fg(Color::White).bg(input_bg),
            ));
        } else {
            let text = self.buffer.as_str();
            let selection = self.buffer.get_selection_range();
            let mut current_word = String::new();
            let mut word_start_idx = 0;

            for (i, c) in text.chars().enumerate() {
                let is_last = i == text.len() - 1;
                
                // Color badge text using marker info
                let mut style = Style::default().fg(theme_fg).bg(input_bg);
                for marker in &self.paste_markers {
                    if i >= marker.start && i < marker.end {
                        style = Style::default()
                            .fg(Color::Black)
                            .bg(marker.color)
                            .add_modifier(Modifier::BOLD);
                        break;
                    }
                }
                
                if let Some((start, end)) = selection {
                    if i >= start && i < end {
                        style = style.bg(Color::Rgb(60, 60, 60)).fg(Color::White);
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

    fn render_suggestions(&self, f: &mut Frame, area: Rect) {
        let popup_width = 70.min(area.width.saturating_sub(4));
        let popup_height = self.suggestions.len().min(10) as u16 + 2;
        let y_pos = area.y.saturating_sub(popup_height);
        let popup_area = Rect {
            x: area.x + 4,
            y: y_pos,
            width: popup_width,
            height: popup_height,
        };

        let emulator_bg = EMULATOR_BG;
        let selection_bg = Color::Rgb(12, 17, 23);
        let border_color = BORDER_COLOR;
        let accent = Theme::to_ratatui_color(self.theme.colors.accent_primary);
        let desc_color = Color::Rgb(100, 110, 120);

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
                                .fg(Color::White)
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::Gray).bg(emulator_bg)
                        };
                        let highlight_style = if is_selected {
                            Style::default()
                                .fg(Color::Yellow)
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                                .fg(Color::Yellow)
                                .bg(emulator_bg)
                                .add_modifier(Modifier::BOLD)
                        };

                        spans.push(Span::styled(before.to_string(), base_style));
                        spans.push(Span::styled(matched.to_string(), highlight_style));
                        spans.push(Span::styled(after.to_string(), base_style));
                    } else {
                        let style = if is_selected {
                            Style::default()
                                .fg(Color::White)
                                .bg(selection_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::Gray).bg(emulator_bg)
                        };
                        spans.push(Span::styled(label.to_string(), style));
                    }
                } else {
                    let style = if is_selected {
                        Style::default()
                            .fg(Color::White)
                            .bg(selection_bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Gray).bg(emulator_bg)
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
                        Style::default().fg(Color::Rgb(60, 60, 60)).bg(selection_bg)
                    } else {
                        Style::default().fg(BORDER_COLOR).bg(emulator_bg)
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
                    .title(title)
                    .border_style(Style::default().fg(border_color))
                    .style(Style::default().bg(emulator_bg)),
            )
            .style(Style::default().bg(emulator_bg));
        f.render_widget(list, popup_area);
    }

    fn render_cursor(&self, f: &mut Frame, area: Rect, prefix_width: u16, available_width: u16) {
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

    pub fn on_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        if key.modifiers.contains(KeyModifiers::ALT) && key.code == KeyCode::Char('n') {
            return Some(AppEvent::OpenShellPopup(Some("".to_string())));
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.modifiers.contains(KeyModifiers::ALT) {
            let content = if self.mode == TuiMode::Visual {
                self.buffer.get_selected_text()
            } else {
                let text = self.buffer.as_str();
                if text.is_empty() { None } else { Some(text) }
            };
            return Some(AppEvent::OpenShellPopup(content));
        }

        let smode = self.current_shortcut_mode();
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        if !self.suggestions.is_empty() {
            match key.code {
                KeyCode::Tab => {
                    self.apply_suggestion();
                    return None;
                }
                KeyCode::Enter => {
                    self.apply_suggestion();
                    // After applying a suggestion with Enter, we want to actually SEND it
                    // so we re-resolve the action or just manually trigger it.
                    let smode = self.current_shortcut_mode();
                    if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
                        return self.handle_action(action, &key);
                    }
                    return None;
                }
                KeyCode::Down => {
                    self.selected_suggestion =
                        (self.selected_suggestion + 1) % self.suggestions.len();
                    self.apply_suggestion_internal(false);
                    return None;
                }
                KeyCode::Up => {
                    if self.selected_suggestion == 0 {
                        self.selected_suggestion = self.suggestions.len() - 1;
                    } else {
                        self.selected_suggestion -= 1;
                    }
                    self.apply_suggestion_internal(false);
                    return None;
                }
                KeyCode::Esc => {
                    self.suggestions.clear();
                    return None;
                }
                _ => {}
            }
        }

        match self.mode {
            TuiMode::Insert | TuiMode::Command => self.handle_insert_key(key),
            TuiMode::Normal | TuiMode::Watch => self.handle_normal_key(key),
            TuiMode::Visual => self.handle_visual_key(key),
        }
    }

    fn handle_action(&mut self, action: ShortcutAction, _key: &KeyEvent) -> Option<AppEvent> {
        match action {
            ShortcutAction::Quit => Some(AppEvent::Quit),
            ShortcutAction::EnterInsert => {
                self.set_mode(TuiMode::Insert);
                None
            }
            ShortcutAction::EnterNormal => {
                self.set_mode(TuiMode::Normal);
                None
            }
            ShortcutAction::EnterVisual => {
                self.set_mode(TuiMode::Visual);
                self.buffer.start_selection();
                None
            }
            ShortcutAction::EnterCommand => {
                self.set_mode(TuiMode::Command);
                None
            }
            ShortcutAction::SendMessage => {
                let text = self.buffer.as_str().trim().to_string();
                if text.is_empty() {
                    self.suggestions.clear();
                    return None;
                }

                let (cmd_full, is_cmd, cmd_trigger) = if self.mode == TuiMode::Command {
                    (text.clone(), true, '/')
                } else if text.starts_with('/') {
                    (text[1..].trim().to_string(), true, '/')
                } else if text.starts_with('$') {
                    (text[1..].trim().to_string(), true, '$')
                } else {
                    ("".to_string(), false, ' ')
                };

                if is_cmd {
                    let cmd_name = cmd_full.split_whitespace().next().unwrap_or("").to_string();
                    let cmd_args: Vec<&str> = cmd_full.split_whitespace().collect();
                    let rest_args = if cmd_args.len() > 1 { cmd_args[1..].join(" ") } else { String::new() };

                    if let Some(cmd) = self.commands_config.find_command(&cmd_name, cmd_trigger) {
                        self.buffer.clear();
                        self.suggestions.clear();


                        match cmd.name.as_str() {
                            "clear" => {
                                return Some(AppEvent::SendMessage("/clear".to_string()));
                            }
                            "model" => {
                                if !rest_args.is_empty() {
                                    if let Some(actual_name) = self.available_models.iter().find(|m| m.to_lowercase() == rest_args.to_lowercase()) {
                                        return Some(AppEvent::SendMessage(format!("/model {}", actual_name)));
                                    }
                                }
                                return Some(AppEvent::OpenModelPicker);
                            }
                            "session" => {
                                return Some(AppEvent::OpenSessions);
                            }
                            "exit" | "quit" | "q" => {
                                return Some(AppEvent::Quit);
                            }
                            "help" => {
                                return Some(AppEvent::ShowHelp);
                            }
                            "watch" => {
                                return Some(AppEvent::StartWatchMode);
                            }
                            "mcp" => {
                                return Some(AppEvent::OpenMcpList(vec![]));
                            }
                            "explain" | "review" => {
                                if cmd.requires_context {
                                    let command = if cmd.name == "explain" { "/explain" } else { "/review" };
                                    return Some(AppEvent::ParallelActionRequest {
                                        command: command.to_string(),
                                        context: rest_args,
                                    });
                                }
                            }
                            "lsp" => {
                                return Some(AppEvent::LspContext { command: "$lsp".into(), args: rest_args });
                            }
                            "git" => {
                                return Some(AppEvent::GitContext { command: "$git".into(), args: rest_args });
                            }
                            "dbg" => {
                                return Some(AppEvent::DebugContext { command: "$dbg".into(), args: rest_args });
                            }
                            "agent" | "plan" => {
                                // Route through to TUI handler (SendMessage)
                                let full_text = format!("{}{}{}",
                                    cmd_trigger, cmd_name,
                                    if rest_args.is_empty() { String::new() } else { format!(" {}", rest_args) }
                                );
                                return Some(AppEvent::SendMessage(full_text));
                            }
                            _ => {}
                        }
                    }

                    if self.mode == TuiMode::Command || text.starts_with('/') || text.starts_with('$') {
                        self.buffer.clear();
                        self.suggestions.clear();

                        return Some(AppEvent::SendMessage(format!("[TOOL_ERROR] Unknown command: {}{}", cmd_trigger, cmd_full)));
                    }
                } else {
                    self.suggestions.clear();
                }

                let full_text = self.get_full_text();
                Some(AppEvent::SendMessage(full_text))
            }
            ShortcutAction::NewLine => {
                self.buffer.insert('\n');
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            ShortcutAction::ClearChat => {
                self.buffer.clear();
                Some(AppEvent::ClearChat)
            }
            ShortcutAction::ShowHelp => Some(AppEvent::ShowHelp),
            ShortcutAction::OpenModelPicker => {
                let text = self.buffer.as_str();
                if text.trim().starts_with("/model") {
                    self.buffer.clear();
                }
                Some(AppEvent::OpenModelPicker)
            }
            ShortcutAction::OpenSessions => Some(AppEvent::OpenSessions),
            ShortcutAction::OpenSearch => Some(AppEvent::OpenSearch),
            ShortcutAction::OpenActionMenu => Some(AppEvent::OpenActionMenu),
            ShortcutAction::OpenShortcutEditor => Some(AppEvent::OpenShortcutEditor),
            ShortcutAction::CursorUp
            | ShortcutAction::CursorDown
            | ShortcutAction::StartSelection
            | ShortcutAction::CopySelection
            | ShortcutAction::JumpNextMatch
            | ShortcutAction::JumpPrevMatch => None,
            ShortcutAction::NextAgentMode => {
                let next = match self.agent_mode {
                    AgentMode::None => AgentMode::Plan,
                    AgentMode::Plan => AgentMode::Build,
                    AgentMode::Build => AgentMode::Explore,
                    AgentMode::Explore => AgentMode::None,
                };
                self.agent_mode = next;
                Some(AppEvent::AgentModeChanged(next))
            }
        }
    }

    fn handle_insert_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::from(&self.mode);
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        // Shift marker positions when editing after a paste
        self.update_marker_positions_after_edit();

        match key.code {
            KeyCode::Char(c) => {
                // If cursor is inside a marker area, NOP (badge is immovable)
                let cursor = self.buffer.cursor();
                if self.is_inside_marker(cursor) {
                    return None;
                }
                self.buffer.insert(c);
                self.shift_marker_positions(cursor, 1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Backspace => {
                let cursor = self.buffer.cursor();
                // If cursor is inside a marker, delete entire badge + marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor > m.start && cursor <= m.end) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                // If cursor is right after a marker, delete the entire marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor == m.end) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                self.buffer.delete();
                self.shift_marker_positions(cursor, -1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Left => {
                let cursor = self.buffer.cursor();
                // If at marker end, jump to marker start
                if let Some(jump_to) = self.is_at_marker_boundary(cursor, "left") {
                    self.buffer.set_cursor(jump_to);
                } else {
                    self.buffer.move_left();
                }
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Right => {
                let cursor = self.buffer.cursor();
                // If at marker start, jump to marker end
                if let Some(jump_to) = self.is_at_marker_boundary(cursor, "right") {
                    self.buffer.set_cursor(jump_to);
                } else {
                    self.buffer.move_right();
                }
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            KeyCode::Delete => {
                let cursor = self.buffer.cursor();
                // If cursor is at marker start, delete the entire marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor == m.start) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                self.buffer.delete();
                self.shift_marker_positions(cursor, -1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            _ => None,
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::Normal;
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('p') => {
                self.paste_from_clipboard();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            _ => None,
        }
    }

    fn handle_visual_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::Visual;
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            KeyCode::Char('y') => {
                if let Some(text) = self.buffer.get_selected_text() {
                    let _ = clipboard_copy(&text);
                }
                self.set_mode(TuiMode::Normal);
                None
            }
            KeyCode::Char('d') | KeyCode::Char('x') => {
                self.buffer.delete_selection();
self.set_mode(TuiMode::Normal);
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char(':') => {
                if let Some(selected_text) = self.buffer.get_selected_text() {
                    self.set_mode(TuiMode::Normal);
                    Some(AppEvent::ParallelActionRequest {
                        command: ":".to_string(),
                        context: selected_text,
                    })
                } else {
                    self.set_mode(TuiMode::Normal);
                    None
                }
            }
            _ => None,
        }
    }

    fn scroll_to_cursor(&mut self) {
        let prefix = self.prefix_str();
        let prefix_width = prefix.width() as u16;
        let available_width = self.available_width;
        if available_width == 0 {
            return;
        }
        let (cursor_line, _) = self.compute_cursor_visual_pos(prefix_width, available_width);
        let max_visible = self.available_height.saturating_sub(1) as usize;
        if (cursor_line as usize) > self.scroll_offset + max_visible {
            self.scroll_offset = cursor_line as usize - max_visible;
        }
        if (cursor_line as usize) < self.scroll_offset {
            self.scroll_offset = cursor_line as usize;
        }
    }

    pub fn handle_paste(&mut self, text: String) {
        let sanitized: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .collect();
        let lines_count = sanitized.lines().count();
        
        if lines_count > 1 {
            use crate::content_detector::ContentDetector;
            let (content_type, processed) = ContentDetector::detect(&sanitized, None);
            let (badge_text, color) = ContentDetector::badge_text(&content_type);
            let badge_with_space = format!("{} ", badge_text);
            
            let start = self.buffer.cursor();
            self.buffer.insert_str(&badge_with_space);
            let end = self.buffer.cursor();
            
            self.paste_markers.push(PasteMarker {
                start,
                end,
                badge_text: badge_with_space,
                content: processed,
                color,
            });
        } else {
            self.buffer.insert_str(&sanitized);
        }
        self.update_suggestions();
        self.scroll_to_cursor();
    }

    fn paste_from_clipboard(&mut self) {
        if let Ok(text) = clipboard_paste() {
            self.handle_paste(text);
        }
    }

    pub fn clear_text(&mut self) {
        self.buffer.clear();
    }

    pub fn get_full_text(&mut self) -> String {
        let mut result = self.buffer.as_str().to_string();
        
        let mut markers = std::mem::take(&mut self.paste_markers);
        // Replace in reverse order (end to start) to keep positions stable
        markers.sort_by_key(|m| std::cmp::Reverse(m.start));
        
        for marker in &markers {
            match result.get(marker.start..marker.end) {
                Some(badge) if badge == marker.badge_text => {
                    result.replace_range(marker.start..marker.end, &marker.content);
                }
                _ => {
                    // Badge was modified or moved, just append content
                    result.push_str(&format!("\n{}", marker.content));
                }
            }
        }
        
        self.buffer.clear();
        self.scroll_offset = 0;
        result
    }

    fn is_inside_marker(&self, pos: usize) -> bool {
        self.paste_markers.iter().any(|m| pos > m.start && pos < m.end)
    }

    fn is_at_marker_boundary(&self, pos: usize, side: &str) -> Option<usize> {
        for m in &self.paste_markers {
            if side == "left" && pos == m.end {
                return Some(m.start);
            }
            if side == "right" && pos == m.start {
                return Some(m.end);
            }
        }
        None
    }

    fn marker_at_pos(&self, pos: usize) -> Option<&PasteMarker> {
        self.paste_markers.iter().find(|m| pos >= m.start && pos < m.end)
    }

    fn shift_marker_positions(&mut self, pos: usize, delta: isize) {
        for m in &mut self.paste_markers {
            if m.start >= pos {
                if delta > 0 {
                    m.start += delta as usize;
                    m.end += delta as usize;
                } else {
                    m.start = m.start.saturating_sub((-delta) as usize);
                    m.end = m.end.saturating_sub((-delta) as usize);
                }
            }
        }
    }

    fn update_marker_positions_after_edit(&mut self) {
        self.paste_markers.retain(|m| m.start < m.end && m.end <= self.buffer.as_str().len());
    }

    fn update_suggestions(&mut self) {
        let text = self.buffer.as_str();

        if self.mode == TuiMode::Command && !text.contains(['@', '#', '$']) {
            let query = text.to_lowercase();
            let matching = self.commands_config.matching_commands(&query, '/');
            self.suggestions = matching
                .into_iter()
                .map(|c| Suggestion {
                    label: c.name.clone(),
                    description: c.description.clone(),
                    trigger: ContextTrigger::Command,
                })
                .collect();
            self.selected_suggestion = 0;
            return;
        }

        if let Some(m) = ContextAnalyzer::find_match(&text, self.buffer.cursor()) {
            match m.trigger {
                ContextTrigger::File => {
                    self.current_file_query = m.query.clone();
                    self.suggestions =
                        ContextAnalyzer::get_file_suggestions(&m.query, &self.root_path);
                }
                ContextTrigger::Command => {
                    if self.mode == TuiMode::Insert && m.range.0 != 0 {
                        self.suggestions.clear();
                        return;
                    }
                    self.current_file_query.clear();
                    if m.query.starts_with("model ") {
                        let filter_q = m.query.replace("model ", "").to_lowercase();
                        self.suggestions = self
                            .available_models
                            .iter()
                            .filter(|m| m.to_lowercase().contains(&filter_q))
                            .map(|m| Suggestion {
                                label: format!("model {}", m),
                                description: None,
                                trigger: ContextTrigger::Command,
                            })
                            .collect();
                    } else {
                        let matching = self.commands_config.matching_commands(&m.query, '/');
                        self.suggestions = matching
                            .into_iter()
                            .map(|c| Suggestion {
                                label: c.name.clone(),
                                description: c.description.clone(),
                                trigger: ContextTrigger::Command,
                            })
                            .collect();
                    }
                }
                ContextTrigger::Lsp => {
                    self.current_file_query.clear();
                    let matching = self.commands_config.matching_commands(&m.query, '$');
                    self.suggestions = matching
                        .into_iter()
                        .map(|c| Suggestion {
                            label: c.name.clone(),
                            description: c.description.clone(),
                            trigger: ContextTrigger::Lsp,
                        })
                        .collect();
                }
                _ => {
                    self.current_file_query.clear();
                    self.suggestions.clear();
                }
            }
            self.selected_suggestion = 0;
        } else {
            self.current_file_query.clear();
            self.suggestions.clear();
        }
    }

    fn apply_suggestion(&mut self) {
        self.apply_suggestion_internal(true);
    }

    fn apply_suggestion_internal(&mut self, clear_state: bool) {
        if let Some(s) = self.suggestions.get(self.selected_suggestion) {
            let text = self.buffer.as_str();

            if self.mode == TuiMode::Command && s.trigger == ContextTrigger::Command {
                self.buffer.clear();
                self.buffer.insert_str(&s.label);
            } else if let Some(m) = ContextAnalyzer::find_match(&text, self.buffer.cursor()) {
                let trigger_char = match s.trigger {
                    ContextTrigger::File => "@",
                    ContextTrigger::Command => "/",
                    ContextTrigger::Lsp => "$",
                    ContextTrigger::Tag => "#",
                };
                self.buffer.replace_range(
                    m.range.0,
                    m.range.1,
                    &format!("{}{}", trigger_char, s.label),
                );
            }
        }
        if clear_state {
            self.suggestions.clear();
            self.current_file_query.clear();
        }
    }

    pub fn set_mode(&mut self, mode: TuiMode) {
        self.mode = mode;
        if mode != TuiMode::Visual {
            self.buffer.clear_selection();
        }
    }
    pub fn input_mode(&self) -> TuiMode {
        self.mode
    }

    pub fn set_input_mode(&mut self, mode: TuiMode) {
        self.mode = mode;
    }

    pub fn agent_mode(&self) -> AgentMode {
        self.agent_mode
    }

    pub fn set_agent_mode(&mut self, mode: AgentMode) {
        self.agent_mode = mode;
    }
}
