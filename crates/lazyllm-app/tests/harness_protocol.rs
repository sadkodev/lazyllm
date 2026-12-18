//! Agent-loop protocol and guard regressions found in the 2026-12-17 audit
//! (`docs/qa-reports/harness-level-2026-12-17.md`).
//!
//! The core invariant: every tool call in an assistant message is answered by
//! exactly one Tool message carrying that call's id, in call order, with no
//! other message in between.

mod mock_provider;
mod mock_tool;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lazyllm_app::agent_loop::{AgentLoop, AgentLoopResult};
use lazyllm_core::events::AppEvent;
use lazyllm_core::llm::{LlmMessage, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::permissions::ToolPermissions;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::tool::Tool;
use lazyllm_tools::tool_executor::ToolExecutor;
use serde_json::json;

use mock_provider::*;
use mock_tool::{CounterTool, EchoTool};

fn executor(tools: Vec<Arc<dyn Tool>>) -> ToolExecutor {
    let mut exec = ToolExecutor::new(PathBuf::from("."));
    for tool in tools {
        exec.register_tool(tool);
    }
    exec
}

fn defs(names: &[&str]) -> Vec<ToolDefinition> {
    names
        .iter()
        .map(|n| ToolDefinition {
            name: (*n).to_string(),
            description: "test".into(),
            parameters: json!({"type": "object", "properties": {}, "required": []}),
        })
        .collect()
}

fn msg(role: MessageRole, content: &str) -> LlmMessage {
    LlmMessage { role, content: content.into(), tool_call_id: None, tool_name: None, tool_calls: None }
}

async fn run(
    agent: AgentLoop,
    provider: &MockProvider,
    exec: &ToolExecutor,
    tools: &[&str],
    perms: Option<Arc<tokio::sync::Mutex<ToolPermissions>>>,
    event_tx: &tokio::sync::mpsc::Sender<AppEvent>,
) -> AgentLoopResult {
    let history = vec![msg(MessageRole::System, "sys"), msg(MessageRole::User, "go")];
    let mut work = Vec::new();
    let allowed = Some(tools.iter().map(|s| (*s).to_string()).collect());
    agent
        .run(provider, exec, &history, &mut work, &defs(tools), &allowed, event_tx, perms, AgentMode::Build)
        .await
        .expect("agent loop should succeed")
}

/// Asserts the protocol invariant over a whole message list.
fn assert_tool_protocol(messages: &[LlmMessage]) {
    let mut i = 0;
    while i < messages.len() {
        let m = &messages[i];
        assert!(
            !(m.role == MessageRole::Tool && (i == 0 || messages[i - 1].role != MessageRole::Tool && messages[i - 1].tool_calls.is_none())),
            "orphan Tool message at {i}: {}",
            m.content
        );
        if let Some(calls) = &m.tool_calls {
            let ids: Vec<_> = calls.iter().map(|c| c.id.clone().expect("call without id")).collect();
            let unique: std::collections::HashSet<_> = ids.iter().collect();
            assert_eq!(unique.len(), ids.len(), "duplicate call ids: {ids:?}");
            for (k, id) in ids.iter().enumerate() {
                let r = messages.get(i + 1 + k).unwrap_or_else(|| panic!("missing result for {id}"));
                assert_eq!(r.role, MessageRole::Tool, "expected Tool result for {id}, got {:?}: {}", r.role, r.content);
                assert_eq!(r.tool_call_id.as_ref(), Some(id), "result {k} answers the wrong call");
            }
            i += 1 + ids.len();
        } else {
            i += 1;
        }
    }
}

fn loop_warnings(messages: &[LlmMessage]) -> Vec<&str> {
    messages
        .iter()
        .filter(|m| m.content.contains("LOOP") || m.content.contains("BUDGET"))
        .map(|m| m.content.as_str())
        .collect()
}

/// C1: a batch of parallel reads must pair each result with its own call.
#[tokio::test]
async fn parallel_reads_pair_results_with_their_calls() {
    let calls: Vec<_> = (0..10).map(|i| ("read_file", json!({"file": format!("f{i}.txt")}))).collect();
    let provider = MockProvider::new(vec![response_with_tools(calls), response_text_only("done")]);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new(), &provider, &exec, &["read_file"], None, &tx).await;

    assert_tool_protocol(&result.messages);
    let tool_msgs: Vec<_> = result.messages.iter().filter(|m| m.role == MessageRole::Tool).collect();
    assert_eq!(tool_msgs.len(), 10);
    for (i, m) in tool_msgs.iter().enumerate() {
        assert!(m.content.contains(&format!("f{i}.txt")), "result {i} has someone else's content: {}", m.content);
    }
    assert!(loop_warnings(&result.messages).is_empty(), "false loop warnings: {:?}", loop_warnings(&result.messages));
}

