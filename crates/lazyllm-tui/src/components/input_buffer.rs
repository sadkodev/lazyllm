#[derive(Debug, Clone)]
pub struct InputBuffer {
    text: Vec<char>,
    cursor: usize,
    selection_start: Option<usize>,
}

impl InputBuffer {
    pub fn new() -> Self {
        Self { text: Vec::new(), cursor: 0, selection_start: None }
    }
    pub fn from_str_with_cursor(s: &str) -> Self {
        let chars: Vec<char> = s.chars().collect();
        let len = chars.len();
        Self { text: chars, cursor: len, selection_start: None }
    }

    pub fn insert(&mut self, c: char) {
        let len = self.text.len();
        if self.cursor > len { self.cursor = len; }
        self.text.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() { self.insert(c); }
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

    pub fn move_left(&mut self) { if self.cursor > 0 { self.cursor -= 1; } }
    pub fn move_right(&mut self) { if self.cursor < self.text.len() { self.cursor += 1; } }

    pub fn move_word_forward(&mut self) {
        while self.cursor < self.text.len() && !self.text[self.cursor].is_alphanumeric() { self.cursor += 1; }
        while self.cursor < self.text.len() && self.text[self.cursor].is_alphanumeric() { self.cursor += 1; }
    }

    pub fn move_word_backward(&mut self) {
        if self.cursor == 0 { return; }
        self.cursor -= 1;
        while self.cursor > 0 && !self.text[self.cursor].is_alphanumeric() { self.cursor -= 1; }
        while self.cursor > 0 && self.text[self.cursor - 1].is_alphanumeric() { self.cursor -= 1; }
    }

    pub fn move_to_start(&mut self) { self.cursor = 0; }
    pub fn move_to_end(&mut self) { self.cursor = self.text.len(); }
    pub fn start_selection(&mut self) { self.selection_start = Some(self.cursor); }
    pub fn clear_selection(&mut self) { self.selection_start = None; }

    pub fn cursor(&self) -> usize { self.cursor }
    pub fn set_cursor(&mut self, pos: usize) { self.cursor = pos; }

    pub fn get_selection_range(&self) -> Option<(usize, usize)> {
        self.selection_start.map(|s| {
            let start = s.min(self.cursor);
            let end = s.max(self.cursor).min(self.text.len());
            (start, end)
        })
    }

    pub fn get_selected_text(&self) -> Option<String> {
        self.get_selection_range().map(|(s, e)| self.text[s..e].iter().collect())
    }

    pub fn as_str(&self) -> String { self.text.iter().collect() }
    pub fn clear(&mut self) { self.text.clear(); self.cursor = 0; self.selection_start = None; }

    pub fn replace_range(&mut self, start: usize, end: usize, new_text: &str) {
        let start = start.min(self.text.len());
        let end = end.min(self.text.len()).max(start);
        let new_chars: Vec<char> = new_text.chars().collect();
        let new_len = new_chars.len();
        self.text.splice(start..end, new_chars);
        self.cursor = start + new_len;
    }
}
