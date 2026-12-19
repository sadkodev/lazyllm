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

/// Options for headless runs (from CLI flags).
#[derive(Debug, Default, Clone)]
pub struct HeadlessOptions {
    /// Initial mode: chat, plan, build, explore.
    pub mode: Option<String>,
    /// Run this prompt once and exit instead of reading stdin.
    pub prompt: Option<String>,
    /// JSONL trace output path.
    pub trace: Option<std::path::PathBuf>,
    /// Print the model profile as JSON and exit.
    pub print_profile: bool,
}

fn parse_mode(name: &str) -> Option<AgentMode> {
    match name {
        "chat" | "none" => Some(AgentMode::None),
        "build" => Some(AgentMode::Build),
        "plan" => Some(AgentMode::Plan),
        "explore" => Some(AgentMode::Explore),
        _ => None,
    }
}

/// Machine-readable JSONL trace of a headless run: one object per line, each
/// with `t_ms` since start and a `type`. Consumed by `lazyllm-bench`.
pub struct Trace {
    out: io::BufWriter<std::fs::File>,
    start: std::time::Instant,
    text_chars: usize,
    thinking_chars: usize,
    first_token_seen: bool,
}

impl Trace {
    /// # Errors
    /// Fails if the trace file or its directory cannot be created.
    pub fn create(path: &std::path::Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Self {
            out: io::BufWriter::new(std::fs::File::create(path)?),
            start: std::time::Instant::now(),
            text_chars: 0,
            thinking_chars: 0,
            first_token_seen: false,
        })
    }

    pub fn write(&mut self, mut value: serde_json::Value) {
        if let Some(obj) = value.as_object_mut() {
            obj.insert("t_ms".into(), serde_json::json!(self.start.elapsed().as_millis()));
        }
        let _ = writeln!(self.out, "{value}");
        let _ = self.out.flush();
    }

    fn event(&mut self, event: &AppEvent) {
        use serde_json::json;
        let value = match event {
            // Streams are aggregated: only the first token is a record.
            AppEvent::LlmThinkingChunk(t) | AppEvent::LlmResponseChunk(t) => {
                if matches!(event, AppEvent::LlmThinkingChunk(_)) {
                    self.thinking_chars += t.len();
                } else {
                    self.text_chars += t.len();
                }
                if self.first_token_seen {
                    return;
                }
                self.first_token_seen = true;
                json!({"type": "first_token"})
            }
            AppEvent::LlmResponseEnd { input_tokens, output_tokens } => json!({
                "type": "llm_end",
                "input_tokens": input_tokens,
                "output_tokens": output_tokens,
                "text_chars": self.text_chars,
                "thinking_chars": self.thinking_chars,
            }),
            AppEvent::AgentLoopToolResult { tool_name, output, is_error, duration_ms, diff } => json!({
                "type": "tool_result",
                "tool": tool_name,
                "is_error": is_error,
                "duration_ms": duration_ms,
                "output_chars": output.len(),
                "output_preview": output.chars().take(300).collect::<String>(),
                "has_diff": diff.is_some(),
            }),
            AppEvent::RequestToolPermission { tool_name, args_preview, .. } => {
                json!({"type": "permission", "tool": tool_name, "args": args_preview})
            }
            AppEvent::ToolError { tool_name, message, .. } => {
                json!({"type": "tool_error", "tool": tool_name, "message": message})
            }
            AppEvent::Error(e) => json!({"type": "error", "message": e}),
            _ => return,
        };
        self.write(value);
    }
}

type SharedTrace = Arc<std::sync::Mutex<Option<Trace>>>;

