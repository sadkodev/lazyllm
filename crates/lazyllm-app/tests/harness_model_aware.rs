//! Model-aware harness behaviour: thinking policy, empty-after-thinking
//! fallback, dependency-ordered parallel tool waves, per-tier parallelism and
//! parallel sub-agent delegation.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::Stream;
use lazyllm_app::agent_loop::{AgentLoop, AgentLoopResult, DELEGATE_TOOL};
use lazyllm_core::events::{AppEvent, ModelInfo};
use lazyllm_core::llm::{LlmError, LlmMessage, LlmRequest, NativeToolCall, StreamChunk, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::model_profile::{ModelProfile, ModelTier};
use lazyllm_core::permissions::ToolPermissions;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::tool::{Tool, ToolResult};
use lazyllm_llm::provider::{LlmProvider, StatusLLM};
use lazyllm_tools::tool_executor::ToolExecutor;
use serde_json::{json, Value};

// ── Scripted provider: decides each response from the request ──────────────

type Script = dyn Fn(&LlmRequest, usize) -> Vec<StreamChunk> + Send + Sync;

struct ScriptedProvider {
    script: Box<Script>,
    calls: AtomicUsize,
    requests: Mutex<Vec<LlmRequest>>,
    /// Simulated latency for requests whose user task starts with "TASK:".
    subagent_latency: Duration,
}

impl ScriptedProvider {
    fn new(script: impl Fn(&LlmRequest, usize) -> Vec<StreamChunk> + Send + Sync + 'static) -> Self {
        Self { script: Box::new(script), calls: AtomicUsize::new(0), requests: Mutex::new(Vec::new()), subagent_latency: Duration::ZERO }
    }

    fn with_subagent_latency(mut self, d: Duration) -> Self {
        self.subagent_latency = d;
        self
    }

    fn requests(&self) -> Vec<LlmRequest> {
        self.requests.lock().unwrap().clone()
    }
}

fn is_subagent(req: &LlmRequest) -> bool {
    req.messages.iter().any(|m| m.role == MessageRole::User && m.content.starts_with("TASK:"))
}

fn subagent_task(req: &LlmRequest) -> String {
    req.messages.iter().find(|m| m.role == MessageRole::User && m.content.starts_with("TASK:")).map(|m| m.content.clone()).unwrap_or_default()
}

#[async_trait]
impl LlmProvider for ScriptedProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        self.requests.lock().unwrap().push(request.clone());
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if is_subagent(request) && !self.subagent_latency.is_zero() {
            tokio::time::sleep(self.subagent_latency).await;
        }
        let chunks = (self.script)(request, n);
        Ok(Box::pin(futures::stream::iter(chunks.into_iter().map(Ok))))
    }
    async fn generate_status(&self) -> Result<StatusLLM, LlmError> { Ok(StatusLLM::Ready) }
    async fn list_models(&self) -> Result<Vec<String>, LlmError> { Ok(vec!["scripted".into()]) }
    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> { Ok(vec![]) }
    fn get_context_limit(&self) -> usize { 32768 }
}

fn text(t: &str) -> Vec<StreamChunk> {
    vec![StreamChunk::content(t), StreamChunk::final_chunk(Some(10), Some(5))]
}

fn calls(list: Vec<(&str, Value)>) -> Vec<StreamChunk> {
    vec![
        StreamChunk {
            tool_calls: list.into_iter().map(|(n, a)| NativeToolCall { id: None, name: n.into(), arguments: a }).collect(),
            ..Default::default()
        },
        StreamChunk::final_chunk(Some(10), Some(5)),
    ]
}

/// True once the request already contains tool results (i.e. after a tool turn).
fn has_tool_results(req: &LlmRequest) -> bool {
    req.messages.iter().any(|m| m.role == MessageRole::Tool)
}

// ── Instrumented tool: tracks concurrency and start/end order ──────────────

#[derive(Default)]
struct Trace {
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    events: Mutex<Vec<String>>,
}

struct SlowTool {
    name: String,
    risk: RiskLevel,
    delay: Duration,
    trace: Arc<Trace>,
}

impl SlowTool {
    fn new(name: &str, delay_ms: u64, trace: &Arc<Trace>) -> Self {
        Self { name: name.into(), risk: RiskLevel::Safe, delay: Duration::from_millis(delay_ms), trace: Arc::clone(trace) }
    }
}

