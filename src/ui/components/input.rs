use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};
use std::path::PathBuf;

use super::Mode;
use crate::domain::config::ShortcutConfig;
use crate::domain::context::{ContextTrigger, Suggestion};
use crate::domain::theme::Theme;
use crate::infrastructure::context::ContextAnalyzer;
use crate::ui::event::AppEvent;
use crate::util::{wayland_copy, wayland_paste};

#[derive(Debug, Clone)]
pub struct InputBuffer {
    text: Vec<char>,
    cursor: usize,
    selection_start: Option<usize>,
}

impl InputBuffer {
    pub fn new() -> Self {
        Self {
            text: Vec::new(),
            cursor: 0,
            selection_start: None,
        }
    }
    pub fn from_str_with_cursor(s: &str) -> Self {
        let chars: Vec<char> = s.chars().collect();
        let len = chars.len();
        Self {
            text: chars,
            cursor: len,
            selection_start: None,
        }
    }

    pub fn insert(&mut self, c: char) {
        let len = self.text.len();
        if self.cursor > len {
            self.cursor = len;
        }
        self.text.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn delete(&mut self) {
        if self.cursor > 0 && self.cursor <= self.text.len() {
            self.text.remove(self.cursor - 1);
            self.cursor -= 1;
        }
    }

    pub fn delete_selection(&mut self) -> Option<String> {
        if let Some((start, end)) = self.get_selection_range() {
            let removed: String = self.text.drain(start..end).collect();
            self.cursor = start;
            self.selection_start = None;
            return Some(removed);
        }
        None
    }

    pub fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }
    pub fn move_right(&mut self) {
        if self.cursor < self.text.len() {
            self.cursor += 1;
        }
    }

    pub fn move_word_forward(&mut self) {
        while self.cursor < self.text.len() && !self.text[self.cursor].is_alphanumeric() {
            self.cursor += 1;
        }
        while self.cursor < self.text.len() && self.text[self.cursor].is_alphanumeric() {
            self.cursor += 1;
        }
    }

    pub fn move_word_backward(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor -= 1;
        while self.cursor > 0 && !self.text[self.cursor].is_alphanumeric() {
            self.cursor -= 1;
        }
        while self.cursor > 0 && self.text[self.cursor - 1].is_alphanumeric() {
            self.cursor -= 1;
        }
    }

    pub fn move_to_start(&mut self) {
        self.cursor = 0;
    }
    pub fn move_to_end(&mut self) {
        self.cursor = self.text.len();
    }
    pub fn start_selection(&mut self) {
        self.selection_start = Some(self.cursor);
    }
    pub fn clear_selection(&mut self) {
        self.selection_start = None;
    }

    pub fn get_selection_range(&self) -> Option<(usize, usize)> {
        self.selection_start.map(|s| {
            let start = s.min(self.cursor);
            let end = s.max(self.cursor).min(self.text.len());
            (start, end)
        })
    }

    pub fn get_selected_text(&self) -> Option<String> {
        self.get_selection_range()
            .map(|(start, end)| self.text[start..end].iter().collect())
    }

    pub fn as_str(&self) -> String {
        self.text.iter().collect()
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.selection_start = None;
    }

    pub fn replace_range(&mut self, start: usize, end: usize, new_text: &str) {
        let start = start.min(self.text.len());
        let end = end.min(self.text.len()).max(start);
        let new_chars: Vec<char> = new_text.chars().collect();
        let new_len = new_chars.len();
        self.text.splice(start..end, new_chars);
        self.cursor = start + new_len;
    }
}

pub struct InputArea {
    buffer: InputBuffer,
    mode: Mode,
    suggestions: Vec<Suggestion>,
    selected_suggestion: usize,
    root_path: PathBuf,
    pub available_models: Vec<String>,
    pub shortcuts: ShortcutConfig,
    pub theme: Theme,
    pub icons: crate::domain::config::IconConfig,
    pub search_buffer: Option<String>,
    pub large_paste: Option<String>,
    current_file_query: String,
}

impl InputArea {
    pub fn new(
        root_path: PathBuf,
        shortcuts: ShortcutConfig,
        theme: Theme,
        icons: crate::domain::config::IconConfig,
    ) -> Self {
        Self {
            buffer: InputBuffer::new(),
            mode: Mode::Normal,
            suggestions: Vec::new(),
            selected_suggestion: 0,
            root_path,
            available_models: Vec::new(),
            shortcuts,
            theme,
            icons,
            search_buffer: None,
            large_paste: None,
            current_file_query: String::new(),
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }

        let input_bg = Color::Rgb(15, 20, 25); // #0f1419
        let theme_fg = Theme::to_ratatui_color(self.theme.colors.foreground);
        let accent_color = Theme::to_ratatui_color(self.theme.colors.accent_primary);

        let border_color = match self.mode {
            Mode::Normal => Theme::to_ratatui_color(self.theme.colors.accent_primary),
            Mode::Insert => Theme::to_ratatui_color(self.theme.colors.success),
            Mode::Visual => Theme::to_ratatui_color(self.theme.colors.warning),
            Mode::Command => Theme::to_ratatui_color(self.theme.colors.error),
        };

        let block = Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(input_bg));

