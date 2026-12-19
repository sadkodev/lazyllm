use futures::StreamExt;
use tokio::sync::mpsc;
use tracing::{info, warn};

use lazyllm_llm::provider::LlmProvider;
use crate::tool_executor::ToolExecutor;
use lazyllm_core::llm::{LlmError, LlmMessage, LlmRequest, NativeToolCall, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::events::{AgentActivity, AppEvent, PermissionResponse};
use lazyllm_core::journal::{CallId, EventKind, FileChange, Journal, RunId};
use lazyllm_core::mode::AgentMode;
use lazyllm_core::permissions::ToolPermissions;
use crate::agent_hook::{AgentHook, HookAction, ChunkHookAction, ToolHookAction, ResultHookAction};
use crate::agents::critic::CriticAgent;
use crate::loop_guard::{LoopCheck, LoopGuard};
use lazyllm_core::model_profile::{HarnessPolicy, ModelProfile};
use lazyllm_core::tool::ToolResult;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

const MAX_TOOL_ITERATIONS: usize = 50;
/// Maximum size of a tool result before we truncate it. Defaults to 8KB which
/// is enough for most shell/file output while preventing context window bloat
/// from a single tool call.
const TOOL_RESULT_MAX_CHARS: usize = 8 * 1024;
const MAX_IDENTICAL_CALLS: usize = 5;
const DEFAULT_PERMISSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Harness-level tool that fans work out to parallel read-only sub-agents.
pub const DELEGATE_TOOL: &str = "delegate";
/// Tools a sub-agent may use: read-only by construction.
const SUBAGENT_TOOLS: &[&str] = &["read_file", "nvim_read_file", "shell_command", "nvim_get_diagnostics", "skill"];
const SUBAGENT_MAX_ITERATIONS: usize = 12;
const SUBAGENT_TOOL_BUDGET: u32 = 40;
const SUBAGENT_PROMPT: &str = "You are a read-only research sub-agent working for a coding agent. Investigate the task below with your tools (read files; read-only shell commands such as ls, grep, find, git log). Do not modify anything. Batch independent tool calls in one turn. Finish with a concise report of what you found, citing file paths and line numbers, and say what you could not determine. No preamble.";
const DELEGATE_HINT: &str = "For several independent investigations (e.g. understand modules A, B and C), call `delegate` ONCE with one task per question: each task runs as a parallel read-only sub-agent with its own context and returns a report.";
/// Read tools whose results may be served from the per-run read cache.
const CACHEABLE_TOOLS: &[&str] = &["read_file", "nvim_read_file"];
/// How a tool call touches the workspace; decides what may run concurrently.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Access {
    /// Reads a path (`None` = unknown/any path).
    Read(Option<String>),
    /// Writes a path (`None` = unknown/any path).
    Write(Option<String>),
    /// Must run alone (mutating shell commands, editor commands, unknown tools).
    Exclusive,
}

impl Access {
    fn of(call: &NativeToolCall) -> Self {
        let path = || {
            ["file", "path", "filepath", "filename"]
                .iter()
                .find_map(|k| call.arguments.get(*k).and_then(Value::as_str))
                .map(|p| p.trim().trim_start_matches("./").to_string())
        };
        match call.name.as_str() {
            "read_file" | "nvim_read_file" => Self::Read(path()),
            "nvim_get_diagnostics" | "skill" | "research" | DELEGATE_TOOL => Self::Read(None),
            "shell_command" => {
                let cmd = call.arguments.get("command").and_then(Value::as_str).unwrap_or("");
                if lazyllm_core::shell_effect::is_read_only_command(cmd) {
                    Self::Read(None)
                } else {
                    Self::Exclusive
                }
            }
            "write_file" | "replace_in_file" => Self::Write(path()),
            _ => Self::Exclusive,
        }
    }

    fn mutates(&self) -> bool {
        !matches!(self, Self::Read(_))
    }

    fn conflicts(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Exclusive, _) | (_, Self::Exclusive) => true,
            (Self::Read(_), Self::Read(_)) => false,
            (Self::Write(a), Self::Read(b) | Self::Write(b)) | (Self::Read(b), Self::Write(a)) => {
                a.is_none() || b.is_none() || a == b
            }
        }
    }
}

/// Everything tool execution needs from the current run.
#[derive(Clone, Copy)]
struct ToolCtx<'a> {
    provider: &'a dyn LlmProvider,
    tool_executor: &'a ToolExecutor,
    tool_definitions: &'a [ToolDefinition],
    allowed_tools: &'a Option<Vec<String>>,
    event_tx: &'a mpsc::Sender<AppEvent>,
    tool_permissions: Option<&'a Arc<tokio::sync::Mutex<ToolPermissions>>>,
    profile: &'a ModelProfile,
    policy: HarnessPolicy,
    /// Plan/Explore modes and sub-agents: shell limited to read-only commands.
    read_only: bool,
    /// Journal run this call belongs to (when the loop has a journal).
    run: Option<RunId>,
}

/// Tools whose effect on a file is captured as a journal `FileChanged`.
const FILE_WRITE_TOOLS: &[&str] = &["write_file", "replace_in_file"];

/// A file's state just before a write tool ran.
struct Snapshot {
    /// Workspace-relative when inside the workspace.
    rel: std::path::PathBuf,
    abs: std::path::PathBuf,
    content: Option<Vec<u8>>,
}

/// Bookkeeping that travels with one tool call from start to result.
#[derive(Default)]
struct CallRecord {
    id: Option<CallId>,
    /// Files the call may change, as they were before it ran.
    before: Vec<Snapshot>,
}

/// Files a mutating shell command may touch are snapshotted up to these
/// limits (count, bytes each); larger files are skipped, not truncated.
const SHELL_SNAPSHOT_MAX_FILES: usize = 16;
const SHELL_SNAPSHOT_MAX_BYTES: u64 = 1024 * 1024;

/// Old tool output (chars) this turn may accumulate before it is compacted:
/// about a third of the context window (~4 chars per token), at least 12K.
fn compact_threshold_chars(context_limit_tokens: usize) -> usize {
    (context_limit_tokens.max(4096) * 4 / 3).max(12_000)
}

/// Size of this turn's messages (chars) above which the oldest are replaced
/// by a model-written summary: ~60% of the context window.
fn summarize_threshold_chars(context_limit_tokens: usize) -> usize {
    context_limit_tokens.max(4096) * 4 * 6 / 10
}

