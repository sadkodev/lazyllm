use lazyllm_core::message::{MessageRole, PrefixedMessage};
use crate::components::chat::ChatMessageType;
use crate::icons::{ICON_PLAN, ICON_SUCCESS, ICON_WARNING, ICON_APPROVED};

pub struct ParsedMessage {
    pub role: MessageRole,
    pub display_type: ChatMessageType,
    pub clean_text: String,
    pub should_trigger_llm: bool,
    pub visual_indicator: Option<String>,
    pub is_repetition: bool,
}

pub struct MessageProcessor;

impl MessageProcessor {
    pub fn parse(text: &str) -> ParsedMessage {
        let msg = PrefixedMessage::parse(text);
        match &msg {
            PrefixedMessage::Plan(stripped) => ParsedMessage {
                role: MessageRole::System,
                display_type: ChatMessageType::System,
                clean_text: stripped.clone(),
                should_trigger_llm: false,
                visual_indicator: Some(format!("{} Plan", ICON_PLAN)),
                is_repetition: false,
            },
            PrefixedMessage::ToolOutput(stripped) => ParsedMessage {
                role: MessageRole::Tool,
                display_type: ChatMessageType::System,
                clean_text: stripped.clone(),
                should_trigger_llm: true,
                visual_indicator: {
                    let tool_name = stripped.split(':').next().unwrap_or("tool");
                    Some(format!("{} {}", ICON_SUCCESS, tool_name))
                },
                is_repetition: false,
            },
            PrefixedMessage::ToolError(stripped) => ParsedMessage {
                role: MessageRole::Tool,
                display_type: ChatMessageType::System,
                clean_text: stripped.clone(),
                should_trigger_llm: false,
                visual_indicator: {
                    let error_summary = stripped.lines().next().unwrap_or("Tool Error");
                    Some(format!("{} {}", ICON_WARNING, error_summary))
                },
                is_repetition: false,
            },
            PrefixedMessage::UserApprovedStdout(stripped) => ParsedMessage {
                role: MessageRole::Tool,
                display_type: ChatMessageType::System,
                clean_text: stripped.clone(),
                should_trigger_llm: true,
                visual_indicator: Some(format!("{} Approved output", ICON_APPROVED)),
                is_repetition: false,
            },
            PrefixedMessage::Normal(_) => ParsedMessage {
                role: MessageRole::User,
                display_type: ChatMessageType::User,
                clean_text: text.to_string(),
                should_trigger_llm: true,
                visual_indicator: None,
                is_repetition: false,
            },
        }
    }
}