#[async_trait]
impl Tool for SlowTool {
    fn name(&self) -> &str { &self.name }
    fn description(&self) -> &'static str { "slow" }
    fn risk_level(&self) -> RiskLevel { self.risk }
    fn input_schema(&self) -> Value { json!({"type": "object", "properties": {}, "required": []}) }
    async fn execute(&self, input: Value, _root: &Path) -> ToolResult {
        let tag = input.get("file").or_else(|| input.get("path")).and_then(Value::as_str).unwrap_or("?").to_string();
        let now = self.trace.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.trace.max_in_flight.fetch_max(now, Ordering::SeqCst);
        self.trace.events.lock().unwrap().push(format!("start:{}:{tag}", self.name));
        tokio::time::sleep(self.delay).await;
        self.trace.events.lock().unwrap().push(format!("end:{}:{tag}", self.name));
        self.trace.in_flight.fetch_sub(1, Ordering::SeqCst);
        ToolResult::success(format!("{}:{tag}", self.name))
    }
}

// ── helpers ─────────────────────────────────────────────────────────────────

fn defs(names: &[&str]) -> Vec<ToolDefinition> {
    names.iter().map(|n| ToolDefinition {
        name: (*n).into(),
        description: "t".into(),
        parameters: json!({"type": "object", "properties": {}, "required": []}),
    }).collect()
}

fn profile(tier: ModelTier) -> ModelProfile {
    let name = match tier {
        ModelTier::Small => "tiny:0.8b",
        ModelTier::Medium => "mid:8b",
        ModelTier::Large => "big:cloud",
    };
    let mut p = ModelProfile::from_name(name);
    p.supports_thinking = true;
    p.supports_tools = true;
    assert_eq!(p.tier, tier);
    p
}

async fn run(
    agent: AgentLoop,
    provider: &ScriptedProvider,
    exec: &ToolExecutor,
    tools: &[&str],
    perms: Option<Arc<tokio::sync::Mutex<ToolPermissions>>>,
) -> AgentLoopResult {
    let history = vec![
        LlmMessage { role: MessageRole::System, content: "SYSTEM".into(), tool_call_id: None, tool_name: None, tool_calls: None },
        LlmMessage { role: MessageRole::User, content: "go".into(), tool_call_id: None, tool_name: None, tool_calls: None },
    ];
    let mut work = Vec::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let allowed = Some(tools.iter().map(|s| (*s).to_string()).collect());
    let result = agent
        .run(provider, exec, &history, &mut work, &defs(tools), &allowed, &tx, perms, AgentMode::Build)
        .await
        .expect("agent loop should succeed");
    drop(tx);
    let _ = drain.await;
    result
}

fn executor(tools: Vec<Arc<dyn Tool>>) -> ToolExecutor {
    let mut exec = ToolExecutor::new(PathBuf::from("."));
    for t in tools {
        exec.register_tool(t);
    }
    exec
}

fn allow_writes() -> Arc<tokio::sync::Mutex<ToolPermissions>> {
    let mut p = ToolPermissions::new();
    p.allow_always("write_file");
    Arc::new(tokio::sync::Mutex::new(p))
}

// ── thinking policy ────────────────────────────────────────────────────────

#[tokio::test]
async fn small_model_never_requests_thinking_and_gets_lean_hint() {
    let provider = ScriptedProvider::new(|_, _| text("hi"));
    let exec = executor(vec![]);
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Small)), &provider, &exec, &["read_file"], None).await;

    let req = &provider.requests()[0];
    assert!(!req.thinking, "small models must not think");
    let system = &req.messages[0].content;
    assert!(system.starts_with("SYSTEM"), "hint must extend, not replace, the system prompt");
    assert!(system.contains("ONE tool at a time"), "{system}");
    assert!(req.tools.as_ref().unwrap().iter().all(|t| t.name != DELEGATE_TOOL));
}

#[tokio::test]
async fn large_model_thinks_and_sees_delegate() {
    let provider = ScriptedProvider::new(|_, _| text("hi"));
    let exec = executor(vec![]);
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file"], None).await;

    let req = &provider.requests()[0];
    assert!(req.thinking);
    assert!(req.tools.as_ref().unwrap().iter().any(|t| t.name == DELEGATE_TOOL));
    assert!(req.messages[0].content.contains("delegate"));
}