/// Runs headless. Returns `Ok(false)` when a one-shot `--prompt` run failed.
///
/// # Errors
/// Fails on an unknown `--mode`, an unwritable trace file, or stdin/stdout errors.
#[allow(clippy::too_many_lines)]
pub async fn run_headless(
    chat_service: Arc<tokio::sync::Mutex<ChatService>>,
    global_config: &GlobalConfig,
    opts: HeadlessOptions,
) -> Result<bool, Box<dyn std::error::Error>> {
    if opts.print_profile {
        let guard = chat_service.lock().await;
        let profile = guard.model_profile().await;
        let policy = profile.policy();
        println!("{}", serde_json::json!({
            "model": profile.name,
            "tier": profile.tier.to_string(),
            "params_b": profile.params_b,
            "supports_tools": profile.supports_tools,
            "supports_thinking": profile.supports_thinking,
            "thinking": policy.thinking,
            "max_parallel_tools": policy.max_parallel_tools,
            "delegation": policy.delegation,
        }));
        return Ok(true);
    }

    let trace: SharedTrace = Arc::new(std::sync::Mutex::new(match &opts.trace {
        Some(path) => Some(Trace::create(path)?),
        None => None,
    }));
    let mut mode = match opts.mode.as_deref() {
        Some(name) => parse_mode(name).ok_or_else(|| format!("unknown mode: {name}"))?,
        None => AgentMode::None,
    };

    let (event_tx, mut event_rx) = tokio::sync::mpsc::channel::<AppEvent>(256);

    let consumer_trace = Arc::clone(&trace);
    let consumer = tokio::spawn(async move {
        let mut thinking_shown = false;
        while let Some(event) = event_rx.recv().await {
            if let Ok(mut guard) = consumer_trace.lock()
                && let Some(t) = guard.as_mut()
            {
                t.event(&event);
            }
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
                    print!("\n[tools...] ");
                    let _ = io::stdout().flush();
                }
                AppEvent::SetToolActive(false) => {}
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

    if let Some(prompt) = opts.prompt.clone() {
        return run_one_shot(chat_service, event_tx, consumer, &trace, &prompt, mode).await;
    }

    println!("{BANNER}");
    let stdin = io::stdin();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut line = String::new();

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
            let name = parts.get(1).copied().unwrap_or("chat");
            if let Some(m) = parse_mode(name) {
                mode = m;
                println!("[mode: {}]", mode_icon(mode));
            } else {
                println!("[unknown mode: {name}]");
            }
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
    let _ = consumer.await;
    Ok(true)
}

/// Runs one prompt, writes `run_start`/`run_end` trace records and returns
/// whether the run succeeded.
async fn run_one_shot(
    chat_service: Arc<tokio::sync::Mutex<ChatService>>,
    event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    consumer: tokio::task::JoinHandle<()>,
    trace: &SharedTrace,
    prompt: &str,
    mode: AgentMode,
) -> Result<bool, Box<dyn std::error::Error>> {
    use serde_json::json;
    let record = |value: serde_json::Value| {
        if let Ok(mut guard) = trace.lock()
            && let Some(t) = guard.as_mut()
        {
            t.write(value);
        }
    };

    {
        let guard = chat_service.lock().await;
        let profile = guard.model_profile().await;
        let policy = profile.policy();
        record(json!({
            "type": "run_start",
            "model": profile.name,
            "tier": profile.tier.to_string(),
            "params_b": profile.params_b,
            "supports_tools": profile.supports_tools,
            "supports_thinking": profile.supports_thinking,
            "thinking": policy.thinking,
            "max_parallel_tools": policy.max_parallel_tools,
            "delegation": policy.delegation,
            "mode": mode_icon(mode),
            "prompt": prompt,
        }));
    }

    let started = std::time::Instant::now();
    let (result, journal) = {
        let mut guard = chat_service.lock().await;
        let result = guard.run_agent_loop(prompt, event_tx.clone(), mode, None).await;
        (result, guard.journal())
    };
    drop(event_tx);
    let _ = consumer.await;

    // This run's journal events (a persistent journal also holds earlier
    // runs of the session).
    let events = journal.since(lazyllm_core::journal::Cursor::default()).events;
    let last_run = events.iter().rev().find_map(|e| match e.kind {
        lazyllm_core::journal::EventKind::RunStarted { run, .. } => Some(run),
        _ => None,
    });
    for event in events.iter().filter(|e| Some(e.kind.run()) == last_run) {
        record(json!({ "type": "journal", "event": &**event }));
    }

    let ok = match &result {
        Ok(r) => {
            record(json!({
                "type": "run_end",
                "ok": true,
                "answer": r.content,
                "input_tokens": r.input_tokens,
                "output_tokens": r.output_tokens,
                "terminated_reason": r.terminated_reason,
                "elapsed_ms": started.elapsed().as_millis(),
            }));
            true
        }
        Err(e) => {
            eprintln!("\n[FATAL] agent-loop error: {e}");
            record(json!({
                "type": "run_end",
                "ok": false,
                "error": e.to_string(),
                "elapsed_ms": started.elapsed().as_millis(),
            }));
            false
        }
    };
    Ok(ok)
}
