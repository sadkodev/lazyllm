use futures::StreamExt;
use tokio::sync::mpsc;
use tracing::{info, warn};

use lazyllm_llm::provider::LlmProvider;
use crate::tool_executor::ToolExecutor;
use lazyllm_tools::tool_executor::ToolRequest;
use lazyllm_core::llm::{LlmError, LlmMessage, LlmRequest, NativeToolCall, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::events::{AppEvent, PermissionResponse};
use lazyllm_core::mode::AgentMode;
use lazyllm_core::permissions::ToolPermissions;
use crate::agent_hook::{AgentHook, HookAction, ChunkHookAction, ToolHookAction, ResultHookAction};
use crate::agents::critic::CriticAgent;
use crate::loop_guard::{LoopGuard, LoopCheck};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

const MAX_TOOL_ITERATIONS: usize = 50;
/// Maximum size of a tool result before we truncate it. Defaults to 8KB which
/// is enough for most shell/file output while preventing context window bloat
/// from a single tool call.
const TOOL_RESULT_MAX_CHARS: usize = 8 * 1024;
const MAX_IDENTICAL_CALLS: usize = 5;

pub struct AgentLoop {
    max_iterations: usize,
    max_tokens_per_iteration: u32,
    hook: Option<Box<dyn AgentHook>>,
    critic_enabled: bool,
    max_critic_retries: u32,
    max_total_tokens: Option<u64>,
    loop_guard: Mutex<LoopGuard>,
    /// Optional cancellation token. If set, the loop checks it between iterations
    /// and terminates early when cancelled. (Riesgo #1)
    cancel_token: Option<CancellationToken>,
}

impl AgentLoop {
    pub fn new() -> Self {
        Self {
            max_iterations: MAX_TOOL_ITERATIONS,
            max_tokens_per_iteration: 8192,
            hook: None,
            critic_enabled: false,
            max_critic_retries: 0,
            max_total_tokens: None,
            loop_guard: Mutex::new(LoopGuard::default_config()),
            cancel_token: None,
        }
    }

    pub fn with_hook(mut self, hook: Box<dyn AgentHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens_per_iteration = max_tokens;
        self
    }

    pub fn with_max_iterations(mut self, max: usize) -> Self {
        self.max_iterations = max;
        self
    }

    /// Enable CriticAgent validation with up to `max_retries` re-runs on failure.
    pub fn with_critic(mut self, max_retries: u32) -> Self {
        self.critic_enabled = true;
        self.max_critic_retries = max_retries;
        self
    }

    /// Enforce a total token budget across all iterations.
    /// If exceeded, the loop terminates with `terminated_reason: "BudgetExceeded"`.
    pub fn with_token_budget(mut self, max_tokens: u64) -> Self {
        self.max_total_tokens = Some(max_tokens);
        self
    }

    /// Wire a CancellationToken so the loop can be aborted externally
    /// (e.g. user closes the app, presses Esc, or a parent task is cancelled).
    /// The token is checked at the start of each iteration.
    pub fn with_cancel_token(mut self, token: CancellationToken) -> Self {
        self.cancel_token = Some(token);
        self
    }

    fn truncate_tool_result(content: &str) -> String {
        if content.len() <= TOOL_RESULT_MAX_CHARS {
            content.to_string()
        } else {
            // Keep the first MAX_TOOL_RESULT_MAX_CHARS bytes (rounded down to a
            // char boundary to avoid splitting UTF-8 sequences) and append a
            // clear marker so the model knows the output was truncated.
            let boundary = content.ceil_char_boundary(TOOL_RESULT_MAX_CHARS);
            format!(
                "{}\n\n[TRUNCATED: showing first {} of {} bytes.                  Use a more specific tool/query to see the rest if needed.]",
                &content[..boundary],
                boundary,
                content.len()
            )
        }
    }

    fn call_fingerprint(call: &NativeToolCall) -> String {
        let args_str = serde_json::to_string(&call.arguments).unwrap_or_default();
        let bound = args_str.ceil_char_boundary(200.min(args_str.len()));
        let short_args = &args_str[..bound];
        format!("{}:{}", call.name, short_args)
    }

    pub async fn run(
        &self,
        provider: &dyn LlmProvider,
        tool_executor: &ToolExecutor,
        chat_history: &[LlmMessage],
        work: &mut Vec<LlmMessage>,
        tool_definitions: &[ToolDefinition],
        allowed_tools: &Option<Vec<String>>,
        event_tx: &mpsc::Sender<AppEvent>,
        tool_permissions: Option<std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>>,
        agent_mode: AgentMode,
    ) -> Result<AgentLoopResult, LlmError> {

        // Nivel 3: Filter tool_definitions to only those allowed by the current
        // AgentMode. The model shouldn't see write_file in PLAN mode -- if it
        // does, it tries to call it (and then is blocked), which is confusing.
        // If allowed_tools is explicitly provided, intersect with mode's allowed set.
        // Nivel 3: Filter tool definitions so the model only sees tools it can
        // actually use. This prevents the model from calling write_file in PLAN
        // mode (which would be blocked by the executor). What the model doesn't
        // see, it doesn't try to use.
        let tool_definitions: Vec<ToolDefinition> = match allowed_tools {
            Some(allowed) => {
                let allowed_set: std::collections::HashSet<&str> =
                    allowed.iter().map(|s| s.as_str()).collect();
                tool_definitions.iter()
                    .filter(|t| allowed_set.contains(t.name.as_str()))
                    .cloned()
                    .collect()
            }
            None => match agent_mode.allowed_tools() {
                Some(mode_allowed) => {
                    let mode_set: std::collections::HashSet<&str> =
                        mode_allowed.iter().copied().collect();
                    if mode_set.is_empty() {
                        // CHAT mode: no tools at all
                        vec![]
                    } else {
                        tool_definitions.iter()
                            .filter(|t| mode_set.contains(t.name.as_str()))
                            .cloned()
                            .collect()
                    }
                }
                None => tool_definitions.to_vec(),
            },
        };

        let mut final_content = String::new();
        let mut total_input_tokens: u64 = 0;
        let mut total_output_tokens: u64 = 0;
        let mut call_history: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut text_only_count: usize = 0; // iterations without real tool calls
        
        // File read cache: path -> (content, iteration_seen)
        // Prevents the model from re-reading the same file when it already has the full content
        let mut read_cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();

        for iteration in 0..self.max_iterations {
            // Check cancellation token at the start of each iteration (Riesgo #1)
            if let Some(ref token) = self.cancel_token {
                if token.is_cancelled() {
                    info!("AGENT_LOOP | cancelled at iter={}, accepting current content", iteration);
                    break;
                }
            }

            if let Some(ref hook) = self.hook {
                if let HookAction::Terminate { reason } = hook.on_start_iteration(iteration, &final_content, &[]) {
                    warn!("AGENT_LOOP | hook terminated at iteration={}: {}", iteration, reason);
                    break;
                }
            }

            // Fix 3: Compact old tool results in work to prevent context bloat.
            // Keep last 6 messages at full fidelity; truncate older Tool messages to ~150 chars.
            if work.len() > 8 {
                let keep_from = work.len().saturating_sub(6);
                for msg in &mut work[..keep_from] {
                    if msg.role == MessageRole::Tool && msg.content.len() > 200 {
                        let summary = &msg.content[..msg.content.ceil_char_boundary(150)];
                        msg.content = format!("{}... [{} chars total, truncated]", summary, msg.content.len());
                    }
                }
            }

            let request = LlmRequest {
                messages: chat_history.iter().chain(work.iter()).cloned().collect(),
                max_tokens: self.max_tokens_per_iteration,
                temperature: 0.3,
                tools: if tool_definitions.is_empty() { None } else { Some(tool_definitions.to_vec()) },
                tool_choice: None,
            thinking: true,
            };

            info!("AGENT_LOOP | iteration={} | msgs={} | tools={} | mode={:?}", iteration, chat_history.len() + work.len(), tool_definitions.len(), agent_mode);

            let stream = provider.generate_response_stream(&request).await?;

            let mut iteration_content = String::new();
            let mut iteration_tool_calls = Vec::new();

            let stream = Box::pin(stream);
            tokio::pin!(stream);
            let mut partial_error = None;
            while let Some(chunk_result) = stream.next().await {
                match chunk_result {
                    Ok(chunk) => {
                        if !chunk.content.is_empty() {
                            if let Some(ref hook) = self.hook {
                                match hook.on_text_chunk(&chunk.content, &iteration_content) {
                                    ChunkHookAction::Suppress => {},
                                    ChunkHookAction::Replace(t) => {
                                        iteration_content.push_str(&t);
                                        let _ = event_tx.send(AppEvent::LlmResponseChunk(t)).await;
                                    },
                                    ChunkHookAction::Continue => {
                                        iteration_content.push_str(&chunk.content);
                                        let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content.clone())).await;
                                    },
                                }
                            } else {
                                iteration_content.push_str(&chunk.content);
                                let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content.clone())).await;
                            }
                        }
                        if !chunk.tool_calls.is_empty() {
                            iteration_tool_calls.extend(chunk.tool_calls);
                        }
                        if let Some(inp) = chunk.input_tokens {
                            total_input_tokens += inp;
                        }
                        if let Some(out) = chunk.output_tokens {
                            total_output_tokens += out;
                        }
                    }
                    Err(e) => {
                        warn!("AGENT_LOOP_STREAM_ERR | iteration={} | error={}", iteration, e);
                        partial_error = Some(e);
                        break;
                    }
                }
            }

            // Stream error with nothing recovered — fatal
            if let Some(_err) = partial_error {
                if iteration_content.is_empty() && iteration_tool_calls.is_empty() {
                    return Err(LlmError::Transient("Stream error with no content or tool calls received".into()));
                }
            }

            // ── CostGuard: check total token budget ──
            if let Some(budget) = self.max_total_tokens {
                let total = total_input_tokens + total_output_tokens;
                if total > budget {
                    warn!("AGENT_LOOP_BUDGET_EXCEEDED | total={} | budget={}", total, budget);
                    final_content = format!("[BudgetExceeded] Token budget exhausted ({} > {}). Forcing final summary.", total, budget);
                    match Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await {
                        Ok(summary) => { final_content = summary; }
                        Err(_) => {}
                    }
                    return Ok(AgentLoopResult {
                        content: final_content,
                        messages: std::mem::take(work),
                        input_tokens: total_input_tokens,
                        output_tokens: total_output_tokens,
                        terminated_reason: Some("BudgetExceeded".to_string()),
                    });
                }
            }

            if !iteration_content.is_empty() {
                final_content = iteration_content.clone();
            }

            work.push(LlmMessage {
                role: MessageRole::Assistant,
                content: iteration_content.clone(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: if iteration_tool_calls.is_empty() { None } else { Some(iteration_tool_calls.clone()) },
            });

            if iteration_tool_calls.is_empty() {
                // Guardrail: detect text-based simulation of commands.
                // Models that can't do tool calls (or choose not to) simulate
                // commands in text with fake "Output:" sections.
                let mentions_tools = iteration_content.contains("read_file")
                    || iteration_content.contains("shell_command")
                    || iteration_content.contains("write_file")
                    || iteration_content.contains("replace_in_file");
                let has_fake_output = iteration_content.contains("Output:")
                    || iteration_content.contains("output:");
                let simulates = iteration_content.contains("$ ")
                    || iteration_content.contains("```bash")
                    || iteration_content.contains("```sh")
                    || iteration_content.contains("```shell")
                    || (iteration_content.contains("```") && iteration_content.contains("tree"))
                    || (iteration_content.contains("# ") && has_fake_output)
                    || (has_fake_output && (iteration_content.contains("ls") || iteration_content.contains("cat") || iteration_content.contains("find") || iteration_content.contains("pwd") || iteration_content.contains("grep") || iteration_content.contains("echo")))
                    || (mentions_tools && iteration_content.len() > 100);
                
                if simulates {
                    text_only_count += 1;
                    warn!("AGENT_LOOP_SIMULATION | iter={} | count={} | model wrote pseudo-commands instead of tool calls", iteration, text_only_count);
                    
                    // Inject a correction. Don't break the loop — let the model try again.
                    // This is more agentic: the model gets feedback, not termination.
                    if text_only_count <= 2 {
                        let inject = format!("You wrote simulated commands in text ({} chars). Use the shell_command tool to execute them. Do not write code/output in text — call the tool.", iteration_content.len());
                        work.push(LlmMessage {
                            role: MessageRole::System,
                            content: inject,
                            tool_call_id: None, tool_name: None, tool_calls: None,
                        });
                        continue;
                    }
                    
                    // After 2 corrections, accept that this model can't use tools
                    // and let it summarize. Better to give a text answer than loop.
                    info!("AGENT_LOOP | text simulation persists after 2 corrections, accepting summary");
                    match Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await {
                        Ok(summary) => { final_content = summary; }
                        Err(_) => {}
                    }
                    break;
                } else {
                    // Sub-fix A: when the model responds with text but no tool calls
                    // in coding mode, give it one more chance before giving up.
                    //
                    // Before: terminate immediately. The user got a vague text response.
                    // After: inject a system reminder listing available tools, continue
                    // the loop. After 2 such reminders, accept the text response
                    // (prevents infinite loops and respects CHAT mode behavior).
                    if agent_mode == AgentMode::None || iteration >= 1 {
                        // CHAT mode or already retried once: accept text response
                        info!("AGENT_LOOP | iteration={} | no tool_calls, text accepted (mode={:?})", iteration, agent_mode);
                        break;
                    }

                    let available_tools: Vec<&str> = tool_definitions.iter().map(|t| t.name.as_str()).collect();
                    let reminder = format!(
                        "You responded with text but did not call any tool. You have {} tools available: [{}]. If the user asked a question that requires action (read, search, run a command, write a file), CALL THE APPROPRIATE TOOL. If you intend to describe capabilities or answer purely conversationally, make that clear. This is your last retry before the conversation moves on.",
                        tool_definitions.len(),
                        available_tools.join(", "),
                    );
                    warn!(
                        "AGENT_LOOP | no_tool_calls_text | iter={} | content_len={} | tools={} | mode={:?} | injecting reminder",
                        iteration, iteration_content.len(), tool_definitions.len(), agent_mode
                    );
                    work.push(LlmMessage {
                        role: MessageRole::System,
                        content: reminder,
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    continue;
                }

            } else {
                // Reset counter when model actually uses tools
                text_only_count = 0;
            }

            // Loop detection: record fingerprints FIRST, then check
            let mut loop_calls: Vec<usize> = Vec::new();
            for (idx, call) in iteration_tool_calls.iter().enumerate() {
                let fp = Self::call_fingerprint(call);
                let count = call_history.entry(fp).and_modify(|c| *c += 1).or_insert(1);
                if *count >= MAX_IDENTICAL_CALLS {
                    loop_calls.push(idx);
                }
            }
            
            // Check if ALL calls in this iteration are loop-detected
            let all_loops = loop_calls.len() == iteration_tool_calls.len() && !iteration_tool_calls.is_empty();
            
            if all_loops {
                // LoopGuard already injected feedback messages for the looping calls.
                // Let the model process them and try a different approach next iteration.
                // Don't force summary here — that breaks agentic flow.
                warn!("AGENT_LOOP | all calls loop-detected at iter={}, letting LoopGuard redirect", iteration);
                continue;
            }
            
            // For individual loop calls, inject redirect messages
            for &idx in &loop_calls {
                let call = &iteration_tool_calls[idx];
                let fp = Self::call_fingerprint(call);
                let count = call_history.get(&fp).copied().unwrap_or(0);
                warn!("AGENT_LOOP | loop detected: {} called {} times, injecting redirect", call.name, count);
                work.push(LlmMessage {
                    role: MessageRole::User,
                    content: format!("You called the tool '{}' {} times with the same arguments and it is not working. STOP calling that tool. Try a completely different approach or tell the user what you found so far. Do NOT repeat the same tool call.", call.name, count),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: None,
                });
            }

            if all_loops {
                // LoopGuard already injected feedback. Don't force summary.
                continue;
            }

            info!("AGENT_LOOP | iteration={} | tool_calls={}", iteration, iteration_tool_calls.len());

            // Force plan output in PLAN mode after 3 exploration iterations
            if agent_mode == AgentMode::Plan && iteration >= 5 {
                let has_plan_output = iteration_content.contains("Step 1") 
                    || iteration_content.contains("step 1")
                    || iteration_content.contains("Plan:")
                    || iteration_content.contains("PLAN:");
                if !has_plan_output {
                    work.push(LlmMessage {
                        role: MessageRole::System,
                        content: "PLAN MODE: You have explored enough. STOP making tool calls. Now output ONLY a numbered plan. List each step with the EXACT file to modify and what to change. Do NOT re-read files or run more commands.".to_string(),
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    // Force summary now — break the loop, don't let the model keep exploring
                    info!("AGENT_LOOP | plan mode force-stop at iteration={}", iteration);
                    match Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await {
                        Ok(summary) => { final_content = summary; }
                        Err(_) => {}
                    }
                    break;
                }
            }

            // Partition: reads (parallel, no permission) vs writes (sequential, permission)
            // Reads: tools that don't modify files. shell_command has its own
            // internal Guardian that blocks dangerous commands (rm -rf, sudo, etc).
            // Writes: tools that modify files — these require user permission.
            let (reads, writes): (Vec<_>, Vec<_>) = iteration_tool_calls.iter()
                .partition(|c| {
                    matches!(
                        c.name.as_str(),
                        "read_file" | "nvim_read_file" | "shell_command" | "research" | "skill" | "nvim_get_diagnostics"
                    )
                });

            // ── Phase 1: Execute ALL reads in parallel ──
            if !reads.is_empty() {
                let _ = event_tx.send(AppEvent::SetToolActive(true)).await;
                let tool_start = std::time::Instant::now();

                // Separate reads into cache-hits (instant) and cache-misses (execute)
                let mut cached_results: Vec<(String, String, bool)> = Vec::new();
                let mut to_execute: Vec<ToolRequest> = Vec::new();

                for call in &reads {
                    let file_key = call.arguments.get("file")
                        .or_else(|| call.arguments.get("path"))
                        .or_else(|| call.arguments.get("filepath"))
                        .or_else(|| call.arguments.get("filename"))
                        .and_then(|v| v.as_str()).unwrap_or("");
                    let file_key = std::path::PathBuf::from(file_key)
                        .canonicalize()
                        .unwrap_or_else(|_| std::path::PathBuf::from(file_key))
                        .to_string_lossy()
                        .to_string();

                    if !file_key.is_empty() && read_cache.contains_key(&file_key) {
                        cached_results.push((call.name.clone(), read_cache[&file_key].clone(), false));
                    } else {
                        to_execute.push(ToolRequest {
                            tool_name: call.name.clone(),
                            input: call.arguments.clone(),
                        });
                    }
                }

                // Execute cache-misses in parallel
                if !to_execute.is_empty() {
                    let exec_count = to_execute.len();
                    let allowed_slice: Option<Vec<Vec<String>>> = allowed_tools.as_ref().map(|v| vec![v.clone()]);
                    let parallel_results = tool_executor.execute_parallel(
                        to_execute,
                        allowed_slice.as_deref(),
                    ).await;

                    for (name, result) in parallel_results {
                        let is_error = result.is_error;
                        let full = result.output.clone();
                        let truncated = Self::truncate_tool_result(&full);
                        // Find the original tool call to get its id
                        let original_call = reads.iter().find(|c| c.name == name);
                        let real_call_id = original_call
                            .and_then(|c| c.id.clone())
                            .unwrap_or_else(|| format!("call_{}", call_history.len()));
                        // Cache successful reads
                        if !is_error {
                            let raw = original_call
                                .and_then(|c| c.arguments.get("file")
                                    .or_else(|| c.arguments.get("path"))
                                    .or_else(|| c.arguments.get("filepath"))
                                    .or_else(|| c.arguments.get("filename"))
                                ).and_then(|v| v.as_str()).unwrap_or("");
                            let key = std::path::PathBuf::from(raw)
                                .canonicalize()
                                .unwrap_or_else(|_| std::path::PathBuf::from(raw))
                                .to_string_lossy()
                                .to_string();
                            if !key.is_empty() {
                                read_cache.insert(key, full.clone());
                            }
                        }
                        let dur = if is_error { 0 } else { tool_start.elapsed().as_millis() as u64 / exec_count.max(1) as u64 };
                        let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                            tool_name: name.clone(),
                            output: truncated,
                            is_error,
                            duration_ms: dur,
                            diff: None,
                        }).await;
                        work.push(LlmMessage {
                            role: MessageRole::Tool,
                            // Truncate before adding to LLM context (Riesgo #5)
                            content: if !is_error { Self::truncate_tool_result(&full) } else { Self::truncate_tool_result(&result.output) },
                            tool_call_id: Some(real_call_id),
                            tool_name: Some(name.clone()),
                            tool_calls: None,
                        });

                        // ── LoopGuard: register read-tool execution ──
                        let input_str = serde_json::to_string(
                            &reads.iter().find(|c| c.name == name)
                                .map(|c| c.arguments.clone()).unwrap_or_default()
                        ).unwrap_or_default();
                        let loop_check = self.loop_guard.lock().unwrap().register(
                            &name,
                            &input_str,
                            &full,
                            None,
                        );
                        if loop_check.is_loop() {
                            warn!("AGENT_LOOP_GUARD | {} — {}", name, loop_check.to_message());
                            work.push(LlmMessage {
                                role: MessageRole::System,
                                content: loop_check.to_message(),
                                tool_call_id: None, tool_name: None, tool_calls: None,
                            });
                        }
                    }
                }

                // Emit cached results
                let dur = tool_start.elapsed().as_millis() as u64 / reads.len().max(1) as u64;
                for (name, content, _error) in cached_results {
                    let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                        tool_name: name.clone(),
                        output: Self::truncate_tool_result(&content),
                        is_error: false,
                        duration_ms: dur,
                        diff: None,
                    }).await;
                    let call_id = format!("call_{}", call_history.len());
                    work.push(LlmMessage {
                        role: MessageRole::Tool,
                        content: Self::truncate_tool_result(&content),
                        tool_call_id: Some(call_id),
                        tool_name: Some(name),
                        tool_calls: None,
                    });
                }

                let _ = event_tx.send(AppEvent::SetToolActive(false)).await;
            }

            // ── Phase 2: Execute writes sequentially ──
            for call in &writes {
                // Permission check for write operations
                let tool_risk = tool_executor.find_tool(&call.name)
                    .map(|t| t.risk_level())
                    .unwrap_or(RiskLevel::High);

                // Permission required only for tools that modify files.
                // shell_command has its own internal Guardian that blocks
                // dangerous commands (rm -rf, sudo, mkfs, dd, etc).
                // read-only tools (read_file, shell_command, research, skill)
                // are in the reads partition and never reach this code.
                let needs_permission = matches!(
                    call.name.as_str(),
                    "write_file" | "replace_in_file" | "nvim_replace_lines" | "nvim_insert" | "nvim_exec_command"
                );

                if needs_permission {
                    let mut skip_permission = false;
                    let mut permission_allowed = false;
                    if let Some(ref perms) = tool_permissions {
                        let guard = perms.lock().await;
                        match guard.check(&call.name, &tool_risk) {
                            lazyllm_core::permissions::PermissionVerdict::Allow => {
                                skip_permission = true;
                                permission_allowed = true;
                            }
                            lazyllm_core::permissions::PermissionVerdict::Deny => {
                                skip_permission = true;
                                permission_allowed = false;
                            }
                            lazyllm_core::permissions::PermissionVerdict::Ask => {
                                skip_permission = false;
                            }
                        }
                    }

                    if !skip_permission {
                        let args_preview = serde_json::to_string(&call.arguments).unwrap_or_default();
                        let short_preview = if args_preview.len() > 120 {
                            format!("{}...", &args_preview[..args_preview.ceil_char_boundary(117)])
                        } else {
                            args_preview
                        };
                        let (tx, rx) = tokio::sync::oneshot::channel::<PermissionResponse>();
                        let _ = event_tx.send(AppEvent::RequestToolPermission {
                            tool_name: call.name.clone(),
                            args_preview: short_preview,
                            risk_level: tool_risk,
                            response_tx: tx,
                        }).await;
                        // Diagnostic: surface the silent 120s wait that was the root
                        // cause of the original "todo-rs" hang. Without this log, the
                        // TUI/log panel appears idle while the agent waits on the
                        // user's permission response.
                        info!(
                            "AGENT_PERMISSION_WAIT | tool={} | risk={:?} | waiting_for_user (max 120s)",
                            call.name, tool_risk
                        );

                        match tokio::time::timeout(std::time::Duration::from_secs(120), rx).await {
                            Ok(Ok(response)) => {
                                info!(
                                    "AGENT_PERMISSION_RESOLVED | tool={} | allowed={} | remember={}",
                                    call.name, response.allowed, response.remember
                                );
                                if response.remember {
                                    if let Some(ref perms) = tool_permissions {
                                        let mut guard = perms.lock().await;
                                        if response.allowed {
                                            guard.allow_always(&call.name);
                                        } else {
                                            guard.deny_always(&call.name);
                                        }
                                    }
                                }
                                if !response.allowed {
                                    let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                                        tool_name: call.name.clone(),
                                        output: "Tool execution denied by user.".to_string(),
                                        is_error: true,
                                        duration_ms: 0,
                                        diff: None,
                                    }).await;
                                    work.push(LlmMessage {
                                        role: MessageRole::Tool,
                                        content: "Tool execution was denied by user.".to_string(),
                                        tool_call_id: None,
                                        tool_name: Some(call.name.clone()),
                                        tool_calls: None,
                                    });
                                    continue;
                                }
                            }
                            Ok(Err(_)) => {
                                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                                    tool_name: call.name.clone(),
                                    output: "Permission request cancelled.".to_string(),
                                    is_error: true,
                                    duration_ms: 0,
                                    diff: None,
                                }).await;
                                continue;
                            }
                            Err(_) => {
                                warn!("AGENT_LOOP | permission timeout (120s), auto-denying {}", call.name);
                                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                                    tool_name: call.name.clone(),
                                    output: "Permission request timed out (120s). Tool execution auto-denied.".to_string(),
                                    is_error: true,
                                    duration_ms: 0,
                                    diff: None,
                                }).await;
                                work.push(LlmMessage {
                                    role: MessageRole::Tool,
                                    content: "Permission request timed out (120s). Tool execution auto-denied.".to_string(),
                                    tool_call_id: None,
                                    tool_name: Some(call.name.clone()),
                                    tool_calls: None,
                                });
                                continue;
                            }
                        }
                    } else if !permission_allowed {
                        let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                            tool_name: call.name.clone(),
                            output: "Tool execution blocked by permission policy.".to_string(),
                            is_error: true,
                            duration_ms: 0,
                            diff: None,
                        }).await;
                        work.push(LlmMessage {
                            role: MessageRole::Tool,
                            content: "Tool execution was blocked by permission policy.".to_string(),
                            tool_call_id: None,
                            tool_name: Some(call.name.clone()),
                            tool_calls: None,
                        });
                        continue;
                    }
                }

                if let Some(ref hook) = self.hook {
                    match hook.on_tool_call(&call.name, &call.arguments, tool_risk) {
                        ToolHookAction::Skip { reason } => {
                            warn!("AGENT_LOOP | hook skipped {}: {}", call.name, reason);
                            continue;
                        }
                        ToolHookAction::Deny { reason } => {
                            work.push(LlmMessage {
                                role: MessageRole::Tool,
                                content: format!("Tool '{}' denied by hook: {}", call.name, reason),
                                tool_call_id: None, tool_name: Some(call.name.clone()), tool_calls: None,
                            });
                            continue;
                        }
                        ToolHookAction::Continue => {}
                    }
                }

                let _ = event_tx.send(AppEvent::SetToolActive(true)).await;
                let tool_start = std::time::Instant::now();
                let allowed_list: Option<Vec<Vec<String>>> = allowed_tools.as_ref().map(|v| vec![v.clone()]);
                let result = tool_executor.execute_single(&call.name, call.arguments.clone(), allowed_list.as_deref()).await;
                let duration_ms = tool_start.elapsed().as_millis() as u64;
                let _ = event_tx.send(AppEvent::SetToolActive(false)).await;

                let full_output = result.as_ref().map(|r| r.output.clone()).unwrap_or_default();
                let (output, is_error) = match result {
                    Some(r) => (Self::truncate_tool_result(&r.output), r.is_error),
                    None => {
                        let available = tool_definitions.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
                        let msg = format!("Tool '{}' is not available. Available tools: {}", call.name, available);
                        (msg, true)
                    }
                };

                // Git diff for write/replace
                let diff = if (call.name == "write_file" || call.name == "replace_in_file") && !is_error {
                    if let Some(path_val) = call.arguments.get("path").or_else(|| call.arguments.get("file")) {
                        if let Some(path_str) = path_val.as_str() {
                            use std::process::Command;
                            Command::new("git").args(["diff", "--no-color", "--", path_str]).output()
                                .ok().and_then(|o| {
                                    let dt = String::from_utf8_lossy(&o.stdout).to_string();
                                    if dt.trim().is_empty() { None } else { Some(dt) }
                                })
                        } else { None }
                    } else { None }
                } else { None };

                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                    tool_name: call.name.clone(),
                    output: output.clone(),
                    is_error,
                    duration_ms,
                    diff,
                }).await;

                // Truncate agent_content for LLM context (Riesgo #5).
