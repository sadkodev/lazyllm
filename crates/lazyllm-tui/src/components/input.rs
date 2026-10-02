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
use lazyllm_core::theme::Theme;
use lazyllm_app::context::analyzer::ContextAnalyzer;
use crate::event::AppEvent;
use crate::clipboard::{clipboard_copy, clipboard_paste};
use crate::components::input_buffer::InputBuffer;


pub struct InputArea {
    pub(crate) buffer: InputBuffer,
    pub(crate) mode: TuiMode,
    pub(crate) suggestions: Vec<Suggestion>,
    pub(crate) selected_suggestion: usize,
    pub(crate) root_path: PathBuf,
    pub available_models: Vec<String>,
    pub(crate) agent_mode: AgentMode,
    pub shortcut_engine: ShortcutEngine,
    pub theme: Theme,
    pub icons: lazyllm_core::config::IconConfig,
    pub commands_config: CommandsConfig,
    pub search_buffer: Option<String>,
    pub(crate) current_file_query: String,
    pub(crate) scroll_offset: usize,
    pub(crate) available_width: u16,
    pub(crate) available_height: u16,
    pub(crate) content_lines: usize,
    pub(crate) desired_col: Option<u16>,
    pub(crate) paste_markers: Vec<PasteMarker>,
    /// Set when entering visual mode via V (line-wise); consumed on first key.
    pub(crate) visual_linewise_pending: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct PasteMarker {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) badge_text: String,
    pub(crate) content: String,
    pub(crate) color: Color,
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
            visual_linewise_pending: false,
        }
    }

    pub fn desired_height(&self) -> u16 {
        (self.content_lines as u16).saturating_add(1).clamp(3, 10)
    }

    pub(crate) fn prefix_str(&self) -> String {
        match self.mode {
            TuiMode::Insert => format!(" {} ", self.icons.prompt),
            TuiMode::Command => format!(" {} ", self.icons.command),
            TuiMode::Visual => format!(" {} ", self.icons.visual),
            _ => "  ".to_string(),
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
