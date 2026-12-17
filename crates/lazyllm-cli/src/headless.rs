use std::io::{self, BufRead, Write};
use std::sync::Arc;

use lazyllm_core::events::{AppEvent, PermissionResponse};
use lazyllm_core::mode::AgentMode;
use lazyllm_app::use_cases::chat_management::ChatService;
use lazyllm_core::config::GlobalConfig;

const BANNER: &str = r"
╔══════════════════════════════════════════════╗
║         LazyLLM — Headless Mode              ║
║   /exit      quit           /clear   wipe    ║
║   /mode      chat|build|plan|explore         ║
║   /model     switch model   /models  list   ║
║   /tools     list tools     /agents  list    ║
║   /skills    list skills    /inspect  state   ║
║   /inspect   show context & system prompt    ║
║   /bench N   run N iterations of same prompt ║
╚══════════════════════════════════════════════╝
";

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
    global_config: &GlobalConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("{BANNER}");

    let (event_tx, mut event_rx) = tokio::sync::mpsc::channel::<AppEvent>(256);

    let consumer = tokio::spawn(async move {
        let mut thinking_shown = false;
        while let Some(event) = event_rx.recv().await {
            match event {
                AppEvent::LlmThinkingChunk(_) => {
                    if !thinking_shown {
                        print!("[thinking] ");
                        let _ = io::stdout().flush();
                        thinking_shown = true;
                    }
                }
                AppEvent::LlmResponseChunk(chunk) => {
                    thinking_shown = false;
                    print!("{chunk}");
                    let _ = io::stdout().flush();
                }
                AppEvent::LlmResponseEnd { input_tokens, output_tokens } => {
                    println!("\n─── [tokens: in={input_tokens} out={output_tokens}]");
                }
                AppEvent::SetToolActive(true) => {
                    print!("\n[thinking...] ");
                    let _ = io::stdout().flush();
                }
                AppEvent::AgentLoopToolResult { tool_name, output, is_error, .. } => {
                    let icon = if is_error { "✗" } else { "✓" };
                    let short: String = if output.len() > 300 {
                        format!("{}...", &output[..output.ceil_char_boundary(300.min(output.len()))])
                    } else {
                        output
                    };
                    println!("[{icon} {tool_name}] {short}");
                    let _ = io::stdout().flush();
                }
                AppEvent::RequestToolPermission { tool_name, args_preview, risk_level: _, response_tx } => {
                    eprintln!("[auto-allow] {}  args={}", tool_name, args_preview.chars().take(100).collect::<String>());
                    let _ = response_tx.send(PermissionResponse { allowed: true, remember: true });
                }
                AppEvent::ToolError { tool_name, message, elapsed: _ } => {
                    eprintln!("[TOOL FAIL] {tool_name}: {message}");
                }
                AppEvent::Error(e) => {
                    eprintln!("\n[ERROR] {e}");
                }
                AppEvent::StopSignal => {
                    println!("\n[stopped by signal]");
                }
                _ => {
                // Diagnostic: show events we don't render. Comment out for
                // production; keep on for harness smoke tests so silent drops
                // are visible in the log.
                let name = match event {
                    AppEvent::Input(_) => "Input",
                    AppEvent::Paste(_) => "Paste",
                    AppEvent::Mouse(_) => "Mouse",
                    AppEvent::SendMessage(_) => "SendMessage",
                    AppEvent::OpenModelPicker => "OpenModelPicker",
                    AppEvent::OpenSessions => "OpenSessions",
                    AppEvent::NewSession => "NewSession",
                    AppEvent::DeleteSession => "DeleteSession",
                    AppEvent::ParallelActionRequest { .. } => "ParallelActionRequest",
                    AppEvent::ParallelActionUpdate(_) => "ParallelActionUpdate",
                    AppEvent::ParallelActionEnd => "ParallelActionEnd",
                    AppEvent::OpenShellPopup(_) => "OpenShellPopup",
                    AppEvent::ConfirmToolAction { .. } => "ConfirmToolAction",
                    AppEvent::ToolActionConfirmed => "ToolActionConfirmed",
                    AppEvent::ModelsLoaded(_) => "ModelsLoaded",
                    AppEvent::AgentChanged(_) => "AgentChanged",
                    AppEvent::AgentModeChanged(_) => "AgentModeChanged",
                    AppEvent::AgentPipelineStarted { .. } => "AgentPipelineStarted",
                    AppEvent::AgentPipelineStep { .. } => "AgentPipelineStep",
                    AppEvent::AgentPipelineEnded => "AgentPipelineEnded",
                    AppEvent::Tick => "Tick",
                    AppEvent::OpenMcpList(_) => "OpenMcpList",
                    AppEvent::SkillsLoaded(_) => "SkillsLoaded",
                    AppEvent::Quit => "Quit",
                    AppEvent::ShowHelp => "ShowHelp",
                    AppEvent::ClearChat => "ClearChat",
                    AppEvent::OpenSearch => "OpenSearch",
                    AppEvent::OpenActionMenu => "OpenActionMenu",
                    AppEvent::OpenShortcutEditor => "OpenShortcutEditor",
                    AppEvent::LspContext { .. } => "LspContext",
                    AppEvent::GitContext { .. } => "GitContext",
                    AppEvent::DebugContext { .. } => "DebugContext",
                    AppEvent::EditorEvent(_) => "EditorEvent",
                    AppEvent::StartWatchMode => "StartWatchMode",
                    AppEvent::StopWatchMode => "StopWatchMode",
                    AppEvent::ShortcutRebound { .. } => "ShortcutRebound",
                    _ => "Other",
                };
                eprintln!("[event] {name}");
            }
            }
        }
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
            break;
        }
        let input = line.trim().to_string();
        if input.is_empty() {
            continue;
        }

        // ── Exit ──────────────────────────────────────────────
        if input == "/exit" || input == "/quit" || input == "/q" {
            break;
        }

        // ── Clear chat ───────────────────────────────────────
        if input == "/clear" || input == "/c" {
            let mut guard = chat_service.lock().await;
            guard.clear_chat().await.ok();
            println!("[chat cleared]");
            continue;
        }

        // ── List models ─────────────────────────────────────
        if input == "/models" {
            let guard = chat_service.lock().await;
            match guard.list_models_detailed().await {
                Ok(models) => {
                    println!("
Available models:");
                    for m in &models {
                        let ctx = m.context_length
                            .map_or("-".to_string(), |c| format!("{}K", c / 1024));
                        println!("  {}  [ctx: {}]", m.name, ctx);
                    }
                    println!();
                }
                Err(e) => println!("[error: {e}]
"),
            }
            continue;
        }

        // ── Switch model ──────────────────────────────────────
        if input.starts_with("/model") {
            let parts: Vec<&str> = input.split_whitespace().collect();
            let model_name = parts.get(1).copied().unwrap_or("");
            if model_name.is_empty() {
                let guard = chat_service.lock().await;
                println!("[current model: {}]", guard.current_model().name());
                continue;
            }
            println!("[switching to {model_name}...]");
            let mut guard = chat_service.lock().await;
            let provider = guard.current_model().provider().clone();
            let mut cfg = global_config.clone();
            cfg.default_provider = provider.to_string().to_lowercase();
            if let Some(pc) = cfg.providers.get_mut(&cfg.default_provider) {
                pc.default_model = model_name.to_string();
            }
            match lazyllm_llm::llm_api::initialize_llm_components(&cfg) {
                Ok((new_provider, new_model)) => {
                    guard.set_provider(new_provider);
                    guard.set_model(new_model);
                    println!("[ok: {model_name}]
");
                }
                Err(e) => println!("[fail: {e}]
"),
            }
            continue;
        }

        // ── Mode switch ──────────────────────────────────────
        if input.starts_with("/mode") {
            let parts: Vec<&str> = input.split_whitespace().collect();
            mode = match parts.get(1).copied().unwrap_or("chat") {
                "chat" | "none" => { println!("[mode: chat]"); AgentMode::None }
                "build" => { println!("[mode: build]"); AgentMode::Build }
                "plan" => { println!("[mode: plan]"); AgentMode::Plan }
                "explore" => { println!("[mode: explore]"); AgentMode::Explore }
                other => { println!("[unknown mode: {other}]"); continue; }
            };
            continue;
        }

        // ── List tools ───────────────────────────────────────
        if input == "/tools" {
            let guard = chat_service.lock().await;
            let defs = guard.get_tool_definitions();
            println!("\n╔══ TOOLS ({}) ══╗", defs.len());
            for t in &defs {
                println!("  {}", t.name);
                println!("    {}", t.description.chars().take(100).collect::<String>());
                println!();
            }
            println!("╚═══════════════════╝\n");
            continue;
        }

        // ── List agents ──────────────────────────────────────
        if input == "/agents" {
            let guard = chat_service.lock().await;
            let registry = guard.agent_registry();
            let agents = registry.list();
            if agents.is_empty() {
                println!("\n[no agents loaded]\n");
            } else {
                println!("\n╔══ AGENTS ({}) ══╗", agents.len());
                for a in &agents {
                    println!("  {} ({}) — {}", a.id, a.name,
                        a.description.chars().take(60).collect::<String>());
                    if !a.tools.is_empty() {
                        println!("    tools: [{}]", a.tools.join(", "));
                    }
                    println!("    timeout_mult: {}x  auto_approve: {}", a.timeout_multiplier, a.auto_approve);
                    println!();
                }
                println!("╚══════════════════╝\n");
            }
            continue;
        }

        // ── List skills ──────────────────────────────────────
        if input == "/skills" || input == "/skill list" {
            let guard = chat_service.lock().await;
            let skills = guard.list_skills();
            if skills.is_empty() {
                println!("\n[no skills loaded]\n");
            } else {
                println!("\n╔══ SKILLS ({}) ══╗", skills.len());
                for s in &skills {
                    println!("  {} — {}", s.name,
                        s.description.chars().take(60).collect::<String>());
                    if !s.tags.is_empty() {
                        println!("    tags: [{}]", s.tags.join(", "));
                    }
                    println!();
                }
                println!("╚══════════════════╝\n");
            }
            continue;
        }

        // ── Inspect system state ─────────────────────────────
        if input == "/inspect" {
            let guard = chat_service.lock().await;
            println!("\n╔══ SYSTEM STATE ══╗");
            println!("  Model: {}", guard.current_model().name());
            println!("  Context limit: {}", guard.get_context_limit());
            println!("  Agent mode: {mode:?}");
            println!("  Tools defined: {}", guard.get_tool_definitions().len());
            println!("  Agents loaded: {}", guard.agent_registry().count());
            println!("  Skills loaded: {}", guard.skill_registry().try_read().map_or(0, |r| r.count()));
            println!("  Active chats: {}", guard.list_chat_sessions().len());
            println!("╚═════════════════════╝\n");
            continue;
        }

        // ── Run request ──────────────────────────────────────
        let cs = chat_service.clone();
        let tx = event_tx.clone();
        let current_mode = mode;

        eprintln!("[spawn] agent_loop start | mode={:?} | input={}chars", current_mode, input.len());
        let spawn_start = std::time::Instant::now();
        tokio::spawn(async move {
            let mut guard = cs.lock().await;
            match guard.run_agent_loop(&input, tx, current_mode, None).await {
                Ok(_) => {}
                Err(e) => {
                    eprintln!("\n[FATAL] agent-loop error: {e}");
                }
            }
        })
        .await?;
        eprintln!("[spawn] agent_loop done | elapsed={}ms", spawn_start.elapsed().as_millis());
    }

    println!("\n[goodbye]");
    drop(event_tx);
    consumer.abort();
    Ok(())
}
