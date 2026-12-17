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
use crate::loop_guard::{LoopCheck, LoopGuard};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

const MAX_TOOL_ITERATIONS: usize = 50;
/// Maximum size of a tool result before we truncate it. Defaults to 8KB which
/// is enough for most shell/file output while preventing context window bloat
/// from a single tool call.
const TOOL_RESULT_MAX_CHARS: usize = 8 * 1024;
const MAX_IDENTICAL_CALLS: usize = 5;
const DEFAULT_PERMISSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Tools that never modify the workspace: they run in parallel and need no
/// permission. `shell_command` is gated by its own internal Guardian.
const READ_TOOLS: &[&str] = &[
    "read_file", "nvim_read_file", "shell_command", "research", "skill", "nvim_get_diagnostics",
];
/// Read tools whose results may be served from the per-run read cache.
const CACHEABLE_TOOLS: &[&str] = &["read_file", "nvim_read_file"];
/// Tools that modify files and therefore require user permission.
const PERMISSION_TOOLS: &[&str] = &[
    "write_file", "replace_in_file", "nvim_replace_lines", "nvim_insert", "nvim_exec_command",
];

/// Result of handling one tool call: what goes back to the model.
#[derive(Debug, Clone)]
struct ToolOutcome {
    content: String,
    is_error: bool,
}

impl ToolOutcome {
    fn ok(content: String) -> Self {
        Self { content, is_error: false }
    }

    fn error(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: true }
    }
}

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
    /// How long to wait for the user to answer a tool permission request
    /// before auto-denying it.
    permission_timeout: std::time::Duration,
}

impl AgentLoop {
    #[must_use]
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
            permission_timeout: DEFAULT_PERMISSION_TIMEOUT,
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

    /// Enable `CriticAgent` validation with up to `max_retries` re-runs on failure.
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

    /// Wire a `CancellationToken` so the loop can be aborted externally
    /// (e.g. user closes the app, presses Esc, or a parent task is cancelled).
    /// The token is checked at the start of each iteration.
    pub fn with_cancel_token(mut self, token: CancellationToken) -> Self {
        self.cancel_token = Some(token);
        self
    }

    /// Cap the number of tool executions in one run (one user turn). When the
    /// cap is hit the loop stops calling tools and forces a final answer.
    #[must_use]
    pub fn with_tool_budget(self, max_executions: u32) -> Self {
        if let Ok(mut guard) = self.loop_guard.lock() {
            *guard = LoopGuard::new(10, 0.92, max_executions);
        }
        self
    }

    /// Override how long a permission request may wait for the user.
    #[must_use]
    pub fn with_permission_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.permission_timeout = timeout;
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
                    allowed.iter().map(std::string::String::as_str).collect();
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
        let mut terminated_reason: Option<String> = None;
        // The guard's tool budget is per run (= per user turn).
        if let Ok(mut guard) = self.loop_guard.lock() {
            guard.reset();
        }

