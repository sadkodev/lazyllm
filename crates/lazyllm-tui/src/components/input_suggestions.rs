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
    pub(crate) fn update_suggestions(&mut self) {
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

    pub(crate) fn apply_suggestion(&mut self) {
        self.apply_suggestion_internal(true);
    }

    pub(crate) fn apply_suggestion_internal(&mut self, clear_state: bool) {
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

}
