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
        tui.status_bar.is_streaming = false;
        tui.activity.on_cancel();
        // Keep what already arrived, then ignore the rest of the stream.
        let partial = tui.chat_area.ai_buffer_content();
        tui.chat_area.clear_ai_buffer();
        if !tui.is_waiting_explanation && !partial.trim().is_empty() {
            tui.chat_area.push_message(ChatMessageType::AI, partial);
        }
        tui.is_waiting_explanation = false;
        tui.discard_stream = true;
        tui.chat_area.push_message(
            ChatMessageType::System,
            "Request cancelled by user".to_string(),
        );
    }
    Ok(false)
}

/// Ticks between refreshes of the working directory and git branch (2 s).
const ENV_REFRESH_TICKS: u64 = 20;

pub(crate) fn handle_tick(tui: &mut Tui) -> io::Result<bool> {
    tui.tick_count = tui.tick_count.wrapping_add(1);
    let mut changed = false;

    let tool_timed_out = tui.thinking_bar.tick();
    if tui.cancel_armed_at.is_some() && !tui.cancel_armed() {
        tui.cancel_armed_at = None;
        changed = true;
    }
    if tui.activity.tick() {
        changed = true;
    }
    // An open window may show live timers (activity).
    if tui.windows.is_open() && tui.windows.is_live(&crate::tui::pane_cx!(tui)) {
        changed = true;
    }
    if tool_timed_out {
        changed = true;
        if let Some(token) = tui.active_cancel_token.take() {
            token.cancel();
            tui.header.data.status = CallStatus::Idle;
            tui.chat_area.push_message(
                ChatMessageType::System,
                "Tool execution timed out (120s) — request cancelled".to_string(),
            );
        }
    }

    // pwd/branch change rarely: refresh on the first tick and every 2 s,
    // reading `.git/HEAD` directly instead of spawning `git` 10×/s.
    if tui.tick_count % ENV_REFRESH_TICKS == 1 {
        let pwd = SystemInfo::get_pwd();
        let branch = read_git_branch(std::path::Path::new(&pwd)).unwrap_or_default();
        if pwd != tui.status_bar.pwd {
            tui.status_bar.pwd = pwd;
            changed = true;
        }
        if branch != tui.status_bar.git_branch {
            tui.status_bar.git_branch = branch;
            changed = true;
        }
    }

    if let Some(ref mcp_names) = tui.mcp_names {
        if let Ok(names) = mcp_names.try_read() {
            changed |= set_if_changed(&mut tui.header.data.mcp_count, names.len());
        }
    }
    if let Some(ref agent_handle) = tui.agent_handle {
        if let Ok(count) = agent_handle.try_read() {
            changed |= set_if_changed(&mut tui.header.data.agents_count, *count);
        }
    }
    if let Some(ref skill_handle) = tui.skill_handle {
        if let Ok(count) = skill_handle.try_read() {
            changed |= set_if_changed(&mut tui.header.data.skills_count, *count);
        }
    }

    let call_active = tui.header.data.status == CallStatus::Active;
    if call_active {
        tui.header.data.spinner_frame = (tui.header.data.spinner_frame + 1) % 10;
        tui.chat_area
            .set_spinner_frame(tui.header.data.spinner_frame);
    }

    // Spinners, glitch text and elapsed-time counters need a frame per tick;
    // an idle UI does not.
    let animating = call_active
        || tui.thinking_bar.is_active
        || tui.thinking_bar.tool_active
        || tui.chat_area.is_thinking();
    if changed || animating {
        tui.needs_redraw = true;
    }
    Ok(false)
}

fn set_if_changed<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        false
    } else {
        *slot = value;
        true
    }
}

/// Current branch name for the repository containing `start`, read from
/// `HEAD` without spawning a process. Mirrors `git rev-parse --abbrev-ref
/// HEAD`: returns `"HEAD"` when detached, `None` outside a repository.
/// Handles worktrees/submodules where `.git` is a `gitdir:` file.
pub(crate) fn read_git_branch(start: &std::path::Path) -> Option<String> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let dot_git = d.join(".git");
        let git_dir = if dot_git.is_dir() {
            Some(dot_git)
        } else if dot_git.is_file() {
            let content = std::fs::read_to_string(&dot_git).ok()?;
            let rel = content.trim().strip_prefix("gitdir:")?.trim().to_string();
            let p = std::path::PathBuf::from(&rel);
            Some(if p.is_absolute() { p } else { d.join(p) })
        } else {
            None
        };
        if let Some(git_dir) = git_dir {
            let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
            let head = head.trim();
            return Some(match head.strip_prefix("ref: ") {
                Some(r) => r.strip_prefix("refs/heads/").unwrap_or(r).to_string(),
                None => "HEAD".to_string(),
            });
        }
        dir = d.parent();
    }
    None
}

pub(crate) fn handle_error(tui: &mut Tui, e: String) -> io::Result<bool> {
    if std::mem::take(&mut tui.discard_stream) {
        // Error raised while a cancelled request was shutting down.
        return Ok(false);
    }
    tui.activity.on_error(&e);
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
    // The wheel scrolls the open window's focused section, not the chat
    // underneath it.
    tui.sync_window_view();
    if tui.current_view == crate::components::View::Window {
        let code = match mouse.kind {
            event::MouseEventKind::ScrollUp => event::KeyCode::Up,
            event::MouseEventKind::ScrollDown => event::KeyCode::Down,
            _ => return Ok(false),
        };
        let cx = crate::tui::pane_cx!(tui);
        for _ in 0..3 {
            tui.windows.handle_key(event::KeyEvent::new(code, event::KeyModifiers::NONE), &cx);
        }
        return Ok(false);
    }
    match mouse.kind {
        event::MouseEventKind::ScrollUp => tui.chat_area.scroll_up_lines(3),
        event::MouseEventKind::ScrollDown => tui.chat_area.scroll_down_lines(3),
        _ => {}
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::read_git_branch;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("lazyllm-git-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_branch_from_head_ref_in_parent_dir() {
        let root = tmp("branch");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        assert_eq!(read_git_branch(&root.join("a/b")).as_deref(), Some("feat/x"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detached_head_reports_head() {
        let root = tmp("detached");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(read_git_branch(&root).as_deref(), Some("HEAD"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn follows_gitdir_file_for_worktrees() {
        let root = tmp("worktree");
        let real = root.join("real-gitdir");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("HEAD"), "ref: refs/heads/perf\n").unwrap();
        let wt = root.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(read_git_branch(&wt).as_deref(), Some("perf"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