/// C1: the read cache must be keyed per call — re-reading f0 after reading
/// f0..f3 in parallel must return f0's content, not another file's.
#[tokio::test]
async fn read_cache_is_keyed_per_file() {
    let calls: Vec<_> = (0..4).map(|i| ("read_file", json!({"file": format!("f{i}.txt")}))).collect();
    let provider = MockProvider::new(vec![
        response_with_tools(calls),
        response_with_tools(vec![("read_file", json!({"file": "f0.txt"}))]),
        response_text_only("done"),
    ]);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new(), &provider, &exec, &["read_file"], None, &tx).await;

    assert_tool_protocol(&result.messages);
    let last = result.messages.iter().rev().find(|m| m.role == MessageRole::Tool).unwrap();
    assert!(last.content.contains("f0.txt"), "cache returned the wrong file: {}", last.content);
}

/// C2: a normal turn with more than 8 tool calls must not trigger the guard.
#[tokio::test]
async fn many_tool_calls_do_not_trigger_loop_guard() {
    let mut responses: Vec<_> = (0..12)
        .map(|i| response_with_tool("", "read_file", json!({"file": format!("f{i}.txt")})))
        .collect();
    responses.push(response_text_only("done"));
    let provider = MockProvider::new(responses);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new().with_max_iterations(20), &provider, &exec, &["read_file"], None, &tx).await;

    assert_tool_protocol(&result.messages);
    assert!(loop_warnings(&result.messages).is_empty(), "false loop warnings: {:?}", loop_warnings(&result.messages));
    assert_eq!(result.terminated_reason, None);
    assert!(result.content.contains("done"));
}

/// The per-turn tool budget is a hard stop, and the guard resets per run.
#[tokio::test]
async fn tool_budget_stops_the_loop() {
    let mut responses: Vec<_> = (0..6)
        .map(|i| response_with_tool("", "read_file", json!({"file": format!("f{i}.txt")})))
        .collect();
    responses.push(response_text_only("summary"));
    let provider = MockProvider::new(responses);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(
        AgentLoop::new().with_max_iterations(20).with_tool_budget(3),
        &provider,
        &exec,
        &["read_file"],
        None,
        &tx,
    )
    .await;

    assert_tool_protocol(&result.messages);
    assert_eq!(result.terminated_reason.as_deref(), Some("ToolBudgetExceeded"));
    let executed = result.messages.iter().filter(|m| m.role == MessageRole::Tool).count();
    assert_eq!(executed, 4, "loop should stop right after the call that exceeded the budget");
}

/// Denied / unanswerable permission requests still produce a Tool result,
/// and a missing permission handler does not block for the full timeout.
#[tokio::test]
async fn denied_write_still_answers_the_call() {
    let provider = MockProvider::new(vec![
        response_with_tools(vec![
            ("read_file", json!({"file": "a"})),
            ("write_file", json!({"path": "a", "content": "x"})),
        ]),
        response_text_only("done"),
    ]);
    let exec = executor(vec![
        Arc::new(EchoTool::new("read_file")),
        Arc::new(EchoTool::new("write_file").with_risk(RiskLevel::High)),
    ]);
    let (tx, rx) = tokio::sync::mpsc::channel(256);
    drop(rx); // no UI listening for permission requests

    let started = std::time::Instant::now();
    let result = run(AgentLoop::new(), &provider, &exec, &["read_file", "write_file"], None, &tx).await;

    assert!(started.elapsed() < Duration::from_secs(5), "waited for a permission nobody can answer");
    assert_tool_protocol(&result.messages);
    let write_result = result.messages.iter().find(|m| m.tool_name.as_deref() == Some("write_file")).unwrap();
    assert!(write_result.content.contains("denied"), "{}", write_result.content);
}

