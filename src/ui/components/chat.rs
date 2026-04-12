use super::MarkdownRenderer;
use crate::domain::theme::Theme;
use crate::ui::icons::SPINNER_FRAMES;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState},
};
use regex::Regex;

use crate::domain::config::IconConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMessageType {
    User,
    AI,
    System,
}

pub struct ChatArea {
    messages: Vec<(ChatMessageType, String)>,
    ai_buffer: String,
    renderer: MarkdownRenderer,
    pub list_state: ListState,
    auto_scroll: bool,
    spinner_frame: usize,
    pub theme: Theme,
    pub icons: IconConfig,
    // --- CAMPOS DE NAVEGACIÓN ---
    pub search_query: Option<String>,
    pub cursor_y: Option<usize>,
    pub selection_start: Option<usize>,
    display_lines: Vec<String>, // Cache para copiar texto real
    match_indices: Vec<usize>,  // Índices de líneas que coinciden con la búsqueda
    current_match_idx: usize,
}

impl ChatArea {
    pub fn new(theme: Theme, icons: IconConfig) -> Self {
        let mut state = ListState::default();
        state.select(None);
        Self {
            messages: Vec::new(),
            ai_buffer: String::new(),
            renderer: MarkdownRenderer::new(),
            list_state: state,
            auto_scroll: true,
            spinner_frame: 0,
            theme,
            icons,
            search_query: None,
            cursor_y: None,
            selection_start: None,
            display_lines: Vec::new(),
            match_indices: Vec::new(),
            current_match_idx: 0,
        }
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let mut items = Vec::new();
        let width = area.width.saturating_sub(6);
        let emulator_bg = Color::Rgb(2, 4, 8); // #020408

        self.display_lines.clear(); // Limpiamos cache de copia

        // Background block for the whole chat area
        f.render_widget(
            Block::default().style(Style::default().bg(emulator_bg)),
            area,
        );

        let regex = self
            .search_query
            .as_ref()
            .and_then(|q| Regex::new(&format!("(?i){}", q)).ok());

        // Para evitar conflictos de préstamo, clonamos los datos necesarios temporalmente
        let messages = self.messages.clone();
        let ai_buffer = self.ai_buffer.clone();

        for (msg_type, content) in &messages {
            self.add_message_to_items(&mut items, msg_type, content, width, false, &regex);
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

        // Actualizar índices de coincidencias después de poblar display_lines
        self.update_match_indices(&regex);

        if self.auto_scroll && !items.is_empty() && self.cursor_y.is_none() {
            self.list_state.select(Some(items.len().saturating_sub(1)));
        }

        if let Some(cy) = self.cursor_y {
            self.list_state.select(Some(cy));
        }

        let mut list = List::new(items)
            .block(Block::default().borders(Borders::NONE))
            .highlight_style(Style::default().bg(emulator_bg));

        if self.cursor_y.is_some() {
            list = list.highlight_symbol(&self.icons.cursor);
        }

        f.render_stateful_widget(list, area, &mut self.list_state);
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
        // Al cambiar la query, saltamos a la primera coincidencia si existe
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
        let emulator_bg = Color::Rgb(2, 4, 8); // #020408
        let selection_bg = Color::Rgb(12, 17, 23); // #0c1117 - Color solicitado
        let cursor_bg = Color::Rgb(30, 35, 45); // Color de cursor simple

        let (icon, color, block_bg) = match msg_type {
            ChatMessageType::User => (&self.icons.user, Color::Cyan, emulator_bg),
            ChatMessageType::AI => (&self.icons.ai, Color::Green, emulator_bg),
            ChatMessageType::System => (&self.icons.system, Color::Yellow, emulator_bg),
        };

        // Header line
        let header_idx = items.len();
        let mut header_spans = vec![Span::styled(
            format!(" {} ", icon),
            Style::default()
                .fg(color)
                .bg(block_bg)
                .add_modifier(Modifier::BOLD),
        )];

        if is_streaming {
            let frame = SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()];
            header_spans.push(Span::styled(
                format!(" {} thinking...", frame),
                Style::default()
                    .fg(Color::Gray)
                    .bg(block_bg)
                    .add_modifier(Modifier::ITALIC),
            ));
        }

        // Apply selection style to header spans if needed
        let is_header_selected = self.is_line_selected(header_idx);
        if is_header_selected {
            for span in &mut header_spans {
                span.style = span.style.bg(selection_bg);
            }
        }

        items.push(ListItem::new(Line::from(header_spans)).style(Style::default().bg(block_bg)));
        self.display_lines.push(format!(
            "{} {}",
            icon,
            if is_streaming { "thinking..." } else { "" }
        ));

        // Message content
        let rendered_lines = self.renderer.parse_text(content, width);
        for line in rendered_lines {
            let item_idx = items.len();
            let is_selected = self.is_line_selected(item_idx);
            let is_cursor = Some(item_idx) == self.cursor_y;

            let mut final_spans = vec![Span::styled(
                "    ",
                Style::default().bg(if is_selected { selection_bg } else { block_bg }),
            )];
            let mut clean_text = String::new();
            let mut is_border_line = false;

            for span in &line.spans {
                let span_content = span.content.as_ref();

                // DETECCIÓN DE BORDES: Si la línea empieza con caracteres de caja, la marcamos para ignorar el texto
                if span_content.starts_with('╭') || span_content.starts_with('╰') {
                    is_border_line = true;
                }

                // FILTRADO DE CONTENIDO: Solo añadimos al clean_text si no es un decorador lateral
                if !is_border_line && span_content != "│ " && span_content != " │" {
                    clean_text.push_str(span_content);
                }

                let mut span_style = span.style;
                if is_selected {
                    span_style = span_style.bg(selection_bg);
                } else if is_cursor {
                    span_style = span_style.bg(cursor_bg);
                }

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
                                .bg(Color::Rgb(100, 100, 0))
                                .fg(Color::White)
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

            items.push(ListItem::new(Line::from(final_spans)));
            // Si es una línea de borde decorativo, guardamos un string vacío para no meter basura al clipboard
            self.display_lines.push(if is_border_line {
                String::new()
            } else {
                clean_text
            });
        }

        // Divider
        let divider_idx = items.len();
        let is_divider_selected = self.is_line_selected(divider_idx);
        let separator = format!("{:width$}", "", width = width as usize + 6);
        items.push(ListItem::new(Line::from(vec![Span::styled(
            separator,
            Style::default()
                .fg(Color::Rgb(30, 35, 45))
                .bg(if is_divider_selected {
                    selection_bg
                } else {
                    block_bg
                })
                .add_modifier(Modifier::DIM),
        )])));
        self.display_lines.push("---".to_string());

        items.push(ListItem::new(Line::from("")).style(Style::default().bg(emulator_bg)));
        self.display_lines.push("".to_string());
    }

    fn is_line_selected(&self, idx: usize) -> bool {
        if let (Some(start), Some(cy)) = (self.selection_start, self.cursor_y) {
            let range = if start <= cy { start..=cy } else { cy..=start };
            range.contains(&idx)
        } else {
            false
        }
    }

    pub fn get_selected_text(&self) -> String {
        if let (Some(start), Some(cy)) = (self.selection_start, self.cursor_y) {
            let range = if start <= cy { start..=cy } else { cy..=start };
            let mut result = Vec::new();
            for i in range {
                if let Some(line) = self.display_lines.get(i) {
                    result.push(line.clone());
                }
            }
            result.join("\n")
        } else if let Some(cy) = self.cursor_y {
            self.display_lines.get(cy).cloned().unwrap_or_default()
        } else {
            String::new()
        }
    }

    pub fn enter_visual_mode(&mut self) {
        if self.cursor_y.is_none() {
            self.cursor_y = Some(self.display_lines.len().saturating_sub(1));
            self.auto_scroll = false;
        }
    }

    pub fn exit_visual_mode(&mut self) {
        self.cursor_y = None;
        self.selection_start = None;
        self.auto_scroll = true;
    }

    pub fn move_cursor_up(&mut self) {
        if let Some(cy) = self.cursor_y {
            if cy > 0 {
                self.cursor_y = Some(cy - 1);
            }
        }
    }

    pub fn move_cursor_down(&mut self, total_items: usize) {
        if let Some(cy) = self.cursor_y {
            if cy + 1 < total_items {
                self.cursor_y = Some(cy + 1);
            }
        }
    }

    pub fn set_spinner_frame(&mut self, frame: usize) {
        self.spinner_frame = frame;
    }

    pub fn push_message(&mut self, msg_type: ChatMessageType, msg: String) {
        let clean_msg = msg.trim().to_string();
        self.messages.push((msg_type, clean_msg));
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.ai_buffer.clear();
        self.list_state.select(None);
    }

    pub fn append_to_ai_buffer(&mut self, text: &str) {
        self.ai_buffer.push_str(text);
    }

    pub fn clear_ai_buffer(&mut self) {
        self.ai_buffer.clear();
    }

    pub fn ai_buffer_content(&self) -> String {
        self.ai_buffer.clone()
    }

    pub fn scroll_up(&mut self) {
        self.auto_scroll = false;
        let i = match self.list_state.selected() {
            Some(i) => {
                if i == 0 {
                    0
                } else {
                    i - 1
                }
            }
            None => 0,
        };
        self.list_state.select(Some(i));
    }

    pub fn scroll_down(&mut self) {
        let i = match self.list_state.selected() {
            Some(i) => i + 1,
            None => 0,
        };
        self.list_state.select(Some(i));
    }

    pub fn enable_auto_scroll(&mut self) {
        self.auto_scroll = true;
    }
}
