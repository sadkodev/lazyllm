use std::sync::Arc;
use tokio::sync::mpsc;
use lazyllm_core::ports::ChatPort;
use lazyllm_core::events::AppEvent;
use crate::components::chat::{ChatMessageType, ContentFormat};
use crate::icons::{ICON_INFO, TOOL_PREVIEW_MAX_LINES, TOOL_PREVIEW_TOP_LINES, TOOL_PREVIEW_BOTTOM_LINES};

pub struct CommandsController {
    port: Arc<dyn ChatPort>,
}

impl CommandsController {
    pub fn new(port: Arc<dyn ChatPort>) -> Self {
        Self { port }
    }

    /// Handle slash commands. Returns Some(AppEvent) if the command should continue
    /// processing (e.g. SendMessage), None if handled here completely.
    pub async fn handle_slash_command(
        &self,
        text: &str,
        sender: mpsc::Sender<AppEvent>,
        chat_area_messages: &mut Vec<(ChatMessageType, String, Option<ContentFormat>)>,
    ) -> Option<AppEvent> {
        // Navigation / UI commands
        if text == "/clear" || text == "/c" {
            return Some(AppEvent::ClearChat);
        }

        // /plan command: structured planning
        if let Some(goal) = text.strip_prefix("/plan ") {
            let goal = goal.to_string();
            if goal.trim().is_empty() {
                chat_area_messages.push((
                    ChatMessageType::System,
                    "Usage: /plan <goal> — Generate a structured execution plan.".to_string(),
                    None,
                ));
                return None;
            }
            let goal_msg = format!("Generate a structured execution plan for the following goal:\n\n{}", goal);
            let port = self.port.clone();
            tokio::spawn(async move {
                let _ = port.run_chat_request(&goal_msg, sender).await;
            });
            return None;
        }

        // /agent commands
        if text == "/agent list" {
            self.port.fetch_agents(sender.clone()).await;
            return None;
        }
        if let Some(agent_name) = text.strip_prefix("/agent ") {
            let agent_name = agent_name.trim().to_string();
            if agent_name == "reset" || agent_name == "default" {
                self.port.deactivate_agent().await;
                let _ = sender.send(AppEvent::AgentChanged(None)).await;
                chat_area_messages.push((
                    ChatMessageType::System,
                    "[AGENT] Reset to default orchestrator".to_string(),
                    None,
                ));
                return None;
            }
            if agent_name == "info" {
                let msg = if let Some(agent) = self.port.get_active_agent().await {
                    format!("[AGENT_INFO] Active: **{}** ({})\nTools: [{}]\nTimeout multiplier: {}x\nAuto-approve: {}",
                        agent.name, agent.description, agent.tools.join(", "),
                        agent.timeout_multiplier, agent.auto_approve)
                } else {
                    "[AGENT_INFO] No active agent (default orchestrator)".to_string()
                };
                let _ = sender.send(AppEvent::SendMessage(msg)).await;
                return None;
            }
            match self.port.activate_agent(&agent_name).await {
                Ok(agent) => {
                    chat_area_messages.push((
                        ChatMessageType::System,
                        format!("[AGENT] Activated: **{}** ({})\nTools: [{}]\nAuto-approve: {}",
                            agent.name, agent.description, agent.tools.join(", "), agent.auto_approve),
                        None,
                    ));
                    let _ = sender.send(AppEvent::AgentChanged(Some(agent.name.clone()))).await;
                }
                Err(e) => {
                    chat_area_messages.push((
                        ChatMessageType::System,
                        format!("[AGENT] Error: {}\nUse /agent list to see available agents", e),
                        None,
                    ));
                }
            }
            return None;
        }

        // /mcp command
        if text == "/mcp" {
            let items = self.port.mcp_servers_info().await;
            let _ = sender.send(AppEvent::OpenMcpList(items)).await;
            return None;
        }

        // /skill list command
        if text == "/skill list" || text == "/skills" {
            self.port.fetch_skills(sender.clone()).await;
            return None;
        }

        // /skill <name> command — show skill info
        if let Some(skill_name) = text.strip_prefix("/skill ") {
            let skill_name = skill_name.trim().to_string();
            if !skill_name.is_empty() {
                let _ = sender.send(AppEvent::SendMessage(format!(
                    "Load skill '{}' and apply it to the current task. Use the skill tool with skill=\"{}\".",
                    skill_name, skill_name
                ))).await;
                return None;
            }
        }

        // /profile command
        if text == "/profile" {
            chat_area_messages.push((
                ChatMessageType::System,
                "[Profile] Feature in development - workspace profiles coming soon".to_string(),
                None,
            ));
            return None;
        }

        // /model command — handled by tui.rs directly via apply_model_change, skip here
        if text.starts_with("/model ") {
            return Some(AppEvent::SendMessage(text.to_string()));
        }

        // Empty message
        if text.is_empty() {
            chat_area_messages.push((
                ChatMessageType::System,
                format!("{} Empty message — nothing to send", ICON_INFO),
                None,
            ));
            return None;
        }

        // Valid message — continue processing
        Some(AppEvent::SendMessage(text.to_string()))
    }

    /// Build tool preview display
    pub fn format_tool_preview(clean_text: &str, visual_indicator: &str) -> (String, String, Option<ContentFormat>) {
        let line_count = clean_text.lines().count();
        if line_count > TOOL_PREVIEW_MAX_LINES {
            let top: Vec<&str> = clean_text.lines().take(TOOL_PREVIEW_TOP_LINES).collect();
            let bottom: Vec<&str> = clean_text.lines().rev().take(TOOL_PREVIEW_BOTTOM_LINES)
                .collect::<Vec<_>>().into_iter().rev().collect();
            let hidden = line_count.saturating_sub(TOOL_PREVIEW_MAX_LINES);
            (
                visual_indicator.to_string(),
                format!("{}\n... [{} lines hidden] ...\n{}", top.join("\n"), hidden, bottom.join("\n")),
                Some(ContentFormat::Terminal),
            )
        } else {
            (
                visual_indicator.to_string(),
                clean_text.to_string(),
                Some(ContentFormat::Terminal),
            )
        }
    }
}
