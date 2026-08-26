use std::io;

use crossterm::event;
use lazyllm_app::security::system_info::SystemInfo;
use crate::components::chat::ChatMessageType;
use crate::components::header::CallStatus;
use crate::components::thinking_bar::ModelState;
use crate::tui::Tui;

pub(crate) fn handle_stop_signal(tui: &mut Tui) -> io::Result<bool> {
    if let Some(token) = tui.active_cancel_token.take() {
        token.cancel();
        tui.header.data.status = CallStatus::Idle;
        tui.thinking_bar.end_request();
        tui.thinking_bar.end_tool();
        tui.chat_area.push_message(
            ChatMessageType::System,
            "Request cancelled by user".to_string(),
        );
    }
    Ok(false)
}

pub(crate) fn handle_tick(tui: &mut Tui) -> io::Result<bool> {
    let tool_timed_out = tui.thinking_bar.tick();
    if tool_timed_out {
        if let Some(token) = tui.active_cancel_token.take() {
            token.cancel();
            tui.header.data.status = CallStatus::Idle;
            tui.chat_area.push_message(
                ChatMessageType::System,
                "Tool execution timed out (120s) — request cancelled".to_string(),
            );
        }
    }
    tui.status_bar.pwd = SystemInfo::get_pwd();
    tui.status_bar.git_branch = SystemInfo::get_git_branch().unwrap_or_default();
    if let Some(ref mcp_names) = tui.mcp_names {
        if let Ok(names) = mcp_names.try_read() {
            tui.header.data.mcp_count = names.len();
        }
    }
    if let Some(ref agent_handle) = tui.agent_handle {
        if let Ok(count) = agent_handle.try_read() {
            tui.header.data.agents_count = *count;
        }
    }
    if let Some(ref skill_handle) = tui.skill_handle {
        if let Ok(count) = skill_handle.try_read() {
            tui.header.data.skills_count = *count;
        }
    }
    if tui.header.data.status == CallStatus::Active {
        tui.header.data.spinner_frame = (tui.header.data.spinner_frame + 1) % 10;
        tui.chat_area
            .set_spinner_frame(tui.header.data.spinner_frame);
    }
    Ok(false)
}

pub(crate) fn handle_error(tui: &mut Tui, e: String) -> io::Result<bool> {
    tui.status_bar.hint = format!("Error: {}", e);
    tui.header.data.status = CallStatus::Error(e.clone());
    let elapsed = tui.thinking_bar.request_start.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0);
    tui.thinking_bar.is_active = false;
    tui.thinking_bar.model_state = ModelState::StreamError { message: e, elapsed };
    tui.thinking_bar.end_tool();
    tui.active_cancel_token = None;
    Ok(false)
}

pub(crate) fn handle_mouse(tui: &mut Tui, mouse: event::MouseEvent) -> io::Result<bool> {
    match mouse.kind {
        event::MouseEventKind::ScrollUp => tui.chat_area.scroll_up_lines(3),
        event::MouseEventKind::ScrollDown => tui.chat_area.scroll_down_lines(3),
        _ => {}
    }
    Ok(false)
}