        let mut spans = Vec::new();
        let prefix = match self.mode {
            Mode::Insert => "  > ".to_string(),
            Mode::Command => "  : ".to_string(),
            Mode::Visual => format!(" {} ", self.icons.visual),
            _ => "    ".to_string(),
        };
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
            if let Some(ref lp) = self.large_paste {
                let lines = lp.lines().count();
                spans.push(Span::styled(
                    format!("[PASTE: {} lines] ", lines),
                    Style::default()
                        .fg(Color::Black)
                        .bg(accent_color)
                        .add_modifier(Modifier::BOLD),
                ));
            }

            let selection = self.buffer.get_selection_range();
            let mut current_word = String::new();
            let mut word_start_idx = 0;

            for (i, c) in text.chars().enumerate() {
                let is_last = i == text.len() - 1;
                let mut style = Style::default().fg(theme_fg).bg(input_bg);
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

        let paragraph = Paragraph::new(vec![Line::from(""), Line::from(spans)]).block(block);
        f.render_widget(paragraph, area);
        if !self.suggestions.is_empty() {
            self.render_suggestions(f, area);
        }

        if self.search_buffer.is_none() {
            self.render_cursor(f, area);
        } else {
            let cursor_x = area.x + self.search_buffer.as_ref().map_or(0, |s| s.len()) as u16 + 6;
            if cursor_x < f.area().width {
                f.set_cursor_position((cursor_x, area.y + 1));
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

        let emulator_bg = Color::Rgb(2, 4, 8);
        let selection_bg = Color::Rgb(12, 17, 23);
        let border_color = Color::Rgb(40, 40, 40);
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
                        Style::default().fg(Color::Rgb(40, 40, 40)).bg(emulator_bg)
                    };
                    spans.push(Span::styled(" \u{2502} ".to_string(), sep_style));
                    spans.push(Span::styled(desc.to_string(), desc_style));
                }

                let bg = if is_selected { selection_bg } else { emulator_bg };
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

    fn render_cursor(&self, f: &mut Frame, area: Rect) {
        if !matches!(
            self.mode,
            Mode::Insert | Mode::Command | Mode::Normal | Mode::Visual
        ) {
            return;
        }

        // Calculamos el offset extra si hay un paste grande
        let paste_offset = if let Some(ref lp) = self.large_paste {
            let lines = lp.lines().count();
            // "[PASTE: X lines] " -> longitud de los caracteres + 1
            format!("[PASTE: {} lines] ", lines).len() as u16
        } else {
            0
        };

        let cursor_x = area.x + self.buffer.cursor as u16 + 4 + paste_offset;
        let cursor_y = area.y + 1;
        if cursor_x < f.area().width && cursor_y < f.area().height {
            f.set_cursor_position((cursor_x, cursor_y));
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        if self.is_shortcut(&key, &self.shortcuts.open_model_picker) {
            let text = self.buffer.as_str();
            if text.trim().starts_with("/model") {
                self.buffer.clear();
                return Some(AppEvent::OpenModelPicker);
            }
        }

        if !self.suggestions.is_empty() {
            match key.code {
                KeyCode::Tab | KeyCode::Enter => {
                    self.apply_suggestion();
                    return None;
                }
                KeyCode::Down => {
                    self.selected_suggestion =
                        (self.selected_suggestion + 1) % self.suggestions.len();
                    return None;
                }
                KeyCode::Up => {
                    if self.selected_suggestion == 0 {
                        self.selected_suggestion = self.suggestions.len() - 1;
                    } else {
                        self.selected_suggestion -= 1;
                    }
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
            Mode::Insert | Mode::Command => self.handle_insert_key(key),
            Mode::Normal => self.handle_normal_key(key),
            Mode::Visual => self.handle_visual_key(key),
        }
    }

    fn is_shortcut(&self, key: &KeyEvent, shortcut_str: &str) -> bool {
        let parts: Vec<&str> = shortcut_str.split('+').collect();
        let mut modifiers = KeyModifiers::NONE;
        let mut key_code = KeyCode::Null;

        for part in parts {
            match part.to_lowercase().as_str() {
                "shift" => modifiers.insert(KeyModifiers::SHIFT),
                "ctrl" => modifiers.insert(KeyModifiers::CONTROL),
                "alt" => modifiers.insert(KeyModifiers::ALT),
                "enter" => key_code = KeyCode::Enter,
                "esc" => key_code = KeyCode::Esc,
                s if s.len() == 1 => key_code = KeyCode::Char(s.chars().next().unwrap()),
                _ => {}
            }
        }
        key.code == key_code && key.modifiers == modifiers
    }

    fn handle_insert_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        match key.code {
            KeyCode::Char(c) => {
                self.buffer.insert(c);
                self.update_suggestions();
                None
            }
            KeyCode::Backspace => {
                self.buffer.delete();
                self.update_suggestions();
                None
            }
            KeyCode::Left => {
                self.buffer.move_left();
                None
            }
            KeyCode::Right => {
                self.buffer.move_right();
                None
            }
            KeyCode::Esc => {
                self.set_mode(Mode::Normal);
                None
            }
            KeyCode::Enter => {
                let text = self.buffer.as_str().trim().to_string();
                if text.starts_with("/model") {
                    self.buffer.clear();
                    return Some(AppEvent::OpenModelPicker);
                }
                if text.starts_with("/session") {
                    self.buffer.clear();
                    return Some(AppEvent::OpenSessions);
                }
                if text == "/clear" {
                    self.buffer.clear();
                    self.large_paste = None;
                    return Some(AppEvent::SendMessage("/clear".to_string()));
                }
                if self.is_shortcut(&key, &self.shortcuts.send_message) {
                    let full_text = self.get_full_text();
                    Some(AppEvent::SendMessage(full_text))
                } else {
                    self.buffer.insert('\n');
                    None
                }
            }
            _ => None,
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        match key.code {
            KeyCode::Char('i') => {
                self.set_mode(Mode::Insert);
                None
            }
            KeyCode::Char('v') => {
                self.set_mode(Mode::Visual);
                self.buffer.start_selection();
                None
            }
            KeyCode::Char(':') => {
                self.set_mode(Mode::Command);
                None
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                None
            }
            KeyCode::Char('p') => {
                self.paste_from_clipboard();
                None
            }
            _ => None,
        }
    }

    fn handle_visual_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                None
            }
            KeyCode::Char('y') => {
                if let Some(text) = self.buffer.get_selected_text() {
                    let _ = wayland_copy(&text);
                }
                self.set_mode(Mode::Normal);
                None
            }
            KeyCode::Char('d') | KeyCode::Char('x') => {
                self.buffer.delete_selection();
                self.set_mode(Mode::Normal);
                None
            }
            KeyCode::Char(':') => {
                if let Some(selected_text) = self.buffer.get_selected_text() {
                    self.set_mode(Mode::Normal);
                    Some(AppEvent::ParallelActionRequest {
                        command: ":".to_string(),
                        context: selected_text,
                    })
                } else {
                    self.set_mode(Mode::Normal);
                    None
                }
            }
            KeyCode::Esc => {
                self.set_mode(Mode::Normal);
                None
            }
            _ => None,
        }
    }

    pub fn handle_paste(&mut self, text: String) {
        // Sanitización estricta para evitar panics por caracteres de control
        let sanitized: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .collect();

        let lines_count = sanitized.lines().count();
        if lines_count > 3 {
            self.large_paste = Some(sanitized);
        } else {
            // Para pastes pequeños, convertimos saltos de línea en espacios
            let flat_text = sanitized.replace(['\n', '\r'], " ");
            for c in flat_text.chars() {
                self.buffer.insert(c);
            }
        }
    }

    fn paste_from_clipboard(&mut self) {
        if let Ok(text) = wayland_paste() {
            self.handle_paste(text);
        }
    }

    pub fn get_full_text(&mut self) -> String {
        let mut final_text = self.buffer.as_str();
        if let Some(lp) = self.large_paste.take() {
            if final_text.is_empty() {
                final_text = lp;
            } else {
                final_text = format!("{}\n\n--- Paste Content ---\n{}", final_text, lp);
            }
        }
        self.buffer.clear();
        final_text
    }

    fn update_suggestions(&mut self) {
        let text = self.buffer.as_str();
        if let Some(m) = ContextAnalyzer::find_match(&text, self.buffer.cursor) {
            match m.trigger {
                ContextTrigger::File => {
                    self.current_file_query = m.query.clone();
                    self.suggestions =
                        ContextAnalyzer::get_file_suggestions(&m.query, &self.root_path);
                }
                ContextTrigger::Command => {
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
                        let cmds = vec!["clear", "exit", "model ", "explain", "review", "session"];
                        self.suggestions = cmds
                            .into_iter()
                            .filter(|c| c.starts_with(&m.query))
                            .map(|c| Suggestion {
                                label: c.to_string(),
                                description: None,
                                trigger: ContextTrigger::Command,
                            })
                            .collect();
                    }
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
        if let Some(s) = self.suggestions.get(self.selected_suggestion) {
            let text = self.buffer.as_str();
            if let Some(m) = ContextAnalyzer::find_match(&text, self.buffer.cursor) {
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
        self.suggestions.clear();
        self.current_file_query.clear();
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if mode != Mode::Visual {
            self.buffer.clear_selection();
        }
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
}