// The full output is still available in the event_tx send above for UI display.
let agent_content = if !is_error { Self::truncate_tool_result(&full_output) } else { output };

                // ── LoopGuard: register write-tool execution ──
                {
                    let input_str = serde_json::to_string(&call.arguments).unwrap_or_default();
                    let loop_check = self.loop_guard.lock().unwrap().register(
                        &call.name,
                        &input_str,
                        &agent_content,
                        None,
                    );
                    if loop_check.is_loop() {
                        warn!("AGENT_LOOP_GUARD | {} — {}", call.name, loop_check.to_message());
                        work.push(LlmMessage {
                            role: MessageRole::System,
                            content: loop_check.to_message(),
                            tool_call_id: None, tool_name: None, tool_calls: None,
                        });
                    }
                }

                if let Some(ref hook) = self.hook {
                    match hook.on_tool_result(&call.name, &agent_content, is_error, duration_ms) {
                        ResultHookAction::Suppress => {},
                        ResultHookAction::Modify(m) => {
                            let call_id = format!("call_{}", call_history.len());
                            work.push(LlmMessage {
                                role: MessageRole::Tool,
                                content: m,
                                tool_call_id: Some(call_id),
                                tool_name: Some(call.name.clone()),
                                tool_calls: None,
                            });
                        },
                        ResultHookAction::Continue => {
                            let call_id = format!("call_{}", call_history.len());
                            work.push(LlmMessage {
                                role: MessageRole::Tool,
                                content: Self::truncate_tool_result(&agent_content),
                                tool_call_id: Some(call_id),
                                tool_name: Some(call.name.clone()),
                                tool_calls: None,
                            });
                        },
                    }
                } else {
                    let call_id = format!("call_{}", call_history.len());
                    work.push(LlmMessage {
                        role: MessageRole::Tool,
                        content: Self::truncate_tool_result(&agent_content),
                        tool_call_id: Some(call_id),
                        tool_name: Some(call.name.clone()),
                        tool_calls: None,
                    });
                }
            }