/// Permission timeout also answers the call (and is configurable).
#[tokio::test]
async fn permission_timeout_answers_the_call() {
    let provider = MockProvider::new(vec![
        response_with_tool("", "write_file", json!({"path": "a", "content": "x"})),
        response_text_only("done"),
    ]);
    let exec = executor(vec![Arc::new(EchoTool::new("write_file").with_risk(RiskLevel::High))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256); // listener alive but never answers

    let result = run(
        AgentLoop::new().with_permission_timeout(Duration::from_millis(100)),
        &provider,
        &exec,
        &["write_file"],
        None,
        &tx,
    )
    .await;

    assert_tool_protocol(&result.messages);
    let r = result.messages.iter().find(|m| m.role == MessageRole::Tool).unwrap();
    assert!(r.content.contains("timed out"), "{}", r.content);
}

/// Reads after a write must not be served from a stale cache.
#[tokio::test]
async fn write_invalidates_read_cache() {
    let provider = MockProvider::new(vec![
        response_with_tool("", "read_file", json!({"file": "a"})),
        response_with_tool("", "write_file", json!({"path": "a", "content": "x"})),
        response_with_tool("", "read_file", json!({"file": "a"})),
        response_text_only("done"),
    ]);
    let exec = executor(vec![
        Arc::new(CounterTool::new("read_file")),
        Arc::new(EchoTool::new("write_file").with_risk(RiskLevel::High)),
    ]);
    let perms = Arc::new(tokio::sync::Mutex::new(ToolPermissions::new()));
    perms.lock().await.allow_always("write_file");
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new(), &provider, &exec, &["read_file", "write_file"], Some(perms), &tx).await;

    assert_tool_protocol(&result.messages);
    let reads: Vec<_> = result
        .messages
        .iter()
        .filter(|m| m.tool_name.as_deref() == Some("read_file"))
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(reads, vec!["v1", "v2"], "second read was served from a stale cache");
}

/// Mixed read/write batches keep call order in the results.
#[tokio::test]
async fn mixed_batch_keeps_call_order() {
    let provider = MockProvider::new(vec![
        response_with_tools(vec![
            ("read_file", json!({"file": "1"})),
            ("write_file", json!({"path": "2", "content": "x"})),
            ("read_file", json!({"file": "3"})),
        ]),
        response_text_only("done"),
    ]);
    let exec = executor(vec![
        Arc::new(EchoTool::new("read_file")),
        Arc::new(EchoTool::new("write_file").with_risk(RiskLevel::High)),
    ]);
    let perms = Arc::new(tokio::sync::Mutex::new(ToolPermissions::new()));
    perms.lock().await.allow_always("write_file");
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new(), &provider, &exec, &["read_file", "write_file"], Some(perms), &tx).await;

    assert_tool_protocol(&result.messages);
    let order: Vec<_> = result
        .messages
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .map(|m| m.tool_name.clone().unwrap())
        .collect();
    assert_eq!(order, vec!["read_file", "write_file", "read_file"]);
}

