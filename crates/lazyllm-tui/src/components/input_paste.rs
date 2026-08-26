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
use super::input::{InputArea, PasteMarker};

impl InputArea {
    pub(crate) fn scroll_to_cursor(&mut self) {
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

    pub(crate) fn paste_from_clipboard(&mut self) {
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

    pub(crate) fn is_inside_marker(&self, pos: usize) -> bool {
        self.paste_markers.iter().any(|m| pos > m.start && pos < m.end)
    }

    pub(crate) fn is_at_marker_boundary(&self, pos: usize, side: &str) -> Option<usize> {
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

    pub(crate) fn marker_at_pos(&self, pos: usize) -> Option<&PasteMarker> {
        self.paste_markers.iter().find(|m| pos >= m.start && pos < m.end)
    }

    pub(crate) fn shift_marker_positions(&mut self, pos: usize, delta: isize) {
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

    pub(crate) fn update_marker_positions_after_edit(&mut self) {
        self.paste_markers.retain(|m| m.start < m.end && m.end <= self.buffer.as_str().len());
    }

}