/// Repeated-call warnings tolerated in one run before the loop is stopped.
const MAX_LOOP_STRIKES: usize = 3;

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
    /// Model profile; resolved from the provider when not set explicitly.
    profile: Option<ModelProfile>,
    /// Compares each request with the previous one (prompt-cache reuse).
    /// Shared across turns by the chat service; sub-agents have none.
    prefix_meter: Option<Arc<Mutex<lazyllm_core::prompt_reuse::PrefixMeter>>>,
    /// Whether this loop may expose `delegate` (false for sub-agents).
    delegation_enabled: bool,
    read_only: bool,
    /// Loop warnings + blocked repeats in the current run. At
    /// `MAX_LOOP_STRIKES` the model is stuck and must answer without tools.
    loop_strikes: AtomicUsize,
    /// Files the model has seen this run (read, written, edited or named in a
    /// shell command). `write_file` may not overwrite an unseen file.
    seen_files: Mutex<std::collections::HashSet<std::path::PathBuf>>,
    /// Per-run tool result size limit, set from the model policy.
    tool_result_max_chars: AtomicUsize,
    /// Session journal: runs, tool calls and file changes are recorded here.
    journal: Option<Arc<Journal>>,
    /// For a sub-agent: the parent's run (no run of its own is recorded)
    /// and the sub-agent's number.
    parent_run: Option<(RunId, u8)>,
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
            profile: None,
            prefix_meter: None,
            delegation_enabled: true,
            read_only: false,
            loop_strikes: AtomicUsize::new(0),
            seen_files: Mutex::new(std::collections::HashSet::new()),
            tool_result_max_chars: AtomicUsize::new(TOOL_RESULT_MAX_CHARS),
            journal: None,
            parent_run: None,
        }
    }

    /// Record runs, tool calls and file changes in `journal`.
    #[must_use]
    pub fn with_journal(mut self, journal: Arc<Journal>) -> Self {
        self.journal = Some(journal);
        self
    }

    /// Sub-agent `label` working inside the parent's `run`.
    #[must_use]
    fn inside_run(mut self, journal: Option<Arc<Journal>>, run: Option<RunId>, label: u8) -> Self {
        self.journal = journal;
        self.parent_run = run.map(|r| (r, label));
        self
    }

    /// Measure prompt-cache reuse of every request with this meter.
    #[must_use]
    pub fn with_prefix_meter(mut self, meter: Arc<Mutex<lazyllm_core::prompt_reuse::PrefixMeter>>) -> Self {
        self.prefix_meter = Some(meter);
        self
    }

    /// Use this model profile instead of asking the provider.
    #[must_use]
    pub fn with_profile(mut self, profile: ModelProfile) -> Self {
        self.profile = Some(profile);
        self
    }

    /// Allow or forbid the `delegate` tool (sub-agents never delegate).
    #[must_use]
    pub fn with_delegation(mut self, enabled: bool) -> Self {
        self.delegation_enabled = enabled;
        self
    }

    /// Forbid workspace changes regardless of mode: shell commands must be
    /// read-only. Used for sub-agents.
    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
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

    fn truncate_tool_result(&self, content: &str) -> String {
        let limit = self.tool_result_max_chars.load(Ordering::Relaxed);
        if content.len() <= limit {
            return content.to_string();
        }
        // Keep the head and the tail: errors, totals and "how to read more"
        // hints are usually at the end.
        let head_end = content.floor_char_boundary(limit * 2 / 3);
        let tail_start = content.ceil_char_boundary(content.len() - limit / 3);
        format!(
            "{}\n\n[TRUNCATED: {} of {} bytes omitted here. Narrow the query (grep -n, a line range, head/tail) to see that part.]\n\n{}",
            &content[..head_end],
            tail_start - head_end,
            content.len(),
            &content[tail_start..]
        )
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

        // Model-aware policy: thinking, parallelism, delegation, result size.
        let profile = match &self.profile {
            Some(p) => p.clone(),
            None => provider.model_profile().await,
        };
        let policy = profile.policy();
        self.tool_result_max_chars.store(policy.tool_result_max_chars, Ordering::Relaxed);
        let mut tool_definitions = tool_definitions;
        let delegation = policy.delegation && self.delegation_enabled && !tool_definitions.is_empty();
        if delegation {
            tool_definitions.push(Self::delegate_definition(policy.max_subagents));
        }
        let mut operating_hint = profile.operating_hint().to_string();
        if delegation {
            operating_hint.push('\n');
            operating_hint.push_str(DELEGATE_HINT);
        }
        info!(
            "AGENT_PROFILE | model={} | tier={} | thinking={} | parallel={} | delegation={} | result_max={}",
            profile.name, profile.tier, policy.thinking, policy.max_parallel_tools, delegation, policy.tool_result_max_chars
        );
        let compact_threshold = compact_threshold_chars(provider.get_context_limit());
        let summarize_threshold = summarize_threshold_chars(provider.get_context_limit());
        // Set when a thinking response came back empty: answer without it.
        let mut thinking_disabled = false;

        let mut final_content = String::new();
        let mut total_input_tokens: u64 = 0;
        // Prompt size of the first and the latest model call, so the token
        // budget measures what the loop added, not the context it re-sends.
        let mut first_prompt_tokens: Option<u64> = None;
        let mut last_prompt_tokens: u64 = 0;
        let mut total_output_tokens: u64 = 0;
        let mut call_history: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut text_only_count: usize = 0; // iterations without real tool calls
        
        // File read cache: path -> (content, iteration_seen)
        // Prevents the model from re-reading the same file when it already has the full content
        let mut read_cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut terminated_reason: Option<String> = None;
        // PLAN exploration budget: model calls whose tools actually ran. A
        // call whose tools were all refused (read-only guard, repeats) is the
        // model correcting itself and does not use the budget.
        let mut explore_spent: usize = 0;
        // The guard's tool budget is per run (= per user turn).
        if let Ok(mut guard) = self.loop_guard.lock() {
            guard.reset();
        }
        self.loop_strikes.store(0, Ordering::Relaxed);
        if let Ok(mut seen) = self.seen_files.lock() {
            seen.clear();
        }
        let run_id = self.journal_run_start(&profile.name, agent_mode, chat_history);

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

            Self::compact_work(work, compact_threshold);

            let request = LlmRequest {
                messages: Self::request_messages(chat_history, work, &operating_hint),
                max_tokens: self.max_tokens_per_iteration,
                temperature: 0.3,
                tools: if tool_definitions.is_empty() { None } else { Some(tool_definitions.clone()) },
                tool_choice: None,
                thinking: policy.thinking && !thinking_disabled,
            };

            info!("AGENT_LOOP | iteration={} | msgs={} | tools={} | mode={:?}", iteration, chat_history.len() + work.len(), tool_definitions.len(), agent_mode);

            let reuse = self.prefix_meter.as_ref().and_then(|meter| {
                meter.lock().ok()?.measure(&profile.name, &request.messages)
            });
            if let Some(r) = reuse {
                info!(
                    "PROMPT_REUSE | iteration={} | reused={} | total={} | pct={} | changed_at={:?}",
                    iteration, r.reused, r.total, r.percent(), r.changed_at
                );
            }

            let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::ModelCall {
                iteration,
                messages: request.messages.len(),
                tools: tool_definitions.len(),
                thinking: request.thinking,
                reuse,
            })).await;

            let stream = provider.generate_response_stream(&request).await?;

            let mut iteration_content = String::new();
            let mut iteration_tool_calls: Vec<NativeToolCall> = Vec::new();
            let mut thinking_chars: usize = 0;
            let mut finish_reason: Option<String> = None;
            let (mut prompt_tokens, mut cached_tokens, mut prompt_ms) = (None, None, None);

            let stream = Box::pin(stream);
            tokio::pin!(stream);
            let mut partial_error = None;
            // Cancellation must also interrupt a stalled stream, not only be
            // checked between iterations: otherwise Esc does nothing until
            // the provider sends more data.
            let mut cancelled = false;
            loop {
                let next = match self.cancel_token.as_ref() {
                    Some(token) => tokio::select! {
                        biased;
                        () = token.cancelled() => {
                            cancelled = true;
                            None
                        }
                        n = stream.next() => n,
                    },
                    None => stream.next().await,
                };
                let Some(chunk_result) = next else { break };
                match chunk_result {
                    Ok(chunk) => {
                        if !chunk.thinking.is_empty() {
                            thinking_chars += chunk.thinking.len();
                            let _ = event_tx.send(AppEvent::LlmThinkingChunk(chunk.thinking.clone())).await;
                        }
                        if chunk.finish_reason.is_some() {
                            finish_reason.clone_from(&chunk.finish_reason);
                        }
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
                            last_prompt_tokens = inp;
                            first_prompt_tokens.get_or_insert(inp);
                            prompt_tokens = Some(inp);
                        }
                        cached_tokens = chunk.cached_tokens.or(cached_tokens);
                        prompt_ms = chunk.prompt_ms.or(prompt_ms);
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

            if cancelled {
                info!("AGENT_LOOP | cancelled mid-stream at iter={}", iteration);
                let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Note(
                    "cancelled — stream closed".into(),
                ))).await;
                if !iteration_content.is_empty() {
                    final_content = iteration_content;
                }
                break;
            }

            if prompt_tokens.is_some() || prompt_ms.is_some() {
                info!(
                    "PROMPT_CACHE_REAL | iteration={} | prompt_tokens={} | cached_tokens={} | prompt_ms={}",
                    iteration,
                    prompt_tokens.unwrap_or(0),
                    cached_tokens.map_or_else(|| "-".to_string(), |c| c.to_string()),
                    prompt_ms.map_or_else(|| "-".to_string(), |m| m.to_string()),
                );
            }
            let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::ModelDone {
                iteration,
                finish_reason: finish_reason.clone(),
                content_chars: iteration_content.chars().count(),
                thinking_chars,
                tool_calls: iteration_tool_calls.len(),
                prompt_tokens,
                cached_tokens,
                prompt_ms,
            })).await;

            // Stream error with nothing recovered — fatal
            if let Some(_err) = partial_error
                && iteration_content.is_empty() && iteration_tool_calls.is_empty() {
                    return Err(LlmError::Transient("Stream error with no content or tool calls received".into()));
                }

            // The model spent its whole budget reasoning and produced nothing:
            // retry this turn without thinking instead of returning empty.
            if iteration_content.trim().is_empty() && iteration_tool_calls.is_empty() && thinking_chars > 0 && !thinking_disabled {
                warn!(
                    "AGENT_LOOP_EMPTY_AFTER_THINKING | iteration={} | thinking_chars={} | finish={:?} | retrying without thinking",
                    iteration, thinking_chars, finish_reason
                );
                thinking_disabled = true;
                let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Note(
                    "only reasoning, no answer — retrying without thinking".into(),
                ))).await;
                continue;
            }

            // ── CostGuard: token budget ──
            // Counts what the loop itself spent: generated tokens plus the
            // context it grew (tool results). Re-sending the same prompt on
            // every call is not new spending; counting it made a large
            // conversation or an @file exhaust the budget after two calls.
            if let Some(budget) = self.max_total_tokens {
                let grown = last_prompt_tokens.saturating_sub(first_prompt_tokens.unwrap_or(last_prompt_tokens));
                let spent = total_output_tokens + grown;
                if spent > budget {
                    warn!("AGENT_LOOP_BUDGET_EXCEEDED | spent={} | budget={} | total_in={}", spent, budget, total_input_tokens);
                    let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Note(format!(
                        "token budget exhausted ({spent} > {budget}) — forcing a final summary"
                    )))).await;
                    final_content = format!("[BudgetExceeded] Token budget exhausted ({spent} > {budget}). Forcing final summary.");
                    if let Ok(summary) = Self::force_summary(provider, Self::request_messages(chat_history, work, &operating_hint), &tool_definitions, policy.thinking && !thinking_disabled, event_tx).await { final_content = summary; }
                    // Leave through the common exit so the UI gets its
                    // end-of-response event (returning here left it waiting).
                    terminated_reason = Some("BudgetExceeded".to_string());
                    break;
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

            if !iteration_tool_calls.is_empty() {
                let calls = iteration_tool_calls
                    .iter()
                    .map(|c| (c.name.clone(), args_preview(&c.arguments)))
                    .collect();
                let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::ToolCalls(calls))).await;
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
                // Merely naming a tool is not simulating it: an answer that
                // explains "the read_file call was blocked" is legitimate.
                let has_fake_output = iteration_content.contains("Output:")
                    || iteration_content.contains("output:");
                let simulates = iteration_content.contains("$ ")
                    || iteration_content.contains("```bash")
                    || iteration_content.contains("```sh")
                    || iteration_content.contains("```shell")
                    || (iteration_content.contains("```") && iteration_content.contains("tree"))
                    || (iteration_content.contains("# ") && has_fake_output)
                    || (has_fake_output && (iteration_content.contains("ls") || iteration_content.contains("cat") || iteration_content.contains("find") || iteration_content.contains("pwd") || iteration_content.contains("grep") || iteration_content.contains("echo")));
                
                // Only meaningful when the model actually has tools to call;
                // in CHAT mode a code block is just a normal answer.
                if simulates && !tool_definitions.is_empty() {
                    text_only_count += 1;
                    warn!("AGENT_LOOP_SIMULATION | iter={} | count={} | model wrote pseudo-commands instead of tool calls", iteration, text_only_count);
                    
                    // Inject a correction. Don't break the loop — let the model try again.
                    // This is more agentic: the model gets feedback, not termination.
                    if text_only_count <= 2 {
                        let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Retract(
                            "wrote commands as text instead of calling tools — retrying".into(),
                        ))).await;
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
                    if let Ok(summary) = Self::force_summary(provider, Self::request_messages(chat_history, work, &operating_hint), &tool_definitions, policy.thinking && !thinking_disabled, event_tx).await { final_content = summary; }
                    break;
                } else {
                    // Sub-fix A: when the model responds with text but no tool calls
                    // in coding mode, give it one more chance before giving up.
                    //
                    // Before: terminate immediately. The user got a vague text response.
                    // After: inject a system reminder listing available tools, continue
                    // the loop. After 2 such reminders, accept the text response
                    // (prevents infinite loops and respects CHAT mode behavior).
                    // A substantive answer is accepted as is: re-asking made
                    // the model answer twice ("this is purely conversational…").
                    // Only a short reply ("I'll read the file.") is nudged.
                    const NUDGE_MAX_CHARS: usize = 400;
                    let substantive = iteration_content.trim().chars().count() > NUDGE_MAX_CHARS;
                    if agent_mode == AgentMode::None || iteration >= 1 || substantive {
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
                    let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Retract(
                        "short reply without tool calls — asking the model to act".into(),
                    ))).await;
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
                    self.loop_strikes.fetch_add(1, Ordering::Relaxed);
                    outcomes[idx] = Some(ToolOutcome::error(format!(
                        "Not executed: you called '{}' {} times with the same arguments. STOP repeating this call. Use the results you already have, try a different approach, or tell the user what you found so far.",
                        call.name, count
                    )));
                }
            }

            info!("AGENT_LOOP | iteration={} | tool_calls={}", iteration, iteration_tool_calls.len());

            // Force plan output in PLAN mode after enough exploration iterations
            if agent_mode == AgentMode::Plan && explore_spent >= policy.plan_explore_calls {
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
                        content: "PLAN MODE: You have explored enough. STOP making tool calls. If the user asked a question, answer it now from what you have read. If they asked for a change, output a numbered plan (Step 1, Step 2, ...) with the EXACT file to modify and what to change. Do NOT re-read files or run more commands.".to_string(),
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    info!("AGENT_LOOP | plan mode force-stop at iteration={}", iteration);
                    let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Note(format!(
                        "PLAN mode exploration limit ({} model calls) — answering with what was read",
                        policy.plan_explore_calls
                    )))).await;
                    if let Ok(summary) = Self::force_summary(provider, Self::request_messages(chat_history, work, &operating_hint), &tool_definitions, policy.thinking && !thinking_disabled, event_tx).await { final_content = summary; }
                    break;
                }
            }

            let ctx = ToolCtx {
                provider,
                tool_executor,
                tool_definitions: &tool_definitions,
                allowed_tools,
                event_tx,
                tool_permissions: tool_permissions.as_ref(),
                profile: &profile,
                policy,
                read_only: agent_mode.is_read_only() || self.read_only,
                run: run_id,
            };
            let tool_budget_exceeded = self
                .execute_tool_calls(&iteration_tool_calls, &mut outcomes, &mut read_cache, &mut guidance, ctx)
                .await;

            let refused = |o: &ToolOutcome| o.content.starts_with("BLOCKED") || o.content.starts_with("Not executed");
            if outcomes.iter().flatten().any(|o| !refused(o)) {
                explore_spent += 1;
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
                if let Ok(summary) = Self::force_summary(provider, Self::request_messages(chat_history, work, &operating_hint), &tool_definitions, policy.thinking && !thinking_disabled, event_tx).await { final_content = summary; }
                break;
            }

            // The model keeps cycling through calls it has already made: more
            // warnings won't help, so take the tools away and ask for the answer.
            let strikes = self.loop_strikes.load(Ordering::Relaxed);
            if strikes >= MAX_LOOP_STRIKES {
                warn!("AGENT_LOOP_STUCK | {} loop strikes at iteration={}, forcing final answer", strikes, iteration);
                terminated_reason = Some("LoopDetected".to_string());
                if let Ok(summary) = Self::force_summary(provider, Self::request_messages(chat_history, work, &operating_hint), &tool_definitions, policy.thinking && !thinking_disabled, event_tx).await { final_content = summary; }
                break;
            }

            // Compact history if it has grown too large (Riesgo #6).
            self.compact_history_if_needed(work, provider, event_tx, summarize_threshold).await;

            // If we hit the absolute iteration ceiling, accept whatever content
            // we have. The user can ask the model to continue if needed.
            // This is more agentic than forcing a summary.

            if iteration == self.max_iterations - 1 {
                info!("AGENT_LOOP | max_iterations reached ({}), accepting current content", self.max_iterations);
                let _ = event_tx.send(AppEvent::AgentActivity(AgentActivity::Note(format!(
                    "max iterations reached ({})", self.max_iterations
                )))).await;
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

        if let (Some(journal), Some(run), None) = (&self.journal, run_id, self.parent_run) {
            journal.append(EventKind::RunFinished {
                run,
                reason: terminated_reason.clone(),
                input_tokens: u32::try_from(total_input_tokens).unwrap_or(u32::MAX),
                output_tokens: u32::try_from(total_output_tokens).unwrap_or(u32::MAX),
            });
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

    /// The file a `cache_key` reads, normalised like `Access::of`.
    fn cached_path(key: &str) -> Option<String> {
        let (_, json) = key.split_once(':')?;
        let args: Value = serde_json::from_str(json).ok()?;
        ["file", "path", "filepath", "filename"]
            .iter()
            .find_map(|k| args.get(*k).and_then(Value::as_str))
            .map(|p| p.trim().trim_start_matches("./").to_string())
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
            self.loop_strikes.fetch_add(1, Ordering::Relaxed);
            warn!("AGENT_LOOP_GUARD | {} — {}", call.name, check.to_message());
            guidance.push(check.to_message());
        }
        matches!(check, LoopCheck::DepthExceeded { .. })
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

    /// Chat history plus work messages, with the model's operating hint
    /// appended to the system prompt (never persisted).
    /// Shrinks this turn's old tool results so the context does not grow
    /// without bound. Runs only once their size passes `threshold`, and then
    /// shrinks all of them at once: rewriting a message invalidates the
    /// runtime's prompt cache from that point on, so doing it rarely and in
    /// one go keeps most requests append-only. The last messages stay whole.
    fn compact_work(work: &mut [LlmMessage], threshold: usize) {
        const KEEP_LAST: usize = 6;
        const COMPACT_ABOVE: usize = 200;
        let keep_from = work.len().saturating_sub(KEEP_LAST);
        let pending: usize = work[..keep_from]
            .iter()
            .filter(|m| m.role == MessageRole::Tool && m.content.len() > COMPACT_ABOVE)
            .map(|m| m.content.len())
            .sum();
        if pending <= threshold {
            return;
        }
        info!("AGENT_COMPACT | tool_chars={pending} | threshold={threshold}");
        for msg in &mut work[..keep_from] {
            if msg.role == MessageRole::Tool && msg.content.len() > COMPACT_ABOVE {
                let summary = &msg.content[..msg.content.ceil_char_boundary(150)];
                msg.content = format!("{}... [{} chars total, truncated]", summary, msg.content.len());
            }
        }
    }

    fn request_messages(chat_history: &[LlmMessage], work: &[LlmMessage], hint: &str) -> Vec<LlmMessage> {
        let mut messages: Vec<LlmMessage> = Vec::with_capacity(chat_history.len() + work.len() + 1);
        messages.extend_from_slice(chat_history);
        if !hint.is_empty() {
            match messages.first_mut() {
                Some(first) if first.role == MessageRole::System => {
                    first.content.push_str("\n\n");
                    first.content.push_str(hint);
                }
                _ => messages.insert(0, LlmMessage {
                    role: MessageRole::System,
                    content: hint.to_string(),
                    tool_call_id: None, tool_name: None, tool_calls: None,
                }),
            }
        }
        messages.extend_from_slice(work);
        messages
    }

    fn delegate_definition(max_subagents: usize) -> ToolDefinition {
        ToolDefinition {
            name: DELEGATE_TOOL.to_string(),
            description: format!(
                "Run up to {max_subagents} independent read-only investigations IN PARALLEL as sub-agents. Each sub-agent gets its own fresh context, can read files and run read-only shell commands, and returns a concise report. Use it to explore several modules or questions at once."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "tasks": {
                        "type": "array",
                        "description": "One entry per independent investigation.",
                        "maxItems": max_subagents,
                        "items": {
                            "type": "object",
                            "properties": {
                                "goal": { "type": "string", "description": "What the sub-agent must find out." },
                                "context": { "type": "string", "description": "Optional hints: files, symbols, constraints." }
                            },
                            "required": ["goal"]
                        }
                    }
                },
                "required": ["tasks"]
            }),
        }
    }

    /// Accepts `{"tasks": [{"goal", "context"?} | "goal", ...]}` or a single
    /// `{"goal": ...}`. Returns `(goal, context)` pairs.
    fn parse_delegate_tasks(arguments: &Value) -> Vec<(String, String)> {
        let item = |v: &Value| -> Option<(String, String)> {
            if let Some(goal) = v.as_str() {
                return Some((goal.to_string(), String::new()));
            }
            let goal = ["goal", "task", "description", "prompt", "query", "question"]
                .iter()
                .find_map(|k| v.get(*k).and_then(Value::as_str))?;
            let context = v.get("context").and_then(Value::as_str).unwrap_or("");
            Some((goal.to_string(), context.to_string()))
        };
        let tasks: Vec<(String, String)> = match arguments.get("tasks") {
            Some(Value::Array(items)) => items.iter().filter_map(item).collect(),
            // Some models send the array JSON-encoded as a string.
            Some(Value::String(encoded)) => serde_json::from_str::<Value>(encoded)
                .ok()
                .and_then(|v| v.as_array().map(|a| a.iter().filter_map(item).collect()))
                .unwrap_or_default(),
            _ => item(arguments).into_iter().collect(),
        };
        tasks.into_iter().filter(|(goal, _)| !goal.trim().is_empty()).collect()
    }

    /// Splits pending calls into waves: calls in one wave run concurrently;
    /// a call that conflicts with anything in the current wave starts the
    /// next one, so dependent calls keep their order.
    fn plan_waves(calls: &[NativeToolCall], pending: &[usize]) -> Vec<Vec<usize>> {
        let mut waves: Vec<Vec<usize>> = Vec::new();
        let mut current: Vec<(usize, Access)> = Vec::new();
        for &i in pending {
            let access = Access::of(&calls[i]);
            if current.iter().any(|(_, a)| a.conflicts(&access)) {
                waves.push(current.drain(..).map(|(idx, _)| idx).collect());
            }
            current.push((i, access));
        }
        if !current.is_empty() {
            waves.push(current.into_iter().map(|(idx, _)| idx).collect());
        }
        waves
    }

    /// Executes this turn's tool calls and stores one outcome per call.
    ///
    /// 1. Sequential pre-pass in call order: read-cache hits, permission
    ///    requests (all asked up front) and `on_tool_call` hooks.
    /// 2. Remaining calls run in dependency-ordered waves, each wave with up
    ///    to `policy.max_parallel_tools` calls in flight.
    /// 3. Results are post-processed in call order.
    ///
    /// Returns `true` when the per-turn tool budget was exhausted.
    /// Path argument of a file tool call, resolved inside the workspace.
    fn call_path(call: &NativeToolCall, root: &std::path::Path) -> Option<std::path::PathBuf> {
        let raw = ["file", "path", "filepath", "filename", "file_path"]
            .iter()
            .find_map(|k| call.arguments.get(*k).and_then(Value::as_str))?;
        lazyllm_core::sandbox::Sandbox::resolve_safe_path(root, raw.trim()).ok()
    }

    /// Records the files a successful call showed to the model.
    fn mark_seen(&self, call: &NativeToolCall, root: &std::path::Path) {
        let Ok(mut seen) = self.seen_files.lock() else { return };
        match call.name.as_str() {
            "read_file" | "nvim_read_file" | "write_file" | "replace_in_file" => {
                if let Some(p) = Self::call_path(call, root) {
                    seen.insert(p);
                }
            }
            "shell_command" => {
                let cmd = call.arguments.get("command").and_then(Value::as_str).unwrap_or("");
                for word in cmd.split(|c: char| c.is_whitespace() || "'\"|;&<>".contains(c)) {
                    if !word.is_empty() && !word.starts_with('-')
                        && let Ok(p) = lazyllm_core::sandbox::Sandbox::resolve_safe_path(root, word)
                        && p.is_file()
                    {
                        seen.insert(p);
                    }
                }
            }
            _ => {}
        }
    }

    /// `write_file` replaces the whole file: refuse it for an existing file the
    /// model has not looked at, so its current content isn't silently lost.
    fn blind_overwrite(&self, call: &NativeToolCall, root: &std::path::Path, seen_in_batch: &std::collections::HashSet<std::path::PathBuf>) -> Option<String> {
        if call.name != "write_file" {
            return None;
        }
        let path = Self::call_path(call, root)?;
        if !path.is_file() || seen_in_batch.contains(&path) {
            return None;
        }
        if self.seen_files.lock().is_ok_and(|s| s.contains(&path)) {
            return None;
        }
        let shown = path.strip_prefix(root.canonicalize().unwrap_or_else(|_| root.to_path_buf())).unwrap_or(&path).display().to_string();
        Some(format!(
            "BLOCKED: {shown} already exists and you have not read it in this task; write_file would replace all of its content. \
             Read it first with read_file, or use replace_in_file to change only part of it."
        ))
    }

    /// In a read-only context, a shell command that may modify the workspace
    /// is refused before it runs.
    fn read_only_violation(call: &NativeToolCall, read_only: bool) -> Option<String> {
        if !read_only || call.name != "shell_command" {
            return None;
        }
        let command = call.arguments.get("command").and_then(Value::as_str).unwrap_or("");
        let reason = lazyllm_core::shell_effect::read_only_verdict(command).err()?;
        Some(format!(
            "BLOCKED (read-only mode): {reason}. Nothing in this command was run. \
             Chaining with &&, |, ; and for/if/while is fine when every part only reads \
             (ls, cat, grep, rg, find, git log/show/diff/status/branch, …). \
             Fix that part and run it again; describe changes in your answer instead of making them."
        ))
    }

    async fn execute_tool_calls(
        &self,
        calls: &[NativeToolCall],
        outcomes: &mut [Option<ToolOutcome>],
        read_cache: &mut std::collections::HashMap<String, String>,
        guidance: &mut Vec<String>,
        ctx: ToolCtx<'_>,
    ) -> bool {
        let mut mutated_earlier = false;
        let root = ctx.tool_executor.root_path().to_path_buf();
        let mut seen_in_batch = std::collections::HashSet::new();
        for (i, call) in calls.iter().enumerate() {
            let access = Access::of(call);
            if CACHEABLE_TOOLS.contains(&call.name.as_str())
                && let Some(p) = Self::call_path(call, &root)
            {
                seen_in_batch.insert(p);
            }
            if outcomes[i].is_some() {
                mutated_earlier |= access.mutates();
                continue;
            }
            // Cache hit — unless an earlier call this turn may change the file.
            if !mutated_earlier && CACHEABLE_TOOLS.contains(&call.name.as_str())
                && let Some(content) = read_cache.get(&Self::cache_key(call))
            {
                info!("AGENT_LOOP_READ_CACHE_HIT | {}", call.name);
                // Re-reading unchanged content is a loop signal too.
                let _ = self.guard_tool_execution(call, content, guidance);
                let content = self.truncate_tool_result(content);
                let rec = self.begin_call(call, ctx).await;
                self.emit_tool_result(ctx, call, rec, &content, false, 0).await;
                outcomes[i] = Some(ToolOutcome::ok(content));
                continue;
            }
            mutated_earlier |= access.mutates();

            if let Some(msg) = self.blind_overwrite(call, &root, &seen_in_batch) {
                warn!("AGENT_BLIND_OVERWRITE_BLOCK | {}", msg);
                let rec = self.begin_call(call, ctx).await;
                self.emit_tool_result(ctx, call, rec, &msg, true, 0).await;
                outcomes[i] = Some(ToolOutcome::error(msg));
                continue;
            }

            if let Some(msg) = Self::read_only_violation(call, ctx.read_only) {
                warn!("AGENT_READ_ONLY_BLOCK | {}", msg);
                let rec = self.begin_call(call, ctx).await;
                self.emit_tool_result(ctx, call, rec, &msg, true, 0).await;
                outcomes[i] = Some(ToolOutcome::error(msg));
                continue;
            }

            let tool_risk = ctx.tool_executor.find_tool(&call.name).map_or(RiskLevel::High, |t| t.risk_level());
            if PERMISSION_TOOLS.contains(&call.name.as_str())
                && let Some(denied) = self.request_permission(call, tool_risk, ctx.event_tx, ctx.tool_permissions).await
            {
                let rec = self.begin_call(call, ctx).await;
                self.emit_tool_result(ctx, call, rec, &denied.content, true, 0).await;
                outcomes[i] = Some(denied);
                continue;
            }
            if let Some(ref hook) = self.hook {
                let blocked = match hook.on_tool_call(&call.name, &call.arguments, tool_risk) {
                    ToolHookAction::Skip { reason } => Some(format!("Tool '{}' skipped: {reason}", call.name)),
                    ToolHookAction::Deny { reason } => Some(format!("Tool '{}' denied by hook: {reason}", call.name)),
                    ToolHookAction::Continue => None,
                };
                if let Some(msg) = blocked {
                    warn!("AGENT_LOOP | hook blocked {}: {}", call.name, msg);
                    let rec = self.begin_call(call, ctx).await;
                    self.emit_tool_result(ctx, call, rec, &msg, true, 0).await;
                    outcomes[i] = Some(ToolOutcome::error(msg));
                }
            }
        }

        let pending: Vec<usize> = (0..calls.len()).filter(|&i| outcomes[i].is_none()).collect();
        let mut budget_exceeded = false;
        for wave in Self::plan_waves(calls, &pending) {
            info!(
                "AGENT_TOOL_WAVE | calls={} | max_parallel={} | tools={:?}",
                wave.len(), ctx.policy.max_parallel_tools,
                wave.iter().map(|&i| calls[i].name.as_str()).collect::<Vec<_>>()
            );
            let _ = ctx.event_tx.send(AppEvent::SetToolActive(true)).await;
            let results: Vec<(usize, Option<ToolResult>, u64, CallRecord)> = futures::stream::iter(wave)
                .map(|i| async move {
                    // Snapshot right before the call: waves never hold two
                    // writes to the same file, so this is the state it sees.
                    let rec = self.begin_call(&calls[i], ctx).await;
                    let started = std::time::Instant::now();
                    let result = self.execute_call(&calls[i], ctx).await;
                    (i, result, u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX), rec)
                })
                .buffered(ctx.policy.max_parallel_tools.max(1))
                .collect()
                .await;
            let _ = ctx.event_tx.send(AppEvent::SetToolActive(false)).await;

            for (i, result, duration_ms, rec) in results {
                let (outcome, exceeded) = self.finish_call(&calls[i], result, duration_ms, rec, read_cache, guidance, ctx).await;
                outcomes[i] = Some(outcome);
                budget_exceeded |= exceeded;
            }
        }
        budget_exceeded
    }

    async fn execute_call(&self, call: &NativeToolCall, ctx: ToolCtx<'_>) -> Option<ToolResult> {
        if call.name == DELEGATE_TOOL {
            return Some(self.run_delegate(call, ctx).await);
        }
        let allowed_list: Option<Vec<Vec<String>>> = ctx.allowed_tools.as_ref().map(|v| vec![v.clone()]);
        ctx.tool_executor.execute_single(&call.name, call.arguments.clone(), allowed_list.as_deref()).await
    }

    /// Post-processes one executed call: cache, UI event, loop guard, result
    /// hook. Returns the outcome and whether the tool budget ran out.
    #[allow(clippy::too_many_arguments)]
    async fn finish_call(
        &self,
        call: &NativeToolCall,
        result: Option<ToolResult>,
        duration_ms: u64,
        rec: CallRecord,
        read_cache: &mut std::collections::HashMap<String, String>,
        guidance: &mut Vec<String>,
        ctx: ToolCtx<'_>,
    ) -> (ToolOutcome, bool) {
        let (full_output, is_error) = match result {
            Some(r) => (r.output, r.is_error),
            None => {
                let available = ctx.tool_definitions.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
                (format!("Tool '{}' is not available. Available tools: {}", call.name, available), true)
            }
        };

        if !is_error {
            self.mark_seen(call, ctx.tool_executor.root_path());
        }
        match Access::of(call) {
            // A file write makes only that file's cached reads stale.
            Access::Write(Some(path)) => {
                read_cache.retain(|key, _| Self::cached_path(key).as_deref() != Some(path.as_str()));
            }
            // Anything else that mutates may have changed any file.
            Access::Write(None) | Access::Exclusive => read_cache.clear(),
            Access::Read(_) => {}
        }
        if !is_error && CACHEABLE_TOOLS.contains(&call.name.as_str()) {
            read_cache.insert(Self::cache_key(call), full_output.clone());
        }

        let content = self.truncate_tool_result(&full_output);
        self.emit_tool_result(ctx, call, rec, &content, is_error, duration_ms).await;

        let budget_exceeded = self.guard_tool_execution(call, &full_output, guidance);

        let content = match self.hook.as_ref().map(|h| h.on_tool_result(&call.name, &content, is_error, duration_ms)) {
            Some(ResultHookAction::Suppress) => "(tool output suppressed by hook)".to_string(),
            Some(ResultHookAction::Modify(m)) => m,
            Some(ResultHookAction::Continue) | None => content,
        };
        (ToolOutcome { content, is_error }, budget_exceeded)
    }

    /// Start of one tool call: journal id + `ToolStarted`, and for a file
    /// write, the file as it is before the call.
    async fn begin_call(&self, call: &NativeToolCall, ctx: ToolCtx<'_>) -> CallRecord {
        let root = ctx.tool_executor.root_path();
        let targets: Vec<std::path::PathBuf> = if FILE_WRITE_TOOLS.contains(&call.name.as_str()) {
            Self::call_path(call, root).into_iter().collect()
        } else if call.name == "shell_command" {
            Self::shell_targets(call, root)
        } else {
            Vec::new()
        };
        let mut before = Vec::with_capacity(targets.len());
        for abs in targets {
            let content = match tokio::fs::metadata(&abs).await {
                Ok(m) if m.len() > SHELL_SNAPSHOT_MAX_BYTES => continue,
                Ok(_) => tokio::fs::read(&abs).await.ok(),
                Err(_) => None,
            };
            before.push(Snapshot { rel: Self::relative_to(&abs, root), abs, content });
        }
        let id = match (&self.journal, ctx.run) {
            (Some(journal), Some(run)) => {
                let id = journal.new_call();
                journal.append(EventKind::ToolStarted {
                    run,
                    call: id,
                    agent: self.parent_run.map(|(_, label)| label),
                    tool: call.name.clone(),
                    args: call.arguments.clone(),
                });
                Some(id)
            }
            _ => None,
        };
        CallRecord { id, before }
    }

    /// Result of one tool call: journal `ToolFinished` (+ `FileChanged`
    /// when a write changed a file) and the UI event with the exact diff.
    async fn emit_tool_result(
        &self,
        ctx: ToolCtx<'_>,
        call: &NativeToolCall,
        rec: CallRecord,
        output: &str,
        is_error: bool,
        duration_ms: u64,
    ) {
        // A failed write changed nothing; a failed shell command may still
        // have written files, so its targets are always compared.
        let mut changes: Vec<FileChange> = Vec::new();
        if !is_error || call.name == "shell_command" {
            for snap in rec.before {
                let after = tokio::fs::read(&snap.abs).await.ok();
                if let Some(c) = FileChange::compute(snap.rel, snap.content.as_deref(), after.as_deref()) {
                    changes.push(c);
                }
            }
        }
        if let (Some(journal), Some(run), Some(id)) = (&self.journal, ctx.run, rec.id) {
            journal.append(EventKind::ToolFinished {
                run,
                call: id,
                agent: self.parent_run.map(|(_, label)| label),
                tool: call.name.clone(),
                ok: !is_error,
                duration_ms,
                output: output.to_string(),
            });
            for change in &changes {
                journal.append(EventKind::FileChanged { run, call: id, change: change.clone() });
            }
        }
        let _ = ctx.event_tx.send(AppEvent::AgentLoopToolResult {
            tool_name: call.name.clone(),
            output: output.to_string(),
            is_error,
            duration_ms,
            diff: (!changes.is_empty()).then(|| changes.iter().map(FileChange::unified).collect::<String>()),
        }).await;
    }

    /// Workspace files a mutating shell command names (existing files, or
    /// new files in an existing directory): what it may create or change.
    /// Read-only commands touch nothing.
    fn shell_targets(call: &NativeToolCall, root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let cmd = call.arguments.get("command").and_then(Value::as_str).unwrap_or("");
        if cmd.trim().is_empty() || lazyllm_core::shell_effect::is_read_only_command(cmd) {
            return Vec::new();
        }
        let mut out: Vec<std::path::PathBuf> = Vec::new();
        for word in cmd.split(|c: char| c.is_whitespace() || "'\"|;&<>()`".contains(c)) {
            if out.len() >= SHELL_SNAPSHOT_MAX_FILES {
                break;
            }
            if word.is_empty() || word.starts_with('-') || word.contains(['*', '?', '$', '=']) {
                continue;
            }
            let Ok(abs) = lazyllm_core::sandbox::Sandbox::resolve_safe_path(root, word) else { continue };
            let candidate = abs.is_file() || (!abs.exists() && abs.parent().is_some_and(std::path::Path::is_dir) && word.contains('.'));
            if candidate && !out.contains(&abs) {
                out.push(abs);
            }
        }
        out
    }

    /// `abs` relative to the workspace root (as given or canonical), else
    /// unchanged.
    fn relative_to(abs: &std::path::Path, root: &std::path::Path) -> std::path::PathBuf {
        if let Ok(rel) = abs.strip_prefix(root) {
            return rel.to_path_buf();
        }
        root.canonicalize()
            .ok()
            .and_then(|r| abs.strip_prefix(r).ok().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| abs.to_path_buf())
    }

    /// Records the start of a run (unless this loop is a sub-agent, which
    /// works inside its parent's run).
    fn journal_run_start(&self, model: &str, mode: AgentMode, history: &[LlmMessage]) -> Option<RunId> {
        let journal = self.journal.as_ref()?;
        if let Some((run, _)) = self.parent_run {
            return Some(run);
        }
        let run = journal.new_run();
        let prompt = history
            .iter()
            .rev()
            .find(|m| m.role == MessageRole::User)
            .map(|m| m.content.clone())
            .unwrap_or_default();
        journal.append(EventKind::RunStarted { run, model: model.to_string(), mode: format!("{mode:?}"), prompt });
        Some(run)
    }

    /// Runs each delegated task as an independent read-only sub-agent, all
    /// concurrently, and returns their reports as one tool result.
    ///
    /// Returns a boxed `Send` future: sub-agents run `AgentLoop::run`, which
    /// can reach this function again, and the explicit box breaks the
    /// recursive auto-trait (`Send`) inference.
    fn run_delegate<'a>(
        &'a self,
        call: &'a NativeToolCall,
        ctx: ToolCtx<'a>,
    ) -> futures::future::BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let tasks = Self::parse_delegate_tasks(&call.arguments);
            if tasks.is_empty() {
                let received = serde_json::to_string(&call.arguments).unwrap_or_default();
                warn!("AGENT_DELEGATE_BAD_ARGS | {}", &received[..received.ceil_char_boundary(300.min(received.len()))]);
                return ToolResult::error(format!(
                    "Invalid input: expected {{\"tasks\": [{{\"goal\": \"...\", \"context\": \"...\"}}, ...]}}. Received: {}",
                    &received[..received.ceil_char_boundary(300.min(received.len()))]
                ));
            }
            if tasks.len() > ctx.policy.max_subagents {
                return ToolResult::error(format!(
                    "Too many tasks ({}); at most {} sub-agents per delegate call. Merge or split across calls.",
                    tasks.len(), ctx.policy.max_subagents
                ));
            }

            let sub_defs: Vec<ToolDefinition> = ctx.tool_definitions.iter()
                .filter(|d| SUBAGENT_TOOLS.contains(&d.name.as_str()))
                .cloned()
                .collect();
            let sub_allowed: Option<Vec<String>> = Some(sub_defs.iter().map(|d| d.name.clone()).collect());
            info!("AGENT_DELEGATE | tasks={} | tools={:?}", tasks.len(), sub_allowed);
            let started = std::time::Instant::now();

            let runs = tasks.iter().enumerate().map(|(i, (goal, context))| {
                let sub_defs = &sub_defs;
                let sub_allowed = &sub_allowed;
                async move {
                    let mut sub = AgentLoop::new()
                        .with_max_iterations(SUBAGENT_MAX_ITERATIONS)
                        .with_tool_budget(SUBAGENT_TOOL_BUDGET)
                        .with_max_tokens(self.max_tokens_per_iteration)
                        .with_permission_timeout(self.permission_timeout)
                        .with_profile(ctx.profile.clone())
                        .with_delegation(false)
                        .with_read_only(true)
                        .inside_run(self.journal.clone(), ctx.run, u8::try_from(i + 1).unwrap_or(u8::MAX));
                    if let Some(token) = &self.cancel_token {
                        sub = sub.with_cancel_token(token.child_token());
                    }
                    let mut task_text = format!("TASK: {goal}");
                    if !context.trim().is_empty() {
                        task_text.push_str("\nCONTEXT: ");
                        task_text.push_str(context);
                    }
                    let history = vec![
                        LlmMessage { role: MessageRole::System, content: SUBAGENT_PROMPT.to_string(), tool_call_id: None, tool_name: None, tool_calls: None },
                        LlmMessage { role: MessageRole::User, content: task_text, tool_call_id: None, tool_name: None, tool_calls: None },
                    ];
                    let mut work = Vec::new();

                    // Forward only tool activity to the UI, labelled per sub-agent;
                    // the sub-agent's text stream stays private.
                    let (sub_tx, mut sub_rx) = mpsc::channel::<AppEvent>(64);
                    let parent_tx = ctx.event_tx.clone();
                    let label = i + 1;
                    let forwarder = tokio::spawn(async move {
                        while let Some(event) = sub_rx.recv().await {
                            if let AppEvent::AgentLoopToolResult { tool_name, output, is_error, duration_ms, diff } = event {
                                let _ = parent_tx.send(AppEvent::AgentLoopToolResult {
                                    tool_name: format!("sub{label}:{tool_name}"),
                                    output, is_error, duration_ms, diff,
                                }).await;
                            }
                        }
                    });

                    let result = sub.run(
                        ctx.provider, ctx.tool_executor, &history, &mut work, sub_defs, sub_allowed,
                        // `None` mode: a sub-agent may answer without tools; its
                    // tool set comes from the explicit `sub_allowed` list.
                    &sub_tx, None, AgentMode::None,
                    ).await;
                    drop(sub_tx);
                    let _ = forwarder.await;
                    info!("AGENT_DELEGATE_DONE | task={} | ok={}", label, result.is_ok());
                    (goal.clone(), result)
                }
            });
            let results = futures::future::join_all(runs).await;

            let failures = results.iter().filter(|(_, r)| r.is_err()).count();
            let mut report = format!(
                "{} sub-agent(s) ran in parallel in {:.1}s.\n",
                results.len(), started.elapsed().as_secs_f64()
            );
            for (i, (goal, result)) in results.into_iter().enumerate() {
                report.push_str(&format!("\n### Task {}: {goal}\n", i + 1));
                match result {
                    Ok(r) if !r.content.trim().is_empty() => report.push_str(r.content.trim()),
                    Ok(_) => report.push_str("(no findings)"),
                    Err(e) => report.push_str(&format!("(sub-agent failed: {e})")),
                }
                report.push('\n');
            }
            if failures == tasks.len() {
                ToolResult::error(report)
            } else {
                ToolResult::success(report)
            }
        })
    }

    /// Compact the work history if it grows beyond `COMPACT_THRESHOLD`.
    /// Keeps the first `KEEP_RECENT` messages and replaces the older ones
    /// with a single summary message generated by the LLM. (Riesgo #6)
    async fn compact_history_if_needed(
        &self,
        work: &mut Vec<LlmMessage>,
        provider: &dyn LlmProvider,
        _event_tx: &mpsc::Sender<AppEvent>,
        threshold_chars: usize,
    ) {
        const COMPACT_THRESHOLD: usize = 20;
        const KEEP_RECENT: usize = 8;

        // An extra model call that also rewrites the start of the turn (no
        // prompt cache after it): only when the turn really nears the
        // context window, not merely after 20 messages.
        let total: usize = work.iter().map(|m| m.content.len()).sum();
        if work.len() <= COMPACT_THRESHOLD || total <= threshold_chars {
            return;
        }
        info!("AGENT_SUMMARIZE_WORK | msgs={} | chars={total} | threshold={threshold_chars}", work.len());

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

    /// Asks for the final answer without more tool calls.
    ///
    /// `messages` must be exactly what the loop last sent (`request_messages`)
    /// and the tool list and thinking flag the same: the request then only
    /// appends one message, so the runtime serves the rest from its prompt
    /// cache, and the model answers with everything it explored. (It used to
    /// rebuild a shorter list without tools: a full reprocess that also hid
    /// most of what had been read.)
    async fn force_summary(
        provider: &dyn LlmProvider,
        mut messages: Vec<LlmMessage>,
        tools: &[ToolDefinition],
        thinking: bool,
        event_tx: &mpsc::Sender<AppEvent>,
    ) -> Result<String, LlmError> {
        messages.push(LlmMessage {
            role: MessageRole::User,
            content: "Stop exploring: do not call any more tools. Give your final answer now from what you have found so far.".to_string(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });
        info!("AGENT_FINAL_ANSWER | msgs={} | tools={}", messages.len(), tools.len());

        let mut request = LlmRequest {
            messages,
            max_tokens: 4096,
            temperature: 0.3,
            tools: if tools.is_empty() { None } else { Some(tools.to_vec()) },
            tool_choice: Some("none".to_string()),
            thinking,
        };

        // Runtimes that ignore tool_choice may still answer with a tool call
        // and no text: then ask once more with no tools declared.
        for attempt in 0..2 {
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
            if !content.trim().is_empty() {
                return Ok(content);
            }
            if attempt == 0 && request.tools.is_some() {
                warn!("AGENT_FINAL_ANSWER | empty with tools declared, retrying without them");
                request.tools = None;
                request.tool_choice = None;
            } else {
                break;
            }
        }
        Err(LlmError::Provider("Summary produced empty content".to_string()))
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

/// One-line preview of tool arguments for the activity panel.
fn args_preview(args: &serde_json::Value) -> String {
    const MAX: usize = 120;
    let text = match args {
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(k, v)| match v {
                serde_json::Value::String(s) => format!("{k}={s}"),
                other => format!("{k}={other}"),
            })
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    };
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > MAX {
        let cut: String = one_line.chars().take(MAX).collect();
        format!("{cut}…")
    } else {
        one_line
    }
}