/// Repeated identical calls are answered (not dropped), not executed again,
/// and a model that keeps repeating is stopped and asked for its answer.
#[tokio::test]
async fn repeated_calls_are_answered_without_executing() {
    let same = response_with_tool("", "read_file", json!({"file": "x"}));
    let provider = MockProvider::new(vec![
        same.clone(), same.clone(), same.clone(), same.clone(), same.clone(), same,
        response_text_only("done"),
    ]);
    let exec = executor(vec![Arc::new(CounterTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new().with_max_iterations(10), &provider, &exec, &["read_file"], None, &tx).await;

    assert_tool_protocol(&result.messages);
    let tool_outputs: Vec<&str> = result.messages.iter()
        .filter(|m| m.role == MessageRole::Tool).map(|m| m.content.as_str()).collect();
    assert!(tool_outputs.len() >= 2, "{tool_outputs:?}");
    assert!(
        tool_outputs.iter().all(|c| c.contains("v1") || c.contains("Not executed")),
        "the tool ran more than once: {tool_outputs:?}"
    );
    assert_eq!(result.terminated_reason.as_deref(), Some("LoopDetected"));
}

/// Cancelling must interrupt a stream that went silent, not wait for the
/// provider to send more data (Esc used to do nothing until then).
#[tokio::test]
async fn cancel_interrupts_a_stalled_stream() {
    use lazyllm_core::events::AgentActivity;
    use tokio_util::sync::CancellationToken;

    let provider = MockProvider::new(vec![vec![text_chunk("partial answer")]]).with_stall();
    let exec = executor(vec![]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let token = CancellationToken::new();
    let agent = AgentLoop::new().with_cancel_token(token.clone());

    let canceller = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        canceller.cancel();
    });
    let result = tokio::time::timeout(Duration::from_secs(5), run(agent, &provider, &exec, &[], None, &tx))
        .await
        .expect("cancel must end a stalled stream");
    assert_eq!(result.content, "partial answer");

    drop(tx);
    let mut saw_call = false;
    let mut saw_cancel = false;
    while let Some(ev) = rx.recv().await {
        match ev {
            AppEvent::AgentActivity(AgentActivity::ModelCall { .. }) => saw_call = true,
            AppEvent::AgentActivity(AgentActivity::Note(n)) if n.contains("cancelled") => saw_cancel = true,
            _ => {}
        }
    }
    assert!(saw_call, "ModelCall activity emitted");
    assert!(saw_cancel, "cancellation reported to the activity log");
}

/// Tool calls are announced (with an argument preview) before they run.
#[tokio::test]
async fn tool_calls_are_announced_to_the_activity_log() {
    use lazyllm_core::events::AgentActivity;

    let provider = MockProvider::new(vec![
        response_with_tool("", "echo", json!({"text": "hola"})),
        response_text_only("listo"),
    ]);
    let exec = executor(vec![Arc::new(EchoTool::new("echo"))]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new(), &provider, &exec, &["echo"], None, &tx).await;
    assert_eq!(result.content, "listo");
    drop(tx);
    let mut announced = None;
    let mut done = 0;
    while let Some(ev) = rx.recv().await {
        match ev {
            AppEvent::AgentActivity(AgentActivity::ToolCalls(calls)) => announced = Some(calls),
            AppEvent::AgentActivity(AgentActivity::ModelDone { .. }) => done += 1,
            _ => {}
        }
    }
    assert_eq!(announced, Some(vec![("echo".to_string(), "text=hola".to_string())]));
    assert_eq!(done, 2, "one ModelDone per model call");
}

/// The budget counts what the loop spends (output + context growth), not
/// the same large prompt re-sent on every call; and an exhausted budget
/// still ends with LlmResponseEnd so the UI stops waiting.
#[tokio::test]
async fn token_budget_ignores_resent_context_and_still_ends_the_response() {
    // Three calls with a 60k-token prompt each: 180k re-sent, ~0 grown.
    let big = |text: &str| vec![text_chunk(text), tool_call_chunk("echo", json!({"text": "x"})), final_chunk(60_000, 50)];
    let provider = MockProvider::new(vec![big("a"), big("b"), vec![text_chunk("final"), final_chunk(60_100, 50)]]);
    let exec = executor(vec![Arc::new(EchoTool::new("echo"))]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new().with_token_budget(100_000), &provider, &exec, &["echo"], None, &tx).await;
    assert_eq!(result.terminated_reason, None, "re-sent context is not spending");
    assert_eq!(result.content, "final");
    drop(tx);
    let mut ends = 0;
    while let Some(ev) = rx.recv().await {
        if matches!(ev, AppEvent::LlmResponseEnd { .. }) {
            ends += 1;
        }
    }
    assert_eq!(ends, 1);

    // Real growth past the budget: forced summary, and still one end event.
    let provider = MockProvider::new(vec![
        vec![tool_call_chunk("echo", json!({"text": "x"})), final_chunk(1_000, 50)],
        vec![tool_call_chunk("echo", json!({"text": "y"})), final_chunk(150_000, 50)],
        vec![text_chunk("summary of findings")],
    ]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new().with_token_budget(100_000), &provider, &exec, &["echo"], None, &tx).await;
    assert_eq!(result.terminated_reason.as_deref(), Some("BudgetExceeded"));
    assert_eq!(result.content, "summary of findings");
    drop(tx);
    let mut ends = 0;
    while let Some(ev) = rx.recv().await {
        if matches!(ev, AppEvent::LlmResponseEnd { .. }) {
            ends += 1;
        }
    }
    assert_eq!(ends, 1, "budget exit must still end the response");
}

/// A real answer without tool calls is accepted on the first call; only a
/// short "I'll do X" reply is nudged, and its text is retracted so the user
/// does not see two answers.
#[tokio::test]
async fn substantive_text_answer_is_not_re_asked() {
    use lazyllm_core::events::AgentActivity;

    let long = "La arquitectura es hexagonal. ".repeat(20);
    let provider = MockProvider::new(vec![response_text_only(&long)]);
    let exec = executor(vec![Arc::new(EchoTool::new("echo"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new(), &provider, &exec, &["echo"], None, &tx).await;
    assert_eq!(provider.call_count(), 1, "answered once, not re-asked");
    assert_eq!(result.content, long);

    let provider = MockProvider::new(vec![
        response_text_only("Voy a leer el archivo."),
        response_text_only("Listo, este es el resultado."),
    ]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new(), &provider, &exec, &["echo"], None, &tx).await;
    assert_eq!(provider.call_count(), 2, "short intent reply is nudged");
    assert_eq!(result.content, "Listo, este es el resultado.");
    drop(tx);
    let mut retracted = 0;
    while let Some(ev) = rx.recv().await {
        if matches!(ev, AppEvent::AgentActivity(AgentActivity::Retract(_))) {
            retracted += 1;
        }
    }
    assert_eq!(retracted, 1, "the nudged reply is withdrawn from the UI");
}

/// Explaining a blocked tool call is not "simulating" a tool call.
#[tokio::test]
async fn naming_a_tool_in_an_answer_is_not_simulation() {
    let text = "Dos llamadas a read_file y shell_command fueron bloqueadas por el modo PLAN, \
                así que respondo con lo que pude ver del manifiesto del workspace y de la estructura de carpetas. "
        .repeat(3);
    let provider = MockProvider::new(vec![response_text_only(&text)]);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    let result = run(AgentLoop::new(), &provider, &exec, &["read_file"], None, &tx).await;
    assert_eq!(provider.call_count(), 1);
    assert_eq!(result.content, text);
}

/// Runs `calls` tool calls (3.3K chars of output each) and returns the
/// overall prompt reuse (%) and the calls that rewrote an earlier message as
/// (call, message, reuse %).
async fn prompt_reuse_over_a_run(calls: usize, context_limit: usize) -> (usize, Vec<(usize, usize, u8)>) {
    use lazyllm_core::events::AgentActivity;
    use lazyllm_core::prompt_reuse::PrefixMeter;
    use mock_tool::MockTool;

    let mut responses: Vec<_> = (0..calls)
        .map(|i| response_with_tool("", "read_file", json!({"file": format!("f{i}.txt")})))
        .collect();
    responses.push(response_text_only("done"));
    let provider = MockProvider::new(responses).with_context_limit(context_limit);
    let exec = executor(vec![Arc::new(MockTool::new("read_file", &"line of a source file\n".repeat(150)))]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(512);
    let meter = Arc::new(std::sync::Mutex::new(PrefixMeter::default()));

    let agent = AgentLoop::new().with_max_iterations(calls + 5).with_prefix_meter(meter);
    let result = run(agent, &provider, &exec, &["read_file"], None, &tx).await;
    assert!(result.content.contains("done"));

    drop(tx);
    let mut rewrites = Vec::new();
    let (mut reused, mut total) = (0usize, 0usize);
    while let Some(ev) = rx.recv().await {
        if let AppEvent::AgentActivity(AgentActivity::ModelCall { iteration, reuse: Some(r), .. }) = ev {
            reused += r.reused;
            total += r.total;
            if let Some(at) = r.changed_at {
                rewrites.push((iteration, at, r.percent()));
            }
        }
    }
    (reused * 100 / total.max(1), rewrites)
}

/// Within one run every request should only append to the previous one, so
/// the runtime serves the whole earlier context from its KV cache. Rewriting
/// old messages (compacting tool results) makes it reprocess everything after
/// the change, so it must be rare and done in one go. Before this was fixed,
/// every call from the 5th on rewrote one message: 25% reuse overall.
#[tokio::test]
async fn long_runs_keep_the_prompt_prefix_stable() {
    let (pct, rewrites) = prompt_reuse_over_a_run(14, 32_768).await;
    assert!(rewrites.is_empty(), "requests rewrote earlier messages: {rewrites:?} (reuse {pct}%)");

    // A small context must compact, but in few batches.
    let (pct, rewrites) = prompt_reuse_over_a_run(14, 8_192).await;
    eprintln!("8K context: reuse {pct}%, rewrites {rewrites:?}");
    assert!(!rewrites.is_empty(), "a small context should compact");
    assert!(rewrites.len() <= 2, "compaction should be batched: {rewrites:?}");
    assert!(pct >= 60, "reuse {pct}% with rewrites {rewrites:?}");
}

/// Writing one file keeps the cached reads of the others (BUILD re-reads
/// only what changed).
#[tokio::test]
async fn a_write_invalidates_only_that_files_cached_reads() {
    let provider = MockProvider::new(vec![
        response_with_tool("", "read_file", json!({"file": "a"})),
        response_with_tool("", "read_file", json!({"file": "b"})),
        response_with_tool("", "write_file", json!({"path": "b", "content": "x"})),
        response_with_tool("", "read_file", json!({"file": "a"})),
        response_with_tool("", "read_file", json!({"file": "b"})),
        response_text_only("done"),
    ]);
    let exec = executor(vec![
        Arc::new(CounterTool::new("read_file")),
        Arc::new(EchoTool::new("write_file").with_risk(RiskLevel::High)),
    ]);
    let perms = Arc::new(tokio::sync::Mutex::new(ToolPermissions::new()));
    perms.lock().await.allow_always("write_file");
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new(), &provider, &exec, &["read_file", "write_file"], Some(perms), &tx).await;

    let reads: Vec<_> = result
        .messages
        .iter()
        .filter(|m| m.tool_name.as_deref() == Some("read_file"))
        .map(|m| m.content.as_str())
        .collect();
    // a: read once, then served from cache; b: re-read after the write.
    assert_eq!(reads, vec!["v1", "v2", "v1", "v3"]);
}

/// In PLAN, calls whose tools were all refused by the read-only guard do not
/// use the exploration budget.
#[tokio::test]
async fn refused_calls_do_not_spend_the_plan_budget() {
    use mock_tool::MockTool;
    // Small-tier budget is 5 calls; 4 refused + 5 real reads still answer.
    let mut responses = Vec::new();
    for i in 0..4 {
        responses.push(response_with_tool("", "shell_command", json!({"command": format!("rm f{i}")})));
    }
    for i in 0..5 {
        responses.push(response_with_tool("", "read_file", json!({"file": format!("f{i}")})));
    }
    responses.push(response_text_only("plan done"));
    let provider = MockProvider::new(responses);
    let exec = executor(vec![
        Arc::new(MockTool::new("read_file", "content")),
        Arc::new(MockTool::new("shell_command", "ran")),
    ]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    let history = vec![msg(MessageRole::System, "sys"), msg(MessageRole::User, "plan it")];
    let mut work = Vec::new();
    let tools = ["read_file", "shell_command"];
    let allowed = Some(tools.iter().map(|s| (*s).to_string()).collect());
    let profile = lazyllm_core::model_profile::ModelProfile::from_metadata("small:1b", Some("1.0B"), None);
    let result = AgentLoop::new()
        .with_profile(profile)
        .with_max_iterations(20)
        .run(&provider, &exec, &history, &mut work, &defs(&tools), &allowed, &tx, None, AgentMode::Plan)
        .await
        .unwrap();

    let reads = result.messages.iter().filter(|m| m.tool_name.as_deref() == Some("read_file") && m.content == "content").count();
    assert_eq!(reads, 5, "all real reads ran: {:#?}", result.messages.iter().map(|m| &m.content).collect::<Vec<_>>());
    assert!(result.content.contains("plan done"), "{}", result.content);
}

/// When a limit forces the final answer, the request repeats the last one
/// exactly (same messages, operating hint, tools and thinking flag) plus one
/// instruction, so the runtime serves it from its prompt cache and the model
/// still sees everything it explored.
#[tokio::test]
async fn the_forced_final_answer_extends_the_last_request() {
    use lazyllm_core::prompt_reuse::PrefixMeter;
    use mock_tool::MockTool;

    // Small tier: PLAN may spend 5 calls exploring; the 6th forces the answer.
    let mut responses: Vec<_> = (0..6)
        .map(|i| response_with_tool("", "read_file", json!({"file": format!("f{i}")})))
        .collect();
    responses.push(response_text_only("final answer"));
    let provider = MockProvider::new(responses);
    let exec = executor(vec![Arc::new(MockTool::new("read_file", &"source line\n".repeat(50)))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    let history = vec![msg(MessageRole::System, "sys"), msg(MessageRole::User, "plan it")];
    let mut work = Vec::new();
    let allowed = Some(vec!["read_file".to_string()]);
    let profile = lazyllm_core::model_profile::ModelProfile::from_metadata("small:1b", Some("1.0B"), None);
    let result = AgentLoop::new()
        .with_profile(profile)
        .run(&provider, &exec, &history, &mut work, &defs(&["read_file"]), &allowed, &tx, None, AgentMode::Plan)
        .await
        .unwrap();
    assert_eq!(result.content, "final answer");

    let requests = provider.captured_requests.lock().unwrap().clone();
    let (last_loop, final_req) = (&requests[requests.len() - 2], &requests[requests.len() - 1]);
    let mut meter = PrefixMeter::default();
    meter.measure("m", &last_loop.messages);
    let reuse = meter.measure("m", &final_req.messages).unwrap();
    assert_eq!(reuse.changed_at, None, "the final request must only append: {reuse:?}");
    assert_eq!(final_req.tools, last_loop.tools, "same tools declared (they are part of the cached prefix)");
    assert_eq!(final_req.thinking, last_loop.thinking);
    assert_eq!(final_req.tool_choice.as_deref(), Some("none"));
}

/// A long turn in a large context does not pay an extra model call to
/// summarise itself (it used to after 20 messages, whatever the context).
#[tokio::test]
async fn long_turns_in_a_large_context_make_no_summary_call() {
    let calls = 14;
    let mut responses: Vec<_> = (0..calls)
        .map(|i| response_with_tool("", "read_file", json!({"file": format!("f{i}.txt")})))
        .collect();
    responses.push(response_text_only("done"));
    let provider = MockProvider::new(responses).with_context_limit(131_072);
    let exec = executor(vec![Arc::new(EchoTool::new("read_file"))]);
    let (tx, _rx) = tokio::sync::mpsc::channel(256);

    let result = run(AgentLoop::new().with_max_iterations(30), &provider, &exec, &["read_file"], None, &tx).await;

    assert!(result.content.contains("done"), "{}", result.content);
    assert_eq!(provider.call_count(), calls + 1, "one model call per step, no summary call");
}