// Compact history if it has grown too large (Riesgo #6).
            self.compact_history_if_needed(work, provider, event_tx).await;

            // If we hit the absolute iteration ceiling, accept whatever content
            // we have. The user can ask the model to continue if needed.
            // This is more agentic than forcing a summary.

            if iteration == self.max_iterations - 1 {
                info!("AGENT_LOOP | max_iterations reached ({}), accepting current content", self.max_iterations);
                if final_content.trim().is_empty() {
                    final_content = format!("[Reached max iterations ({})] Please ask me to continue if needed.", self.max_iterations);
                }
                break;
            }
        }

        let _ = event_tx.send(AppEvent::LlmResponseEnd {
            input_tokens: total_input_tokens as u32,
            output_tokens: total_output_tokens as u32,
        }).await;

        // ── CriticAgent validation (P0.1) ──
        // If critic is enabled, validate the final output. If validation fails
        // and retries remain, inject feedback and re-run the loop.
        if self.critic_enabled && !final_content.trim().is_empty() {
            let mut critic_retries = 0u32;
            let mut critic_feedback = String::new();

            loop {
                let validation = CriticAgent::validate(
                    "Final agent response",
                    &final_content,
                    provider,
                ).await;

                match validation {
                    Ok(vr) if vr.passed => {
                        info!("AGENT_LOOP_CRITIC | passed");
                        break;
                    }
                    Ok(vr) => {
                        if critic_retries >= self.max_critic_retries {
                            warn!("AGENT_LOOP_CRITIC | failed (retry {}/{}) — accepting: {}", critic_retries, self.max_critic_retries, vr.feedback);
                            break;
                        }
                        critic_retries += 1;
                        critic_feedback = vr.feedback.clone();
                        warn!("AGENT_LOOP_CRITIC | failed ({}/{}) — re-running with feedback: {}", critic_retries, self.max_critic_retries, vr.feedback);
                        // Inject feedback as a user message and re-run
                        work.push(LlmMessage {
                            role: MessageRole::User,
                            content: format!("Your previous response was rejected by the critic: {}. Please revise and provide a corrected response.", vr.feedback),
                            tool_call_id: None, tool_name: None, tool_calls: None,
                        });
                        // Re-run with a fresh mini-loop (1 iteration, no tools)
                        let rerun_request = LlmRequest {
                            messages: chat_history.iter().chain(work.iter()).cloned().collect(),
                            max_tokens: self.max_tokens_per_iteration,
                            temperature: 0.3,
                            tools: None,
                            tool_choice: None,
                            thinking: true,
                        };
                        match provider.generate_response_stream(&rerun_request).await {
                            Ok(stream) => {
                                let mut new_content = String::new();
                                let mut stream = Box::pin(stream);
                                while let Some(chunk_res) = stream.next().await {
                                    if let Ok(chunk) = chunk_res {
                                        if !chunk.content.is_empty() {
                                            new_content.push_str(&chunk.content);
                                            let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content)).await;
                                        }
                                        if let Some(inp) = chunk.input_tokens { total_input_tokens += inp; }
                                        if let Some(out) = chunk.output_tokens { total_output_tokens += out; }
                                    }
                                }
                                if !new_content.is_empty() {
                                    final_content = new_content;
                                }
                            }
                            Err(e) => {
                                warn!("AGENT_LOOP_CRITIC_RERUN_ERR | {}", e);
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        warn!("AGENT_LOOP_CRITIC_ERR | {} — skipping critic", e);
                        break;
                    }
                }
            }
            let _ = critic_feedback; // suppress unused warning
        }

        if let Some(ref hook) = self.hook {
            let result = AgentLoopResult {
                content: final_content.clone(),
                messages: std::mem::take(work),
                input_tokens: total_input_tokens,
                output_tokens: total_output_tokens,
                terminated_reason: None,
            };
            if let HookAction::Terminate { .. } = hook.on_loop_complete(&result) {
                Ok(result)
            } else {
                Ok(result)
            }
        } else {
            Ok(AgentLoopResult {
                content: final_content,
                messages: std::mem::take(work),
                input_tokens: total_input_tokens,
                output_tokens: total_output_tokens,
                terminated_reason: None,
            })
        }
    }

    /// Compact the work history if it grows beyond COMPACT_THRESHOLD.
    /// Keeps the first KEEP_RECENT messages and replaces the older ones
    /// with a single summary message generated by the LLM. (Riesgo #6)
    async fn compact_history_if_needed(
        &self,
        work: &mut Vec<LlmMessage>,
        provider: &dyn LlmProvider,
        _event_tx: &mpsc::Sender<AppEvent>,
    ) {
        const COMPACT_THRESHOLD: usize = 20;
        const KEEP_RECENT: usize = 8;

        if work.len() <= COMPACT_THRESHOLD {
            return;
        }

        let to_compact = work[..work.len() - KEEP_RECENT].to_vec();
        if to_compact.is_empty() {
            return;
        }

        // Build a summary request
        let mut summary_messages: Vec<LlmMessage> = Vec::new();
        summary_messages.push(LlmMessage {
            role: MessageRole::System,
            content: "Summarize the following conversation in 3-5 terse bullet points.                       Focus on what the user asked and what tools were called.                       Skip any preamble.".to_string(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });
        let formatted: String = to_compact.iter()
            .filter_map(|m| {
                let role = match m.role {
                    MessageRole::User => "U",
                    MessageRole::Assistant => "A",
                    MessageRole::Tool => "T",
                    _ => return None,
                };
                let content_preview = if m.content.len() > 200 {
                    format!("{}...", &m.content[..m.content.ceil_char_boundary(200)])
                } else {
                    m.content.clone()
                };
                Some(format!("{}: {}", role, content_preview))
            })
            .collect::<Vec<_>>()
            .join("\n");
        summary_messages.push(LlmMessage {
            role: MessageRole::User,
            content: format!("Conversation to summarize:\n\n{}", formatted),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });

        let request = LlmRequest {
            messages: summary_messages,
            max_tokens: 512,
            temperature: 0.0,
            tools: None,
            tool_choice: None,
            thinking: false,
        };

        let summary_content = match provider.generate_response_stream(&request).await {
            Ok(stream) => {
                use futures::StreamExt;
                let mut stream = Box::pin(stream);
                let mut buf = String::new();
                while let Some(chunk_result) = stream.next().await {
                    if let Ok(chunk) = chunk_result {
                        if !chunk.content.is_empty() {
                            buf.push_str(&chunk.content);
                        }
                    }
                }
                buf
            }
            Err(e) => {
                warn!("AGENT_LOOP_COMPACT_ERR | {}", e);
                return;
            }
        };

        if summary_content.trim().is_empty() {
            warn!("AGENT_LOOP_COMPACT_EMPTY | skipping compaction");
            return;
        }

        // Drain the to_compact slice and insert the summary at the front
        let drain_end = work.len() - KEEP_RECENT;
        work.drain(0..drain_end);
        work.insert(0, LlmMessage {
            role: MessageRole::System,
            content: format!("[Conversation summary so far]\n\n{}", summary_content.trim()),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });
        info!("AGENT_LOOP_COMPACTED | new_len={} | summary_chars={}",
              work.len(), summary_content.len());
    }

    async fn force_summary(
        provider: &dyn LlmProvider,
        messages: &[LlmMessage],
        event_tx: &mpsc::Sender<AppEvent>,
    ) -> Result<String, LlmError> {
        // Fix 7: Truncate to system prompt + last 8 messages to avoid
        // re-sending the entire accumulated context (which can be 20K+ chars).
        let summary_messages: Vec<LlmMessage> = if messages.len() > 10 {
            let system = messages.iter().take(1).cloned().collect::<Vec<_>>();
            let recent = messages.iter().skip(messages.len() - 8).cloned().collect::<Vec<_>>();
            system.into_iter().chain(recent).collect()
        } else {
            messages.to_vec()
        };

        let mut summary_messages = summary_messages;
        summary_messages.push(LlmMessage {
            role: MessageRole::User,
            content: "Summarize what you've found so far. Do not use any more tools — provide your final answer now.".to_string(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });

        let request = LlmRequest {
            messages: summary_messages,
            max_tokens: 4096,
            temperature: 0.5,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let stream = provider.generate_response_stream(&request).await?;
        let mut content = String::new();
        let mut stream = Box::pin(stream);

        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(chunk) => {
                    if !chunk.content.is_empty() {
                        content.push_str(&chunk.content);
                        let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content)).await;
                    }
                }
                Err(e) => {
                    warn!("AGENT_LOOP_SUMMARY_ERR | error={}", e);
                    break;
                }
            }
        }

        if content.is_empty() {
            Err(LlmError::Provider("Summary produced empty content".to_string()))
        } else {
            Ok(content)
        }
    }
}

impl Default for AgentLoop {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AgentLoopResult {
    pub content: String,
    pub messages: Vec<LlmMessage>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub terminated_reason: Option<String>,
}
