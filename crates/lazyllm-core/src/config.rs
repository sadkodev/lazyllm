use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::model::ModelProvider;
use crate::icons::{
    ICON_AGENT, ICON_AI, ICON_COMMAND, ICON_CURSOR, ICON_CTX, ICON_TERMINAL, ICON_TOOL_ACTION, ICON_MCP, ICON_MODEL, ICON_MODULE_GIT,
    ICON_NVIM, ICON_PROMPT, ICON_READY, ICON_SESSION, ICON_SKILL, ICON_SYSTEM, ICON_THINKING, ICON_USER, ICON_VISUAL,
    ICON_LIST_BULLET, ICON_PWD, ICON_ERROR,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum ShortcutMode {
    Normal,
    Insert,
    Visual,
    Command,
}

// TuiMode → ShortcutMode conversion moved to lazyllm-tui

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExperimentalConfig {
    #[serde(default)]
    pub multi_agent: bool,
    #[serde(default)]
    pub auto_plan: bool,
    #[serde(default = "default_true")]
    pub nvim_integration: bool,
}

fn default_true() -> bool { true }

impl Default for ExperimentalConfig {
    fn default() -> Self {
        Self {
            multi_agent: false,
            auto_plan: false,
            nvim_integration: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GlobalConfig {
    pub providers: HashMap<String, ProviderConfig>,
    pub default_provider: String,
    pub ui: UiConfig,
    pub chat: ChatConfig,
    #[serde(default)]
    pub background: BackgroundConfig,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    pub session: SessionConfig,
    #[serde(default)]
    pub commands: CommandsConfig,
    #[serde(default)]
    pub models: ModelOverridesConfig,
    #[serde(default)]
    pub experimental: ExperimentalConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelConfig {
    pub name: String,
    pub provider: ModelProvider,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CommandCategory {
    Slash,
    Dollar,
    At,
    Hash,
}

impl CommandCategory {
    #[must_use]
    pub fn to_trigger_prefix(&self) -> char {
        match self {
            CommandCategory::Slash => '/',
            CommandCategory::Dollar => '$',
            CommandCategory::At => '@',
            CommandCategory::Hash => '#',
        }
    }

    #[must_use]
    pub fn from_trigger_prefix(c: char) -> Option<Self> {
        match c {
            '/' => Some(CommandCategory::Slash),
            '$' => Some(CommandCategory::Dollar),
            '@' => Some(CommandCategory::At),
            '#' => Some(CommandCategory::Hash),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommandDefinition {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    pub category: CommandCategory,
    #[serde(default)]
    pub is_ai_agent: bool,
    #[serde(default)]
    pub prompt_template: Option<String>,
    #[serde(default)]
    pub requires_context: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommandsConfig {
    #[serde(default = "default_slash_commands")]
    pub slash_commands: Vec<CommandDefinition>,
    #[serde(default = "default_dollar_commands")]
    pub dollar_commands: Vec<CommandDefinition>,
}

fn default_slash_commands() -> Vec<CommandDefinition> {
    vec![
        CommandDefinition {
            name: "clear".into(),
            aliases: vec!["c".into()],
            description: Some("Clear the current chat".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "model".into(),
            aliases: vec![],
            description: Some("Open model picker or switch model".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "session".into(),
            aliases: vec![],
            description: Some("Open session picker".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "exit".into(),
            aliases: vec!["quit".into(), "q".into()],
            description: Some("Quit the application".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "help".into(),
            aliases: vec!["commands".into(), "h".into()],
            description: Some("Show help screen".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "explain".into(),
            aliases: vec![],
            description: Some("Analyze and explain code".into()),
            category: CommandCategory::Slash,
            is_ai_agent: true,
            prompt_template: Some("Explain the following code or text concisely:\n\n```\n{context}\n```".into()),
            requires_context: true,
        },
        CommandDefinition {
            name: "review".into(),
            aliases: vec![],
            description: Some("Review code for bugs".into()),
            category: CommandCategory::Slash,
            is_ai_agent: true,
            prompt_template: Some("Review this code for bugs, performance issues or improvements:\n\n```\n{context}\n```".into()),
            requires_context: true,
        },
        CommandDefinition {
            name: "mcp".into(),
            aliases: vec![],
            description: Some("Browse MCP servers and tools".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "agent".into(),
            aliases: vec![],
            description: Some("Manage agents (list, set, info)".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "plan".into(),
            aliases: vec![],
            description: Some("Generate a structured execution plan".into()),
            category: CommandCategory::Slash,
            is_ai_agent: true,
            prompt_template: None,
            requires_context: true,
        },
        CommandDefinition {
            name: "watch".into(),
            aliases: vec![],
            description: Some("Start file watcher mode".into()),
            category: CommandCategory::Slash,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
    ]
}

fn default_dollar_commands() -> Vec<CommandDefinition> {
    vec![
        CommandDefinition {
            name: "lsp".into(),
            aliases: vec![],
            description: Some("Query LSP diagnostics and references".into()),
            category: CommandCategory::Dollar,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "git".into(),
            aliases: vec![],
            description: Some("Show git status, diff, and branch info".into()),
            category: CommandCategory::Dollar,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
        CommandDefinition {
            name: "dbg".into(),
            aliases: vec![],
            description: Some("Debug and inspect tool outputs".into()),
            category: CommandCategory::Dollar,
            is_ai_agent: false,
            prompt_template: None,
            requires_context: false,
        },
    ]
}

impl Default for CommandsConfig {
    fn default() -> Self {
        Self {
            slash_commands: default_slash_commands(),
            dollar_commands: default_dollar_commands(),
        }
    }
}

impl CommandsConfig {
    pub fn find_command(&self, name: &str, trigger: char) -> Option<CommandDefinition> {
        let (user_commands, builtin) = match trigger {
            '/' => (&self.slash_commands, default_slash_commands()),
            '$' => (&self.dollar_commands, default_dollar_commands()),
            _ => return None,
        };
        let name_lower = name.to_lowercase();
        tracing::debug!("find_command: looking for '{}' trigger='{}' user_count={} builtin_count={}",
            name, trigger, user_commands.len(), builtin.len());
        let result = user_commands.iter()
            .chain(builtin.iter())
            .find(|c| {
                c.name.to_lowercase() == name_lower
                    || c.aliases.iter().any(|a| a.to_lowercase() == name_lower)
            })
            .cloned();
        tracing::debug!("find_command: result={:?}", result.as_ref().map(|c| &c.name));
        result
    }

    #[must_use]
    pub fn matching_commands(&self, query: &str, trigger: char) -> Vec<CommandDefinition> {
        let (user_commands, builtin) = match trigger {
            '/' => (&self.slash_commands, default_slash_commands()),
            '$' => (&self.dollar_commands, default_dollar_commands()),
            '@' => (&self.slash_commands, vec![]),  // @ can trigger slash-like commands too
            _ => return vec![],
        };
        let query_lower = query.to_lowercase();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut results: Vec<CommandDefinition> = Vec::new();
        // User commands first (take priority), then merge missing builtins
        for cmd in user_commands.iter().chain(builtin.iter()) {
            let matches = cmd.name.to_lowercase().starts_with(&query_lower)
                || cmd.aliases.iter().any(|a| a.to_lowercase().starts_with(&query_lower));
            if matches && seen.insert(cmd.name.clone()) {
                results.push(cmd.clone());
            }
        }
        results
    }
}


#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[derive(Default)]
pub struct ShortcutConfig {
    #[serde(default = "NormalModeShortcuts::default_wrapped")]
    pub normal: NormalModeShortcuts,
    #[serde(default = "InsertModeShortcuts::default_wrapped")]
    pub insert: InsertModeShortcuts,
    #[serde(default = "VisualModeShortcuts::default_wrapped")]
    pub visual: VisualModeShortcuts,
    #[serde(default = "CommandModeShortcuts::default_wrapped")]
    pub command: CommandModeShortcuts,
}


impl ShortcutConfig {
    #[must_use]
    pub fn get_binding(&self, mode: ShortcutMode, action: &crate::shortcut::ShortcutAction) -> Option<String> {
        use crate::shortcut::ShortcutAction;
        match mode {
            ShortcutMode::Normal => match action {
                ShortcutAction::Quit => Some(self.normal.quit.clone()),
                ShortcutAction::EnterInsert => Some(self.normal.enter_insert.clone()),
                ShortcutAction::EnterVisual => Some(self.normal.enter_visual.clone()),
                ShortcutAction::EnterVisualLinewise => Some(self.normal.enter_visual_linewise.clone()),
                ShortcutAction::EnterCommand => Some(self.normal.enter_command.clone()),
                ShortcutAction::ShowHelp => Some(self.normal.show_help.clone()),
                ShortcutAction::ClearChat => Some(self.normal.clear_chat.clone()),
                ShortcutAction::OpenModelPicker => Some(self.normal.open_model_picker.clone()),
                ShortcutAction::OpenSessions => Some(self.normal.open_sessions.clone()),
                ShortcutAction::OpenShortcutEditor => Some(self.normal.open_shortcut_editor.clone()),
                ShortcutAction::NextAgentMode => Some(self.normal.next_agent_mode.clone()),
                _ => None,
            },
            ShortcutMode::Insert => match action {
                ShortcutAction::SendMessage => Some(self.insert.send_message.clone()),
                ShortcutAction::NewLine => Some(self.insert.new_line.clone()),
                ShortcutAction::EnterNormal => Some(self.insert.enter_normal.clone()),
                ShortcutAction::OpenModelPicker => Some(self.insert.open_model_picker.clone()),
                _ => None,
            },
            ShortcutMode::Visual => match action {
                ShortcutAction::EnterNormal => Some(self.visual.enter_normal.clone()),
                ShortcutAction::OpenSearch => Some(self.visual.open_search.clone()),
                ShortcutAction::OpenActionMenu => Some(self.visual.open_action_menu.clone()),
                ShortcutAction::CursorUp => Some(self.visual.cursor_up.clone()),
                ShortcutAction::CursorDown => Some(self.visual.cursor_down.clone()),
                ShortcutAction::CursorLeft => Some(self.visual.cursor_left.clone()),
                ShortcutAction::CursorRight => Some(self.visual.cursor_right.clone()),
                ShortcutAction::WordForward => Some(self.visual.word_forward.clone()),
                ShortcutAction::WordBackward => Some(self.visual.word_backward.clone()),
                ShortcutAction::LineStart => Some(self.visual.line_start.clone()),
                ShortcutAction::LineEnd => Some(self.visual.line_end.clone()),
                ShortcutAction::ToggleLinewise => Some(self.visual.toggle_linewise.clone()),
                ShortcutAction::StartSelection => Some(self.visual.start_selection.clone()),
                ShortcutAction::CopySelection => Some(self.visual.copy_selection.clone()),
                ShortcutAction::JumpNextMatch => Some(self.visual.jump_next_match.clone()),
                ShortcutAction::JumpPrevMatch => Some(self.visual.jump_prev_match.clone()),
                _ => None,
            },
            ShortcutMode::Command => match action {
                ShortcutAction::SendMessage => Some(self.command.execute.clone()),
                ShortcutAction::EnterNormal => Some(self.command.enter_normal.clone()),
                _ => None,
            },
        }
    }

    pub fn set_binding(&mut self, mode: ShortcutMode, action: &crate::shortcut::ShortcutAction, binding: String) -> bool {
        use crate::shortcut::ShortcutAction;
        match mode {
            ShortcutMode::Normal => match action {
                ShortcutAction::Quit => { self.normal.quit = binding; true },
                ShortcutAction::EnterInsert => { self.normal.enter_insert = binding; true },
                ShortcutAction::EnterVisual => { self.normal.enter_visual = binding; true },
                ShortcutAction::EnterVisualLinewise => { self.normal.enter_visual_linewise = binding; true },
                ShortcutAction::EnterCommand => { self.normal.enter_command = binding; true },
                ShortcutAction::ShowHelp => { self.normal.show_help = binding; true },
                ShortcutAction::ClearChat => { self.normal.clear_chat = binding; true },
                ShortcutAction::OpenModelPicker => { self.normal.open_model_picker = binding; true },
                ShortcutAction::OpenSessions => { self.normal.open_sessions = binding; true },
                ShortcutAction::OpenShortcutEditor => { self.normal.open_shortcut_editor = binding; true },
                ShortcutAction::NextAgentMode => { self.normal.next_agent_mode = binding; true },
                _ => false,
            },
            ShortcutMode::Insert => match action {
                ShortcutAction::SendMessage => { self.insert.send_message = binding; true },
                ShortcutAction::NewLine => { self.insert.new_line = binding; true },
                ShortcutAction::EnterNormal => { self.insert.enter_normal = binding; true },
                ShortcutAction::OpenModelPicker => { self.insert.open_model_picker = binding; true },
                _ => false,
            },
            ShortcutMode::Visual => match action {
                ShortcutAction::EnterNormal => { self.visual.enter_normal = binding; true },
                ShortcutAction::OpenSearch => { self.visual.open_search = binding; true },
                ShortcutAction::OpenActionMenu => { self.visual.open_action_menu = binding; true },
                ShortcutAction::CursorUp => { self.visual.cursor_up = binding; true },
                ShortcutAction::CursorDown => { self.visual.cursor_down = binding; true },
                ShortcutAction::CursorLeft => { self.visual.cursor_left = binding; true },
                ShortcutAction::CursorRight => { self.visual.cursor_right = binding; true },
                ShortcutAction::WordForward => { self.visual.word_forward = binding; true },
                ShortcutAction::WordBackward => { self.visual.word_backward = binding; true },
                ShortcutAction::LineStart => { self.visual.line_start = binding; true },
                ShortcutAction::LineEnd => { self.visual.line_end = binding; true },
                ShortcutAction::ToggleLinewise => { self.visual.toggle_linewise = binding; true },
                ShortcutAction::StartSelection => { self.visual.start_selection = binding; true },
                ShortcutAction::CopySelection => { self.visual.copy_selection = binding; true },
                ShortcutAction::JumpNextMatch => { self.visual.jump_next_match = binding; true },
                ShortcutAction::JumpPrevMatch => { self.visual.jump_prev_match = binding; true },
                _ => false,
            },
            ShortcutMode::Command => match action {
                ShortcutAction::SendMessage => { self.command.execute = binding; true },
                ShortcutAction::EnterNormal => { self.command.enter_normal = binding; true },
                _ => false,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NormalModeShortcuts {
    #[serde(default = "default_q")]
    pub quit: String,
    #[serde(default = "default_i")]
    pub enter_insert: String,
    #[serde(default = "default_v")]
    pub enter_visual: String,
    #[serde(default = "default_shift_v")]
    pub enter_visual_linewise: String,
    #[serde(default = "default_colon")]
    pub enter_command: String,
    #[serde(default = "default_h")]
    pub show_help: String,
    #[serde(default = "default_ctrl_l")]
    pub clear_chat: String,
    #[serde(default = "default_shift_enter")]
    pub open_model_picker: String,
    #[serde(default = "default_ctrl_s")]
    pub open_sessions: String,
    #[serde(default = "default_ctrl_k")]
    pub open_shortcut_editor: String,
    #[serde(default = "default_tab")]
    pub next_agent_mode: String,
}

fn default_q() -> String { "q".to_string() }
fn default_i() -> String { "i".to_string() }
fn default_v() -> String { "v".to_string() }
fn default_shift_v() -> String { "V".to_string() }

fn default_colon() -> String { ":".to_string() }
fn default_h() -> String { "h".to_string() }
fn default_ctrl_l() -> String { "Ctrl+l".to_string() }
fn default_shift_enter() -> String { "Shift+Enter".to_string() }
fn default_ctrl_s() -> String { "Ctrl+s".to_string() }
fn default_ctrl_k() -> String { "Ctrl+k".to_string() }
fn default_tab() -> String { "Tab".to_string() }

impl NormalModeShortcuts {
    fn default_wrapped() -> Self { Self::default() }
}

impl Default for NormalModeShortcuts {
    fn default() -> Self {
        Self {
            quit: default_q(),
            enter_insert: default_i(),
            enter_visual: default_v(),
            enter_visual_linewise: default_shift_v(),
            enter_command: default_colon(),
            show_help: default_h(),
            clear_chat: default_ctrl_l(),
            open_model_picker: default_shift_enter(),
            open_sessions: default_ctrl_s(),
            open_shortcut_editor: default_ctrl_k(),
            next_agent_mode: default_tab(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InsertModeShortcuts {
    #[serde(default = "default_enter")]
    pub send_message: String,
    #[serde(default = "default_alt_enter")]
    pub new_line: String,
    #[serde(default = "default_esc")]
    pub enter_normal: String,
    #[serde(default = "default_shift_enter")]
    pub open_model_picker: String,
}

fn default_enter() -> String { "Enter".to_string() }
fn default_alt_enter() -> String { "Alt+Enter".to_string() }
fn default_esc() -> String { "Esc".to_string() }

impl InsertModeShortcuts {
    fn default_wrapped() -> Self { Self::default() }
}

impl Default for InsertModeShortcuts {
    fn default() -> Self {
        Self {
            send_message: default_enter(),
            new_line: default_alt_enter(),
            enter_normal: default_esc(),
            open_model_picker: default_shift_enter(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VisualModeShortcuts {
    #[serde(default = "default_esc")]
    pub enter_normal: String,
    #[serde(default = "default_slash")]
    pub open_search: String,
    #[serde(default = "default_a")]
    pub open_action_menu: String,
    #[serde(default = "default_k")]
    pub cursor_up: String,
    #[serde(default = "default_j")]
    pub cursor_down: String,
    #[serde(default = "default_h")]
    pub cursor_left: String,
    #[serde(default = "default_l")]
    pub cursor_right: String,
    #[serde(default = "default_w")]
    pub word_forward: String,
    #[serde(default = "default_b")]
    pub word_backward: String,
    #[serde(default = "default_zero")]
    pub line_start: String,
    #[serde(default = "default_dollar")]
    pub line_end: String,
    #[serde(default = "default_vis_shift_v")]
    pub toggle_linewise: String,
    #[serde(default = "default_vis_v")]
    pub start_selection: String,
    #[serde(default = "default_vis_y")]
    pub copy_selection: String,
    #[serde(default = "default_n")]
    pub jump_next_match: String,
    #[serde(default = "default_shift_n")]
    pub jump_prev_match: String,
}

fn default_slash() -> String { "/".to_string() }
fn default_k() -> String { "k".to_string() }
fn default_j() -> String { "j".to_string() }
fn default_l() -> String { "l".to_string() }
fn default_w() -> String { "w".to_string() }
fn default_b() -> String { "b".to_string() }
fn default_zero() -> String { "0".to_string() }
fn default_dollar() -> String { "$".to_string() }
fn default_vis_shift_v() -> String { "V".to_string() }

#[allow(dead_code)]
fn default_y() -> String { "y".to_string() }
fn default_n() -> String { "n".to_string() }
fn default_vis_y() -> String { "y".to_string() }
fn default_shift_n() -> String { "N".to_string() }
fn default_vis_v() -> String { "v".to_string() }
fn default_a() -> String { "a".to_string() }

impl VisualModeShortcuts {
    fn default_wrapped() -> Self { Self::default() }
}

impl Default for VisualModeShortcuts {
    fn default() -> Self {
        Self {
            enter_normal: default_esc(),
            open_search: default_slash(),
            open_action_menu: default_a(),
            cursor_up: default_k(),
            cursor_down: default_j(),
            cursor_left: default_h(),
            cursor_right: default_l(),
            word_forward: default_w(),
            word_backward: default_b(),
            line_start: default_zero(),
            line_end: default_dollar(),
            toggle_linewise: default_vis_shift_v(),
            start_selection: default_vis_v(),
            copy_selection: default_vis_y(),
            jump_next_match: default_n(),
            jump_prev_match: default_shift_n(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommandModeShortcuts {
    #[serde(default = "default_enter")]
    pub execute: String,
    #[serde(default = "default_esc")]
    pub enter_normal: String,
}

impl CommandModeShortcuts {
    fn default_wrapped() -> Self {
        Self::default()
    }
}

impl Default for CommandModeShortcuts {
    fn default() -> Self {
        Self {
            execute: default_enter(),
            enter_normal: default_esc(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ModelOverride {
    pub auto_think: Option<bool>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ModelOverridesConfig {
    pub overrides: HashMap<String, ModelOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SessionStorageType {
    #[serde(rename = "sqlite")]
    Sqlite,
    #[serde(rename = "postgres")]
    Postgres,
}

/// Context window limit strategy: Auto (use model's maximum) or Fixed (user-defined cap).
#[derive(Debug, Clone, PartialEq)]
#[derive(Default)]
pub enum ContextLimit {
    /// Use the model's advertised maximum context length.
    #[default]
    Auto,
    /// User-defined hard cap in tokens.
    Fixed(usize),
}


impl ContextLimit {
    /// Resolve to an actual token count given the provider's claim.
    #[must_use]
    pub fn resolve(&self, provider_claim: usize) -> usize {
        match self {
            ContextLimit::Auto => provider_claim,
            ContextLimit::Fixed(cap) => provider_claim.min(*cap),
        }
    }
}

impl serde::Serialize for ContextLimit {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            ContextLimit::Auto => serializer.serialize_str("auto"),
            ContextLimit::Fixed(v) => serializer.serialize_u64(*v as u64),
        }
    }
}

impl<'de> serde::Deserialize<'de> for ContextLimit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ContextLimitVisitor;
        impl serde::de::Visitor<'_> for ContextLimitVisitor {
            type Value = ContextLimit;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("\"auto\" or a positive integer")
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                if value == "auto" {
                    Ok(ContextLimit::Auto)
                } else {
                    Err(serde::de::Error::invalid_value(
                        serde::de::Unexpected::Str(value),
                        &self,
                    ))
                }
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(ContextLimit::Fixed(value as usize))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                if value >= 0 {
                    Ok(ContextLimit::Fixed(value as usize))
                } else {
                    Err(serde::de::Error::invalid_value(
                        serde::de::Unexpected::Signed(value),
                        &self,
                    ))
                }
            }
        }
        deserializer.deserialize_any(ContextLimitVisitor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionConfig {
    pub storage_type: SessionStorageType,
    pub sqlite_path: Option<String>,
    pub postgres_url: Option<String>,
    pub max_context_tokens: ContextLimit,
    pub auto_compact_threshold: f32,
    pub token_strategy: String,
    pub auto_compact: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            storage_type: SessionStorageType::Sqlite,
            sqlite_path: None,
            postgres_url: None,
            max_context_tokens: ContextLimit::Auto,
            auto_compact_threshold: 0.7,
            token_strategy: "summarize".to_string(),
            auto_compact: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderConfig {
    pub provider_type: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_model: String,
    pub models: Vec<String>,
    pub timeout: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiConfig {
    pub theme: String,
    pub vim_mode: bool,
    pub show_line_numbers: bool,
    pub max_history_display: usize,
    pub linebar: LinebarConfig,
    pub icons: IconConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IconConfig {
    pub user: String,
    pub ai: String,
    pub system: String,
    pub thinking: String,
    pub ready: String,
    pub visual: String,
    pub prompt: String,
    pub command: String,
    pub cursor: String,
    pub agent: String,
    pub skill: String,
    pub mcp: String,
    pub model: String,
    pub git: String,
    pub nvim: String,
    pub ctx: String,
    pub pwd: String,
    pub session: String,
    pub error: String,
    pub list_bullet: String,
    pub terminal: String,
    pub tool_action: String,
}

impl Default for IconConfig {
    fn default() -> Self {
        Self {
            user: ICON_USER.to_string(),
            ai: ICON_AI.to_string(),
            system: ICON_SYSTEM.to_string(),
            thinking: ICON_THINKING.to_string(),
            ready: ICON_READY.to_string(),
            visual: ICON_VISUAL.to_string(),
            prompt: ICON_PROMPT.to_string(),
            command: ICON_COMMAND.to_string(),
            cursor: ICON_CURSOR.to_string(),
            agent: ICON_AGENT.to_string(),
            skill: ICON_SKILL.to_string(),
            mcp: ICON_MCP.to_string(),
            model: ICON_MODEL.to_string(),
            git: ICON_MODULE_GIT.to_string(),
            nvim: ICON_NVIM.to_string(),
            ctx: ICON_CTX.to_string(),
            pwd: ICON_PWD.to_string(),
            session: ICON_SESSION.to_string(),
            error: ICON_ERROR.to_string(),
            list_bullet: ICON_LIST_BULLET.to_string(),
            terminal: ICON_TERMINAL.to_string(),
            tool_action: ICON_TOOL_ACTION.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LinebarConfig {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

impl Default for LinebarConfig {
    fn default() -> Self {
        Self {
            left: vec!["mode".into(), "pwd".into(), "git".into()],
            center: vec!["hints".into()],
            right: vec!["tokens".into(), "session".into()],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BackgroundConfig {
    pub provider: String,
    pub model: String,
    pub rag_index: bool,
    pub rag_retrieve: bool,
    pub checkpoint_interval: usize,
    pub profile_update: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatConfig {
    pub max_tokens: u32,
    pub temperature: f32,
    pub system_prompt: Option<String>,
    pub auto_save: bool,
}

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Configuration file not found")]
    NotFound,
    #[error("Failed to parse configuration: {0}")]
    Parse(String),
    #[error("Failed to serialize configuration: {0}")]
    Serialize(String),
    #[error("IO error: {0}")]
    Io(String),
    #[error("Invalid configuration: {0}")]
    Validation(String),
    #[error("Provider '{0}' not found")]
    ProviderNotFound(String),
}

impl Default for GlobalConfig {
    fn default() -> Self {
        let mut providers = HashMap::new();
        providers.insert(
            "ollama".to_string(),
            ProviderConfig {
                provider_type: "ollama".to_string(),
                base_url: "http://localhost:11434".to_string(),
                api_key: None,
                default_model: "qwen3:4b".to_string(),
                models: vec!["qwen3:4b".to_string(), "codellama".to_string()],
                timeout: 300,
            },
        );
        Self {
            providers,
            default_provider: "ollama".to_string(),
            ui: UiConfig {
                theme: "piponight".to_string(),
                vim_mode: true,
                show_line_numbers: true,
                max_history_display: 100,
                linebar: LinebarConfig::default(),
                icons: IconConfig::default(),
            },
            chat: ChatConfig {
                max_tokens: 2048,
                temperature: 0.7,
                system_prompt: None,
                auto_save: true,
            },
            background: BackgroundConfig::default(),
            shortcuts: ShortcutConfig::default(),
            session: SessionConfig::default(),
            commands: CommandsConfig::default(),
            models: ModelOverridesConfig::default(),
            experimental: ExperimentalConfig::default(),
        }
    }
}

impl GlobalConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.providers.contains_key(&self.default_provider) {
            return Err(ConfigError::ProviderNotFound(self.default_provider.clone()));
        }
        Ok(())
    }
    pub fn get_provider(&self, name: &str) -> Result<&ProviderConfig, ConfigError> {
        self.providers
            .get(name)
            .ok_or_else(|| ConfigError::ProviderNotFound(name.to_string()))
    }
    pub fn get_default_provider(&self) -> Result<&ProviderConfig, ConfigError> {
        self.get_provider(&self.default_provider)
    }
}
