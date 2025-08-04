use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, Borders, Paragraph},
};

use super::Mode;

#[derive(Debug, Clone)]
pub struct InputBuffer {
    text: Vec<char>,
    cursor: usize,
    selection: Option<(usize, usize)>,
    wrap_text: bool,
}

impl InputBuffer {
    pub fn new() -> Self {
        Self {
            text: Vec::new(),
            cursor: 0,
            selection: None,
            wrap_text: false,
        }
    }

    pub fn from_str_with_cursor(s: &str) -> Self {
        Self {
            text: s.chars().collect(),
            cursor: s.len(),
            selection: None,
            wrap_text: false,
        }
    }

    pub fn insert(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn delete(&mut self) {
        if self.cursor > 0 {
            self.text.remove(self.cursor - 1);
            self.cursor -= 1;
        }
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

    pub fn set_selection(&mut self, start: usize, end: usize) {
        self.selection = Some((start.min(end), start.max(end)));
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub fn get_selected_text(&self) -> Option<String> {
        self.selection
            .map(|(start, end)| self.text[start..end].iter().collect())
    }
    //TODO: Export this function to the public utility module
    pub fn get_cursor_position(&self, width: usize) -> (usize, usize) {
        if !self.wrap_text || width == 0 {
            return (0, self.cursor);
        }

        let text_before_cursor: String = self.text[..self.cursor].iter().collect();
        let mut line = 0;
        let mut col = 0;

        for ch in text_before_cursor.chars() {
            if ch == '\n' || col + 1 > width {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }

        (line, col)
    }

    pub fn toggle_wrapping(&mut self) {
        self.wrap_text = !self.wrap_text;
    }

    pub fn as_str(&self) -> String {
        self.text.iter().collect()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.selection = None;
    }

    pub fn get_wrapperd_lines(&self, width: usize) -> Vec<String> {
        if !self.wrap_text || width == 0 {
            return vec![self.as_str()];
        }

        let text = self.as_str();
        if text.is_empty() {
            return vec![String::new()];
        }

        let mut lines = Vec::new();
        let mut current_line = String::new();

        for ch in text.chars() {
            if ch == '\n' {
                lines.push(current_line);
                current_line = String::new();
            } else if current_line.len() >= width {
                lines.push(current_line);
                current_line = ch.to_string();
            } else {
                current_line.push(ch);
            }
        }

        if !current_line.is_empty() {
            lines.push(current_line);
        }

        lines
    }
}

impl Default for InputBuffer {
    fn default() -> Self {
        Self::new()
    }
}

pub struct InputArea {
    buffer: InputBuffer,
    mode: Mode,
    popup_active: bool,
}

impl InputArea {
    pub fn new() -> Self {
        Self {
            buffer: InputBuffer::new(),
            mode: Mode::Normal,
            popup_active: false,
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        let available_width = area.width.saturating_sub(4) as usize;
        let lines = self.buffer.get_wrapperd_lines(available_width);

        self.render_normal(f, area, &lines);
    }
    fn render_normal(&self, f: &mut Frame, area: Rect, lines: &[String]) {
        let text = lines.join("\n");
        let block = self.get_mode_block();

        let paragraph = match self.mode {
            Mode::Insert => Paragraph::new(format!(">{}", text))
                .style(Style::default().fg(Color::Gray))
                .block(block),
            Mode::Command => Paragraph::new(format!(":{}", text))
                .style(Style::default().fg(Color::Gray))
                .block(block),
            _ => Paragraph::new(text)
                .style(Style::default().fg(Color::Gray))
                .block(block),
        };

        f.render_widget(paragraph, area);
        self.render_cursor(f, area, lines);
    }

    fn render_cursor(&self, f: &mut Frame, area: Rect, lines: &[String]) {
        if !matches!(self.mode, Mode::Insert | Mode::Command) {
            return;
        }

        let available_width = area.width.saturating_sub(2) as usize;
        let (cursor_line, cursor_col) =
            self.calculate_cursor_from_lines(lines, self.buffer.cursor, available_width);

        let prefix_offset = match self.mode {
            Mode::Insert | Mode::Command => 1,
            _ => 0,
        };

        let cursor_x = area.x + cursor_col as u16 + 1 + prefix_offset;
        let cursor_y = area.y + cursor_line as u16 + 1;

        if cursor_x < area.x + area.width - 1 && cursor_y < area.y + area.height - 1 {
            f.set_cursor_position((cursor_x, cursor_y));
        }
    }

    fn calculate_cursor_from_lines(
        &self,
        lines: &[String],
        cursor_pos: usize,
        _width: usize,
    ) -> (usize, usize) {
        let mut char_count = 0;

        for (line_idx, line) in lines.iter().enumerate() {
            if char_count + line.len() >= cursor_pos {
                let col = cursor_pos - char_count;
                return (line_idx, col);
            }
            char_count += line.len() + 1;
        }

        (
            lines.len().saturating_sub(1),
            lines.last().map(|l| l.len()).unwrap_or(0),
        )
    }

    fn get_mode_block(&self) -> Block {
        match self.mode {
            Mode::Normal => Block::default()
                .borders(Borders::ALL)
                .title("Normal")
                .style(Style::default().fg(Color::DarkGray)),
            Mode::Insert => Block::default()
                .borders(Borders::ALL)
                .title("Insert")
                .style(Style::default().fg(Color::Blue)),
            Mode::Visual => Block::default()
                .borders(Borders::ALL)
                .title("Visual")
                .style(Style::default().fg(Color::Yellow)),
            Mode::Command => Block::default()
                .borders(Borders::ALL)
                .title("Command")
                .style(Style::default().fg(Color::Magenta)),
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if self.popup_active && key.code == KeyCode::Esc {
            self.popup_active = false;
            return;
        }

        match self.mode {
            Mode::Insert => match key.code {
                KeyCode::Char(c) => {
                    self.buffer.insert(c);
                }
                KeyCode::Backspace => {
                    self.buffer.delete();
                }
                KeyCode::Left => {
                    self.buffer.move_left();
                }
                KeyCode::Right => {
                    self.buffer.move_right();
                }
                KeyCode::Esc => {
                    self.set_mode(Mode::Normal);
                }
                _ => {}
            },
            Mode::Normal => match key.code {
                KeyCode::Char('i') => {
                    self.set_mode(Mode::Insert);
                }
                KeyCode::Char('v') => {
                    self.set_mode(Mode::Visual);
                }
                KeyCode::Char(':') => {
                    self.set_mode(Mode::Command);
                }
                _ => {}
            },
            Mode::Visual => match key.code {
                KeyCode::Char('w') => {
                    // TODO: Implement word selection
                }
                KeyCode::Right => {
                    // TODO: Extend selection
                }
                KeyCode::Esc => {
                    self.set_mode(Mode::Normal);
                }
                _ => {}
            },
            Mode::Command => match key.code {
                KeyCode::Char(c) => {
                    self.buffer.insert(c);
                }
                KeyCode::Backspace => {
                    self.buffer.delete();
                }
                KeyCode::Left => {
                    self.buffer.move_left();
                }
                KeyCode::Right => {
                    self.buffer.move_right();
                }
                KeyCode::Esc => {
                    self.set_mode(Mode::Normal);
                }
                _ => {}
            },
        }
    }

    pub fn get_text(&self) -> String {
        self.buffer.as_str()
    }

    pub fn set_text(&mut self, text: &str) {
        self.buffer = InputBuffer::from_str_with_cursor(text);
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.popup_active = false;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn wrap_text(&self) -> bool {
        self.buffer.wrap_text
    }

    pub fn toggle_wrapping(&mut self) {
        self.buffer.wrap_text = !self.buffer.wrap_text;
    }

    pub fn set_wrapping(&mut self, enabled: bool) {
        self.buffer.wrap_text = enabled;
    }

    pub fn auto_enable_wrapping(&mut self, threshold: usize) {
        if self.buffer.text.len() > threshold {
            self.buffer.toggle_wrapping();
        }
    }
}

impl Default for InputArea {
    fn default() -> Self {
        Self::new()
    }
}