#[tokio::test]
async fn empty_answer_after_thinking_retries_without_thinking() {
    let provider = ScriptedProvider::new(|req, _| {
        if req.thinking {
            // All budget spent reasoning, nothing answered.
            vec![
                StreamChunk { thinking: "let me think ".repeat(50), ..Default::default() },
                StreamChunk { is_final: true, finish_reason: Some("length".into()), output_tokens: Some(200), ..Default::default() },
            ]
        } else {
            text("the answer")
        }
    });
    let exec = executor(vec![]);
    let result = run(AgentLoop::new().with_profile(profile(ModelTier::Medium)), &provider, &exec, &["read_file"], None).await;

    let reqs = provider.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].thinking && !reqs[1].thinking);
    assert!(result.content.contains("the answer"), "{}", result.content);
}

// ── parallel scheduling ────────────────────────────────────────────────────

fn batch_then_done(batch: Vec<(&'static str, Value)>) -> impl Fn(&LlmRequest, usize) -> Vec<StreamChunk> + Send + Sync {
    move |req, _| if has_tool_results(req) { text("done") } else { calls(batch.clone()) }
}

#[tokio::test]
async fn small_tier_runs_tools_one_at_a_time() {
    let trace = Arc::new(Trace::default());
    let batch: Vec<_> = (0..4).map(|i| ("read_file", json!({"file": format!("f{i}")}))).collect();
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![Arc::new(SlowTool::new("read_file", 30, &trace))]);
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Small)), &provider, &exec, &["read_file"], None).await;
    assert_eq!(trace.max_in_flight.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn large_tier_runs_independent_reads_and_writes_concurrently() {
    let trace = Arc::new(Trace::default());
    let batch = vec![
        ("read_file", json!({"file": "a"})),
        ("read_file", json!({"file": "b"})),
        ("write_file", json!({"path": "c", "content": "x"})),
        ("write_file", json!({"path": "d", "content": "x"})),
    ];
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![
        Arc::new(SlowTool::new("read_file", 150, &trace)),
        Arc::new(SlowTool::new("write_file", 150, &trace)),
    ]);
    let started = Instant::now();
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file", "write_file"], Some(allow_writes())).await;

    assert_eq!(trace.max_in_flight.load(Ordering::SeqCst), 4, "all four are independent");
    assert!(started.elapsed() < Duration::from_millis(450), "ran sequentially: {:?}", started.elapsed());
}

#[tokio::test]
async fn dependent_calls_keep_their_order() {
    let trace = Arc::new(Trace::default());
    // write a → read a must see the write; read b is independent of both.
    let batch = vec![
        ("write_file", json!({"path": "a", "content": "x"})),
        ("read_file", json!({"file": "a"})),
        ("read_file", json!({"file": "b"})),
    ];
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![
        Arc::new(SlowTool::new("read_file", 50, &trace)),
        Arc::new(SlowTool::new("write_file", 50, &trace)),
    ]);
    let result = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file", "write_file"], Some(allow_writes())).await;

    let events = trace.events.lock().unwrap().clone();
    let pos = |e: &str| events.iter().position(|x| x == e).unwrap_or_else(|| panic!("{e} missing in {events:?}"));
    assert!(pos("end:write_file:a") < pos("start:read_file:a"), "read ran before the write: {events:?}");

    // Results still come back in call order.
    let order: Vec<_> = result.messages.iter().filter(|m| m.role == MessageRole::Tool).map(|m| m.content.clone()).collect();
    assert_eq!(order, vec!["write_file:a", "read_file:a", "read_file:b"]);
}

#[tokio::test]
async fn mutating_shell_runs_alone() {
    let trace = Arc::new(Trace::default());
    let batch = vec![
        ("read_file", json!({"file": "a"})),
        ("shell_command", json!({"command": "cargo build"})),
        ("read_file", json!({"file": "b"})),
    ];
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![
        Arc::new(SlowTool::new("read_file", 50, &trace)),
        Arc::new(SlowTool::new("shell_command", 50, &trace)),
    ]);
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file", "shell_command"], None).await;
    assert_eq!(trace.max_in_flight.load(Ordering::SeqCst), 1, "a mutating shell command must not overlap anything");
}

