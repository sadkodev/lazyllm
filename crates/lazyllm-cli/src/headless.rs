use std::io::{self, BufRead, Write};
use std::sync::Arc;

use lazyllm_core::events::{AppEvent, PermissionResponse};
use lazyllm_core::mode::AgentMode;
use lazyllm_app::use_cases::chat_management::ChatService;

const BANNER: &str = r#"
╔══════════════════════════════════════╗
║       LazyLLM — Headless Mode        ║
║   /exit   quit    /clear  wipe chat  ║
║   /mode   <chat|build|plan|explore>  ║
╚══════════════════════════════════════╝
"#;

fn mode_icon(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::None => "chat",
        AgentMode::Plan => "plan",
        AgentMode::Build => "build",
        AgentMode::Explore => "explore",
    }
}

pub async fn run_headless(
    chat_service: Arc<tokio::sync::Mutex<ChatService>>,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", BANNER);

    let (event_tx, mut event_rx) = tokio::sync::mpsc::channel::<AppEvent>(256);

    let consumer = tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            match event {
                AppEvent::LlmResponseChunk(chunk) => {
                    print!("{}", chunk);
                    let _ = io::stdout().flush();
                }
                AppEvent::LlmResponseEnd {
                    input_tokens,
                    output_tokens,
                } => {
                    println!(
                        "\n{}",
                        format!("─── [tokens: in={} out={}]", input_tokens, output_tokens)
                    );
                }
                AppEvent::SetToolActive(true) => {
                    print!("\n[thinking...] ");
                    let _ = io::stdout().flush();
                }
                AppEvent::AgentLoopToolResult {
                    tool_name,
                    output,
                    is_error,
                } => {
                    let icon = if is_error { "✗" } else { "✓" };
                    let short: String = if output.len() > 300 {
                        format!("{}...", &output[..300])
                    } else {
                        output
                    };
                    println!("[{} {}] {}", icon, tool_name, short);
                    let _ = io::stdout().flush();
                }
                AppEvent::RequestToolPermission {
                    tool_name,
                    args_preview,
                    risk_level: _,
                    response_tx,
                } => {
                    eprintln!(
                        "[auto-allow] {}  args={}",
                        tool_name,
                        args_preview.chars().take(100).collect::<String>()
                    );
                    let _ = response_tx.send(PermissionResponse {
                        allowed: true,
                        remember: true,
                    });
                }
                AppEvent::ToolError {
                    tool_name,
                    message,
                    elapsed: _,
                } => {
                    eprintln!("[TOOL FAIL] {}: {}", tool_name, message);
                }
                AppEvent::Error(e) => {
                    eprintln!("\n[ERROR] {}", e);
                }
                AppEvent::StopSignal => {
                    println!("\n[stopped by signal]");
                }
                _ => {}
            }
        }
        eprintln!("\n[event consumer stopped]");
    });

    let stdin = io::stdin();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut line = String::new();
    let mut mode = AgentMode::None;

    loop {
        print!("{}> ", mode_icon(mode));
        io::stdout().flush()?;

        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break; // EOF
        }
        let input = line.trim().to_string();
        if input.is_empty() {
            continue;
        }

        // Slash-commands ──────────────────────────────────────────
        if input == "/exit" || input == "/quit" || input == "/q" {
            break;
        }
        if input == "/clear" || input == "/c" {
            let mut guard = chat_service.lock().await;
            guard.clear_chat();
            println!("[chat cleared]");
            continue;
        }
        if input.starts_with("/mode") {
            let parts: Vec<&str> = input.split_whitespace().collect();
            mode = match parts.get(1).copied().unwrap_or("chat") {
                "chat" | "none" => {
                    println!("[mode: chat (no tools)]");
                    AgentMode::None
                }
                "build" => {
                    println!("[mode: build (tools enabled)]");
                    AgentMode::Build
                }
                "plan" => {
                    println!("[mode: plan]");
                    AgentMode::Plan
                }
                "explore" => {
                    println!("[mode: explore]");
                    AgentMode::Explore
                }
                other => {
                    println!("[unknown mode: {}. Use: chat|build|plan|explore]", other);
                    continue;
                }
            };
            continue;
        }

        // Run the agent loop for this message ─────────────────────
        let cs = chat_service.clone();
        let tx = event_tx.clone();
        let current_mode = mode;

        tokio::spawn(async move {
            let mut guard = cs.lock().await;
            match guard
                .run_agent_loop(&input, tx, current_mode)
                .await
            {
                Ok(_) => {}
                Err(e) => {
                    eprintln!("\n[FATAL] agent-loop error: {}", e);
                }
            }
        })
        .await?;
    }

    println!("\n[goodbye]");
    drop(event_tx);
    consumer.abort();
    Ok(())
}
