use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem},
};

pub struct ChatArea {
    messages: Vec<String>,
    ai_buffer: String,
}

impl ChatArea {
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
            ai_buffer: String::new(),
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        let mut items = Vec::new();
        for msg in &self.messages {
            items.push(ListItem::new(Line::from(Span::raw(msg))));
        }
        if !self.ai_buffer.is_empty() {
            items.push(ListItem::new(Line::from(Span::styled(
                &self.ai_buffer,
                Style::default().fg(Color::Gray),
            ))));
        }
        let list = List::new(items).block(Block::default().title("Chat").borders(Borders::ALL));
        f.render_widget(list, area);
    }

    pub fn push_message(&mut self, msg: String) {
        self.messages.push(msg);
    }

    pub fn set_ai_buffer(&mut self, text: String) {
        self.ai_buffer = text;
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.ai_buffer.clear();
    }
}

impl Default for ChatArea {
    fn default() -> Self {
        Self::new()
    }
}