#[tokio::test]
async fn read_only_shell_runs_with_reads() {
    let trace = Arc::new(Trace::default());
    let batch = vec![
        ("read_file", json!({"file": "a"})),
        ("shell_command", json!({"command": "ls -la"})),
    ];
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![
        Arc::new(SlowTool::new("read_file", 80, &trace)),
        Arc::new(SlowTool::new("shell_command", 80, &trace)),
    ]);
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file", "shell_command"], None).await;
    assert_eq!(trace.max_in_flight.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn read_only_context_refuses_mutating_shell() {
    let trace = Arc::new(Trace::default());
    let batch = vec![
        ("shell_command", json!({"command": "echo 'port = 9090' > config.toml"})),
        ("shell_command", json!({"command": "cat config.toml 2>/dev/null"})),
    ];
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let exec = executor(vec![Arc::new(SlowTool::new("shell_command", 10, &trace))]);
    let result = run(
        AgentLoop::new().with_profile(profile(ModelTier::Small)).with_read_only(true),
        &provider, &exec, &["shell_command"], None,
    ).await;
    let ran = trace.events.lock().unwrap().iter().filter(|e| e.starts_with("start:")).count();
    assert_eq!(ran, 1, "only the read-only command may run");
    let tool_msgs: Vec<&str> = result.messages.iter()
        .filter(|m| m.role == MessageRole::Tool).map(|m| m.content.as_str()).collect();
    assert_eq!(tool_msgs.len(), 2, "every call still gets exactly one result");
    assert!(tool_msgs[0].contains("read-only"), "{}", tool_msgs[0]);
}

#[tokio::test]
async fn cycling_model_is_stopped_and_forced_to_answer() {
    let trace = Arc::new(Trace::default());
    // Forever alternates between two calls it has already made; answers only
    // when asked without tools.
    let provider = ScriptedProvider::new(|req, n| {
        if req.tools.is_none() {
            return text("final answer");
        }
        let file = if n % 2 == 0 { "a" } else { "b" };
        calls(vec![("read_file", json!({"file": file}))])
    });
    let exec = executor(vec![Arc::new(SlowTool::new("read_file", 1, &trace))]);
    let result = run(
        AgentLoop::new().with_profile(profile(ModelTier::Small)).with_max_iterations(40),
        &provider, &exec, &["read_file"], None,
    ).await;
    assert_eq!(result.terminated_reason.as_deref(), Some("LoopDetected"));
    assert_eq!(result.content, "final answer");
    assert!(provider.requests().len() < 12, "stopped early, took {} requests", provider.requests().len());
}

async fn overwrite_case(batch: Vec<(&'static str, Value)>) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.py"), "A = 1\nB = 2\n").unwrap();
    let trace = Arc::new(Trace::default());
    let provider = ScriptedProvider::new(batch_then_done(batch));
    let mut exec = ToolExecutor::new(dir.path().to_path_buf());
    exec.register_tool(Arc::new(SlowTool::new("read_file", 1, &trace)));
    exec.register_tool(Arc::new(SlowTool::new("write_file", 1, &trace)));
    let _ = run(AgentLoop::new().with_profile(profile(ModelTier::Small)), &provider, &exec, &["read_file", "write_file"], Some(allow_writes())).await;
    let events = trace.events.lock().unwrap().clone();
    events.into_iter().filter(|e| e.starts_with("start:")).collect()
}

#[tokio::test]
async fn write_file_refuses_to_overwrite_an_unread_file() {
    let ran = overwrite_case(vec![("write_file", json!({"path": "settings.py", "content": "A = 5"}))]).await;
    assert!(ran.is_empty(), "blind overwrite must not run: {ran:?}");
}

#[tokio::test]
async fn write_file_is_allowed_after_reading_or_for_new_files() {
    let ran = overwrite_case(vec![
        ("read_file", json!({"file": "settings.py"})),
        ("write_file", json!({"path": "settings.py", "content": "A = 5"})),
        ("write_file", json!({"path": "new.py", "content": "x"})),
    ]).await;
    assert_eq!(ran.len(), 3, "{ran:?}");
}

// ── delegation ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn delegate_runs_subagents_in_parallel_and_returns_reports() {
    let trace = Arc::new(Trace::default());
    let provider = ScriptedProvider::new(|req, _| {
        if is_subagent(req) {
            let task = subagent_task(req);
            // Sub-agents must never be offered delegate or write tools.
            let tools: Vec<_> = req.tools.as_ref().map(|t| t.iter().map(|d| d.name.clone()).collect()).unwrap_or_default();
            assert!(!tools.iter().any(|n| n == DELEGATE_TOOL || n == "write_file"), "sub-agent tools: {tools:?}");
            if has_tool_results(req) {
                return text(&format!("REPORT for {task}"));
            }
            let file = if task.contains("alpha") { "alpha.rs" } else { "beta.rs" };
            return calls(vec![("read_file", json!({"file": file}))]);
        }
        if has_tool_results(req) {
            text("final answer")
        } else {
            calls(vec![(DELEGATE_TOOL, json!({"tasks": [
                {"goal": "study alpha"},
                {"goal": "study beta", "context": "look at beta.rs"}
            ]}))])
        }
    })
    .with_subagent_latency(Duration::from_millis(200));
    let exec = executor(vec![
        Arc::new(SlowTool::new("read_file", 10, &trace)),
        Arc::new(SlowTool::new("write_file", 10, &trace)),
    ]);

    let started = Instant::now();
    let result = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file", "write_file"], None).await;
    let elapsed = started.elapsed();

    let report = result.messages.iter().find(|m| m.tool_name.as_deref() == Some(DELEGATE_TOOL)).expect("delegate result");
    assert!(report.content.contains("REPORT for TASK: study alpha"), "{}", report.content);
    assert!(report.content.contains("REPORT for TASK: study beta"), "{}", report.content);
    assert!(report.content.contains("CONTEXT: look at beta.rs"), "context must reach the sub-agent: {}", report.content);
    // Each sub-agent makes 2 model calls × 200ms; sequential would be ≥ 800ms.
    assert!(elapsed < Duration::from_millis(700), "sub-agents did not run in parallel: {elapsed:?}");
    assert!(result.content.contains("final answer"));
}

#[tokio::test]
async fn delegate_rejects_too_many_tasks() {
    let provider = ScriptedProvider::new(|req, _| {
        if has_tool_results(req) {
            text("ok")
        } else {
            let tasks: Vec<_> = (0..10).map(|i| json!({"goal": format!("g{i}")})).collect();
            calls(vec![(DELEGATE_TOOL, json!({"tasks": tasks}))])
        }
    });
    let exec = executor(vec![]);
    let result = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file"], None).await;
    let r = result.messages.iter().find(|m| m.tool_name.as_deref() == Some(DELEGATE_TOOL)).unwrap();
    assert!(r.content.contains("Too many tasks"), "{}", r.content);
}

/// In CHAT mode (no tools) a code block is a normal answer, not a
/// "simulated tool call" to be corrected.
#[tokio::test]
async fn code_block_without_tools_is_accepted() {
    let provider = ScriptedProvider::new(|_, _| text("Run this:\n```bash\nls -la\n```\nOutput: files"));
    let exec = executor(vec![]);
    let history = vec![LlmMessage { role: MessageRole::User, content: "how do I list files?".into(), tool_call_id: None, tool_name: None, tool_calls: None }];
    let mut work = Vec::new();
    let (tx, _rx) = tokio::sync::mpsc::channel::<AppEvent>(256);
    let result = AgentLoop::new()
        .with_profile(profile(ModelTier::Small))
        .run(&provider, &exec, &history, &mut work, &[], &Some(vec![]), &tx, None, AgentMode::None)
        .await
        .unwrap();
    assert_eq!(provider.requests().len(), 1, "must not re-prompt a tool-less model");
    assert!(result.content.contains("ls -la"));
}

/// Models phrase delegate arguments differently; common shapes are accepted.
#[tokio::test]
async fn delegate_accepts_common_argument_shapes() {
    for args in [
        json!({"tasks": [{"description": "study alpha"}]}),
        json!({"tasks": ["study alpha"]}),
        json!({"tasks": "[{\"goal\": \"study alpha\"}]"}),
        json!({"goal": "study alpha"}),
    ] {
        let a = args.clone();
        let provider = ScriptedProvider::new(move |req, _| {
            if is_subagent(req) {
                text("REPORT")
            } else if has_tool_results(req) {
                text("ok")
            } else {
                calls(vec![(DELEGATE_TOOL, a.clone())])
            }
        });
        let exec = executor(vec![]);
        let result = run(AgentLoop::new().with_profile(profile(ModelTier::Large)), &provider, &exec, &["read_file"], None).await;
        let r = result.messages.iter().find(|m| m.tool_name.as_deref() == Some(DELEGATE_TOOL)).unwrap();
        assert!(r.content.contains("REPORT"), "{args}: {}", r.content);
    }
}