        for iteration in 0..self.max_iterations {
            // Check cancellation token at the start of each iteration (Riesgo #1)
            if let Some(ref token) = self.cancel_token
                && token.is_cancelled() {
                    info!("AGENT_LOOP | cancelled at iter={}, accepting current content", iteration);
                    break;
                }

            if let Some(ref hook) = self.hook
                && let HookAction::Terminate { reason } = hook.on_start_iteration(iteration, &final_content, &[]) {
                    warn!("AGENT_LOOP | hook terminated at iteration={}: {}", iteration, reason);
                    break;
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
                tools: if tool_definitions.is_empty() { None } else { Some(tool_definitions.clone()) },
                tool_choice: None,
            thinking: true,
            };

            info!("AGENT_LOOP | iteration={} | msgs={} | tools={} | mode={:?}", iteration, chat_history.len() + work.len(), tool_definitions.len(), agent_mode);

            let stream = provider.generate_response_stream(&request).await?;

            let mut iteration_content = String::new();
            let mut iteration_tool_calls: Vec<NativeToolCall> = Vec::new();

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
            if let Some(_err) = partial_error
                && iteration_content.is_empty() && iteration_tool_calls.is_empty() {
                    return Err(LlmError::Transient("Stream error with no content or tool calls received".into()));
                }

            // ── CostGuard: check total token budget ──
            if let Some(budget) = self.max_total_tokens {
                let total = total_input_tokens + total_output_tokens;
                if total > budget {
                    warn!("AGENT_LOOP_BUDGET_EXCEEDED | total={} | budget={}", total, budget);
                    final_content = format!("[BudgetExceeded] Token budget exhausted ({total} > {budget}). Forcing final summary.");
                    if let Ok(summary) = Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await { final_content = summary; }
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

            // Give every call a unique id BEFORE recording the assistant
            // message, so each Tool result can reference exactly one call.
            for (idx, call) in iteration_tool_calls.iter_mut().enumerate() {
                if call.id.as_deref().is_none_or(str::is_empty) {
                    call.id = Some(format!("call_{iteration}_{idx}"));
                }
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
                    if let Ok(summary) = Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await { final_content = summary; }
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

            }
            // Reset counter when model actually uses tools
            text_only_count = 0;

            // ── Tool phase ──
            // Invariant: every call in the assistant message above gets exactly
            // one Tool message carrying its id, in call order, with nothing in
            // between. Harness feedback is collected in `guidance` and appended
            // after the results.
            let mut outcomes: Vec<Option<ToolOutcome>> =
                (0..iteration_tool_calls.len()).map(|_| None).collect();
            let mut guidance: Vec<String> = Vec::new();

            // Calls repeated MAX_IDENTICAL_CALLS times are not executed again.
            for (idx, call) in iteration_tool_calls.iter().enumerate() {
                let fp = Self::call_fingerprint(call);
                let count = call_history.entry(fp).and_modify(|c| *c += 1).or_insert(1);
                if *count >= MAX_IDENTICAL_CALLS {
                    warn!("AGENT_LOOP | repeated call blocked: {} called {} times with the same arguments", call.name, count);
                    outcomes[idx] = Some(ToolOutcome::error(format!(
                        "Not executed: you called '{}' {} times with the same arguments. STOP repeating this call. Use the results you already have, try a different approach, or tell the user what you found so far.",
                        call.name, count
                    )));
                }
            }

            info!("AGENT_LOOP | iteration={} | tool_calls={}", iteration, iteration_tool_calls.len());

            // Force plan output in PLAN mode after enough exploration iterations
            if agent_mode == AgentMode::Plan && iteration >= 5 {
                let has_plan_output = iteration_content.contains("Step 1")
                    || iteration_content.contains("step 1")
                    || iteration_content.contains("Plan:")
                    || iteration_content.contains("PLAN:");
                if !has_plan_output {
                    Self::push_tool_results(
                        work,
                        &iteration_tool_calls,
                        outcomes,
                        "Not executed: PLAN mode exploration limit reached.",
                    );
                    work.push(LlmMessage {
                        role: MessageRole::System,
                        content: "PLAN MODE: You have explored enough. STOP making tool calls. Now output ONLY a numbered plan. List each step with the EXACT file to modify and what to change. Do NOT re-read files or run more commands.".to_string(),
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    info!("AGENT_LOOP | plan mode force-stop at iteration={}", iteration);
                    if let Ok(summary) = Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await { final_content = summary; }
                    break;
                }
            }

            // Execute in call order: runs of consecutive read tools go in one
            // parallel batch; write tools run one at a time, with permission.
            let mut tool_budget_exceeded = false;
            let mut idx = 0;
            while idx < iteration_tool_calls.len() {
                if READ_TOOLS.contains(&iteration_tool_calls[idx].name.as_str()) {
                    let mut batch = Vec::new();
                    while idx < iteration_tool_calls.len()
                        && READ_TOOLS.contains(&iteration_tool_calls[idx].name.as_str())
                    {
                        if outcomes[idx].is_none() {
                            batch.push(idx);
                        }
                        idx += 1;
                    }
                    if !batch.is_empty() {
                        tool_budget_exceeded |= self.execute_read_batch(
                            &iteration_tool_calls,
                            &batch,
                            &mut outcomes,
                            &mut read_cache,
                            tool_executor,
                            allowed_tools,
                            event_tx,
                            &mut guidance,
                        ).await;
                    }
                } else {
                    if outcomes[idx].is_none() {
                        let (outcome, exceeded) = self.execute_write(
                            &iteration_tool_calls[idx],
                            tool_executor,
                            &tool_definitions,
                            allowed_tools,
                            event_tx,
                            tool_permissions.as_ref(),
                            &mut read_cache,
                            &mut guidance,
                        ).await;
                        outcomes[idx] = Some(outcome);
                        tool_budget_exceeded |= exceeded;
                    }
                    idx += 1;
                }
            }

            Self::push_tool_results(work, &iteration_tool_calls, outcomes, "Not executed.");
            for content in guidance {
                work.push(LlmMessage {
                    role: MessageRole::System,
                    content,
                    tool_call_id: None, tool_name: None, tool_calls: None,
                });
            }

            if tool_budget_exceeded {
                warn!("AGENT_LOOP_TOOL_BUDGET | per-turn tool execution limit reached at iteration={}, forcing final answer", iteration);
                terminated_reason = Some("ToolBudgetExceeded".to_string());
                if let Ok(summary) = Self::force_summary(provider, &chat_history.iter().chain(work.iter()).cloned().collect::<Vec<_>>(), event_tx).await { final_content = summary; }
                break;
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
                terminated_reason: terminated_reason.clone(),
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
                terminated_reason,
            })
        }
    }

    /// Key for the per-run read cache: tool name + full arguments.
    fn cache_key(call: &NativeToolCall) -> String {
        format!("{}:{}", call.name, serde_json::to_string(&call.arguments).unwrap_or_default())
    }

    /// Appends one Tool message per call, in order, each carrying its call id.
    /// Calls without an outcome get `missing` as an error result, so the
    /// assistant→tool sequence is always complete.
    fn push_tool_results(
        work: &mut Vec<LlmMessage>,
        calls: &[NativeToolCall],
        outcomes: Vec<Option<ToolOutcome>>,
        missing: &str,
    ) {
        for (call, outcome) in calls.iter().zip(outcomes) {
            let outcome = outcome.unwrap_or_else(|| ToolOutcome::error(missing));
            info!(
                "AGENT_TOOL_RESULT | id={} | tool={} | is_error={} | chars={}",
                call.id.as_deref().unwrap_or(""), call.name, outcome.is_error, outcome.content.len()
            );
            work.push(LlmMessage {
                role: MessageRole::Tool,
                content: outcome.content,
                tool_call_id: call.id.clone(),
                tool_name: Some(call.name.clone()),
                tool_calls: None,
            });
        }
    }

    /// Registers an executed call with the `LoopGuard`. Pushes feedback into
    /// `guidance` when a loop is detected; returns `true` when the per-turn
    /// tool budget is exhausted and the loop must stop.
    fn guard_tool_execution(&self, call: &NativeToolCall, output: &str, guidance: &mut Vec<String>) -> bool {
        let input = serde_json::to_string(&call.arguments).unwrap_or_default();
        let check = match self.loop_guard.lock() {
            Ok(mut guard) => guard.register(&call.name, &input, output, None),
            Err(_) => return false,
        };
        if check.is_loop() {
            warn!("AGENT_LOOP_GUARD | {} — {}", call.name, check.to_message());
            guidance.push(check.to_message());
        }
        matches!(check, LoopCheck::DepthExceeded { .. })
    }

    /// Runs a batch of read-only calls (`batch` = indices into `calls`)
    /// concurrently and stores one outcome per call. Returns `true` if the
    /// per-turn tool budget was exhausted.
    #[allow(clippy::too_many_arguments)]
    async fn execute_read_batch(
        &self,
        calls: &[NativeToolCall],
        batch: &[usize],
        outcomes: &mut [Option<ToolOutcome>],
        read_cache: &mut std::collections::HashMap<String, String>,
        tool_executor: &ToolExecutor,
        allowed_tools: &Option<Vec<String>>,
        event_tx: &mpsc::Sender<AppEvent>,
        guidance: &mut Vec<String>,
    ) -> bool {
        let _ = event_tx.send(AppEvent::SetToolActive(true)).await;
        let batch_start = std::time::Instant::now();

        // Serve cache hits instantly; execute the rest.
        let mut to_execute: Vec<usize> = Vec::new();
        for &i in batch {
            let call = &calls[i];
            let cached = CACHEABLE_TOOLS.contains(&call.name.as_str())
                .then(|| read_cache.get(&Self::cache_key(call)))
                .flatten();
            if let Some(content) = cached {
                info!("AGENT_LOOP_READ_CACHE_HIT | {}", call.name);
                let content = Self::truncate_tool_result(content);
                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                    tool_name: call.name.clone(),
                    output: content.clone(),
                    is_error: false,
                    duration_ms: 0,
                    diff: None,
                }).await;
                outcomes[i] = Some(ToolOutcome::ok(content));
            } else {
                to_execute.push(i);
            }
        }

        let mut budget_exceeded = false;
        if !to_execute.is_empty() {
            let requests: Vec<ToolRequest> = to_execute.iter()
                .map(|&i| ToolRequest {
                    tool_name: calls[i].name.clone(),
                    input: calls[i].arguments.clone(),
                })
                .collect();
            let allowed_slice: Option<Vec<Vec<String>>> = allowed_tools.as_ref().map(|v| vec![v.clone()]);
            // Results come back in request order, so they zip 1:1 with `to_execute`.
            let results = tool_executor.execute_parallel(requests, allowed_slice.as_deref()).await;
            let duration_ms = u64::try_from(batch_start.elapsed().as_millis()).unwrap_or(u64::MAX);

            let mut invalidate_cache = false;
            for (&i, (_, result)) in to_execute.iter().zip(results) {
                let call = &calls[i];
                let content = Self::truncate_tool_result(&result.output);
                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                    tool_name: call.name.clone(),
                    output: content.clone(),
                    is_error: result.is_error,
                    duration_ms,
                    diff: None,
                }).await;
                if !result.is_error && CACHEABLE_TOOLS.contains(&call.name.as_str()) {
                    read_cache.insert(Self::cache_key(call), result.output.clone());
                }
                // A shell command may have modified files: cached reads are stale.
                if call.name == "shell_command" {
                    invalidate_cache = true;
                }
                budget_exceeded |= self.guard_tool_execution(call, &result.output, guidance);
                outcomes[i] = Some(ToolOutcome { content, is_error: result.is_error });
            }
            if invalidate_cache {
                read_cache.clear();
            }
        }

        let _ = event_tx.send(AppEvent::SetToolActive(false)).await;
        budget_exceeded
    }

    /// Asks the user for permission to run `call`. Returns `None` if allowed,
    /// or the outcome to report to the model if not.
    async fn request_permission(
        &self,
        call: &NativeToolCall,
        tool_risk: RiskLevel,
        event_tx: &mpsc::Sender<AppEvent>,
        tool_permissions: Option<&std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>>,
    ) -> Option<ToolOutcome> {
        if let Some(perms) = tool_permissions {
            let verdict = perms.lock().await.check(&call.name, &tool_risk);
            match verdict {
                lazyllm_core::permissions::PermissionVerdict::Allow => return None,
                lazyllm_core::permissions::PermissionVerdict::Deny => {
                    return Some(ToolOutcome::error("Tool execution was blocked by permission policy."));
                }
                lazyllm_core::permissions::PermissionVerdict::Ask => {}
            }
        }

        let args_preview = serde_json::to_string(&call.arguments).unwrap_or_default();
        let short_preview = if args_preview.len() > 120 {
            format!("{}...", &args_preview[..args_preview.ceil_char_boundary(117)])
        } else {
            args_preview
        };
        let (tx, rx) = tokio::sync::oneshot::channel::<PermissionResponse>();
        if event_tx.send(AppEvent::RequestToolPermission {
            tool_name: call.name.clone(),
            args_preview: short_preview,
            risk_level: tool_risk,
            response_tx: tx,
        }).await.is_err() {
            // Nobody is listening: waiting would only burn the timeout.
            warn!("AGENT_PERMISSION_NO_HANDLER | tool={} | auto-denying", call.name);
            return Some(ToolOutcome::error("Tool execution denied: no permission handler is available."));
        }
        info!(
            "AGENT_PERMISSION_WAIT | tool={} | risk={:?} | waiting_for_user (max {}s)",
            call.name, tool_risk, self.permission_timeout.as_secs()
        );

        match tokio::time::timeout(self.permission_timeout, rx).await {
            Ok(Ok(response)) => {
                info!(
                    "AGENT_PERMISSION_RESOLVED | tool={} | allowed={} | remember={}",
                    call.name, response.allowed, response.remember
                );
                if response.remember
                    && let Some(perms) = tool_permissions {
                        let mut guard = perms.lock().await;
                        if response.allowed {
                            guard.allow_always(&call.name);
                        } else {
                            guard.deny_always(&call.name);
                        }
                    }
                if response.allowed {
                    None
                } else {
                    Some(ToolOutcome::error("Tool execution was denied by user."))
                }
            }
            Ok(Err(_)) => Some(ToolOutcome::error("Permission request was cancelled; tool not executed.")),
            Err(_) => {
                warn!("AGENT_LOOP | permission timeout ({}s), auto-denying {}", self.permission_timeout.as_secs(), call.name);
                Some(ToolOutcome::error(format!(
                    "Permission request timed out ({}s). Tool execution auto-denied.",
                    self.permission_timeout.as_secs()
                )))
            }
        }
    }

    /// Runs one write (or otherwise non-read) tool call, including permission
    /// and hooks. Returns its outcome and whether the tool budget ran out.
    #[allow(clippy::too_many_arguments)]
    async fn execute_write(
        &self,
        call: &NativeToolCall,
        tool_executor: &ToolExecutor,
        tool_definitions: &[ToolDefinition],
        allowed_tools: &Option<Vec<String>>,
        event_tx: &mpsc::Sender<AppEvent>,
        tool_permissions: Option<&std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>>,
        read_cache: &mut std::collections::HashMap<String, String>,
        guidance: &mut Vec<String>,
    ) -> (ToolOutcome, bool) {
        let tool_risk = tool_executor.find_tool(&call.name)
            .map_or(RiskLevel::High, |t| t.risk_level());

        let report_blocked = |outcome: ToolOutcome| async {
            let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                tool_name: call.name.clone(),
                output: outcome.content.clone(),
                is_error: true,
                duration_ms: 0,
                diff: None,
            }).await;
            (outcome, false)
        };

        if PERMISSION_TOOLS.contains(&call.name.as_str())
            && let Some(denied) = self.request_permission(call, tool_risk, event_tx, tool_permissions).await
        {
            return report_blocked(denied).await;
        }

        if let Some(ref hook) = self.hook {
            match hook.on_tool_call(&call.name, &call.arguments, tool_risk) {
                ToolHookAction::Skip { reason } => {
                    warn!("AGENT_LOOP | hook skipped {}: {}", call.name, reason);
                    return report_blocked(ToolOutcome::error(format!("Tool '{}' skipped: {reason}", call.name))).await;
                }
                ToolHookAction::Deny { reason } => {
                    return report_blocked(ToolOutcome::error(format!("Tool '{}' denied by hook: {reason}", call.name))).await;
                }
                ToolHookAction::Continue => {}
            }
        }

        let _ = event_tx.send(AppEvent::SetToolActive(true)).await;
        let tool_start = std::time::Instant::now();
        let allowed_list: Option<Vec<Vec<String>>> = allowed_tools.as_ref().map(|v| vec![v.clone()]);
        let result = tool_executor.execute_single(&call.name, call.arguments.clone(), allowed_list.as_deref()).await;
        let duration_ms = u64::try_from(tool_start.elapsed().as_millis()).unwrap_or(u64::MAX);
        let _ = event_tx.send(AppEvent::SetToolActive(false)).await;

        // The workspace may have changed: cached reads are stale.
        read_cache.clear();

        let (full_output, is_error) = match result {
            Some(r) => (r.output, r.is_error),
            None => {
                let available = tool_definitions.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
                (format!("Tool '{}' is not available. Available tools: {}", call.name, available), true)
            }
        };
        let content = Self::truncate_tool_result(&full_output);

        let diff = if (call.name == "write_file" || call.name == "replace_in_file") && !is_error {
            Self::git_diff(tool_executor.root_path(), call).await
        } else {
            None
        };

        let _ = event_tx.send(AppEvent::AgentLoopToolResult {
            tool_name: call.name.clone(),
            output: content.clone(),
            is_error,
            duration_ms,
            diff,
        }).await;

        let budget_exceeded = self.guard_tool_execution(call, &full_output, guidance);

        let content = match self.hook.as_ref().map(|h| h.on_tool_result(&call.name, &content, is_error, duration_ms)) {
            Some(ResultHookAction::Suppress) => "(tool output suppressed by hook)".to_string(),
            Some(ResultHookAction::Modify(m)) => m,
            Some(ResultHookAction::Continue) | None => content,
        };
        (ToolOutcome { content, is_error }, budget_exceeded)
    }

    /// `git diff` for the file a write tool touched, for the UI.
    async fn git_diff(root: &std::path::Path, call: &NativeToolCall) -> Option<String> {
        let path = call.arguments.get("path").or_else(|| call.arguments.get("file"))?.as_str()?;
        let output = tokio::process::Command::new("git")
            .arg("-C").arg(root)
            .args(["diff", "--no-color", "--", path])
            .output()
            .await
            .ok()?;
        let diff = String::from_utf8_lossy(&output.stdout).to_string();
        (!diff.trim().is_empty()).then_some(diff)
    }

    /// Compact the work history if it grows beyond `COMPACT_THRESHOLD`.
    /// Keeps the first `KEEP_RECENT` messages and replaces the older ones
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

        // Never split an assistant tool_call message from its Tool results:
        // move the cut back until the kept tail does not start with a Tool
        // message (orphaned results are rejected by strict providers).
        let mut drain_end = work.len() - KEEP_RECENT;
        while drain_end > 0 && work[drain_end].role == MessageRole::Tool {
            drain_end -= 1;
        }
        let to_compact = work[..drain_end].to_vec();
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
                Some(format!("{role}: {content_preview}"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        summary_messages.push(LlmMessage {
            role: MessageRole::User,
            content: format!("Conversation to summarize:\n\n{formatted}"),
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
                    if let Ok(chunk) = chunk_result
                        && !chunk.content.is_empty() {
                            buf.push_str(&chunk.content);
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
