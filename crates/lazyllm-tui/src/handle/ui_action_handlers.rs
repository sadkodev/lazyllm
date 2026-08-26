use std::io;
use std::sync::Arc;

use crate::components::{TuiMode, View};
use crate::components::file_injection;
use crate::tui::Tui;

pub(crate) async fn handle_parallel_action_request(tui: &mut Tui, command: String, context: String) -> io::Result<bool> {
    if command == "/explain" || command == "/review" {
        tui.explanation_buffer.clear();
        tui.current_view = View::WithPopup("explanation".to_string());
        tui.is_waiting_explanation = true;

        let port = Arc::clone(&tui.chat_port);
        let event_sender_clone = tui.event_sender.clone();
        let resolved_context = {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
            let (within, _oversized) = file_injection::parse_at_refs(&context, &cwd, 1024);
            if within.is_empty() {
                context.clone()
            } else {
                let blocks = file_injection::build_file_blocks(&within);
                format!("{}\n\n{}", context, blocks)
            }
        };
        let prompt = if command == "/explain" {
            format!(
                "Explain the following code or text concisely:\n\n```\n{}\n```",
                resolved_context
            )
        } else {
            format!(
                "Review this code for bugs, performance issues or improvements:\n\n```\n{}\n```",
                resolved_context
            )
        };

        tokio::spawn(async move {
            let _ = port.run_chat_request(&prompt, event_sender_clone.clone()).await;
        });
    }
    Ok(false)
}
