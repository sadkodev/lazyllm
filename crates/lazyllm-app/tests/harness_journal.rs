//! The session journal records what a run did: run boundaries, every tool
//! call, and the exact change each call made to each file (through file
//! tools or the shell), with sub-agent calls labelled.

use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures::Stream;
use lazyllm_app::agent_loop::{AgentLoop, DELEGATE_TOOL};
use lazyllm_core::events::{AppEvent, ModelInfo};
use lazyllm_core::journal::{Cursor, DiffLine, EventKind, Journal};
use lazyllm_core::llm::{LlmError, LlmMessage, LlmRequest, NativeToolCall, StreamChunk, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::model_profile::ModelProfile;
use lazyllm_core::permissions::ToolPermissions;
use lazyllm_llm::provider::{LlmProvider, StatusLLM};
use lazyllm_tools::handlers::{file_replace::FileReplaceTool, file_write::FileWriteTool, read_file::ReadFileTool, shell_command::ShellCommandTool};
use lazyllm_tools::tool_executor::ToolExecutor;
use serde_json::{Value, json};

type Script = dyn Fn(&LlmRequest, usize) -> Vec<StreamChunk> + Send + Sync;

struct ScriptedProvider {
    script: Box<Script>,
    calls: AtomicUsize,
}

#[async_trait]
impl LlmProvider for ScriptedProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let chunks = (self.script)(request, n);
        Ok(Box::pin(futures::stream::iter(chunks.into_iter().map(Ok))))
    }
    async fn generate_status(&self) -> Result<StatusLLM, LlmError> {
        Ok(StatusLLM::Ready)
    }
    async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec!["scripted".into()])
    }
    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Ok(vec![])
    }
    fn get_context_limit(&self) -> usize {
        32768
    }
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

fn is_subagent(req: &LlmRequest) -> bool {
    req.messages.iter().any(|m| m.role == MessageRole::User && m.content.starts_with("TASK:"))
}

fn tool_turns(req: &LlmRequest) -> usize {
    req.messages.iter().filter(|m| m.role == MessageRole::Assistant && m.tool_calls.is_some()).count()
}

/// Runs the scripted turns (one batch of calls per model call, then "done")
/// in `root` with real file and shell tools, recording into a journal.
async fn run_in(root: &Path, turns: Vec<Vec<(&'static str, Value)>>, profile: &str) -> (Arc<Journal>, Vec<String>) {
    let provider = ScriptedProvider {
        script: Box::new(move |req, _| {
            if is_subagent(req) {
                return if tool_turns(req) == 0 { calls(vec![("read_file", json!({"file": "a.txt"}))]) } else { text("sub report") };
            }
            match turns.get(tool_turns(req)) {
                Some(batch) => calls(batch.clone()),
                None => text("done"),
            }
        }),
        calls: AtomicUsize::new(0),
    };
    let mut exec = ToolExecutor::new(root.to_path_buf());
    exec.register_tool(Arc::new(ReadFileTool));
    exec.register_tool(Arc::new(FileWriteTool));
    exec.register_tool(Arc::new(FileReplaceTool));
    exec.register_tool(Arc::new(ShellCommandTool));
    let names = ["read_file", "write_file", "replace_in_file", "shell_command"];
    let defs: Vec<ToolDefinition> = names
        .iter()
        .map(|n| ToolDefinition { name: (*n).into(), description: "t".into(), parameters: json!({"type": "object"}) })
        .collect();
    let mut perms = ToolPermissions::new();
    perms.allow_always("write_file");
    perms.allow_always("replace_in_file");
    perms.allow_always("shell_command");

    let journal = Arc::new(Journal::in_memory());
    journal.open_session("test");
    let mut p = ModelProfile::from_name(profile);
    p.supports_tools = true;
    let agent = AgentLoop::new().with_profile(p).with_journal(Arc::clone(&journal));

    let history = vec![
        LlmMessage { role: MessageRole::System, content: "SYSTEM".into(), tool_call_id: None, tool_name: None, tool_calls: None },
        LlmMessage { role: MessageRole::User, content: "edit the files".into(), tool_call_id: None, tool_name: None, tool_calls: None },
    ];
    let mut work = Vec::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let diffs = tokio::spawn(async move {
        let mut diffs = Vec::new();
        while let Some(e) = rx.recv().await {
            if let AppEvent::AgentLoopToolResult { diff: Some(d), .. } = e {
                diffs.push(d);
            }
        }
        diffs
    });
    let allowed = Some(names.iter().map(|s| (*s).to_string()).collect());
    agent
        .run(&provider, &exec, &history, &mut work, &defs, &allowed, &tx, Some(Arc::new(tokio::sync::Mutex::new(perms))), AgentMode::Build)
        .await
        .expect("run succeeds");
    drop(tx);
    (journal, diffs.await.unwrap())
}

fn kinds(journal: &Journal) -> Vec<EventKind> {
    journal.since(Cursor::default()).events.iter().map(|e| e.kind.clone()).collect()
}

#[tokio::test]
async fn file_tools_are_journaled_with_exact_hunks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.py"), "A = 1\nB = 2\nC = 3\n").unwrap();
    let (journal, diffs) = run_in(
        dir.path(),
        vec![
            vec![("read_file", json!({"file": "settings.py"}))],
            vec![("replace_in_file", json!({"path": "settings.py", "old_string": "B = 2", "new_string": "B = 20"}))],
            vec![("write_file", json!({"path": "new.py", "content": "print('hi')\n"}))],
        ],
        "mid:8b",
    )
    .await;

    let events = kinds(&journal);
    assert!(matches!(&events[0], EventKind::RunStarted { prompt, mode, .. } if prompt == "edit the files" && mode == "Build"));
    assert!(matches!(events.last().unwrap(), EventKind::RunFinished { reason: None, .. }));
    let started = events.iter().filter(|e| matches!(e, EventKind::ToolStarted { .. })).count();
    let finished = events.iter().filter(|e| matches!(e, EventKind::ToolFinished { ok: true, .. })).count();
    assert_eq!((started, finished), (3, 3));

    let changes = journal.file_changes();
    assert_eq!(changes.len(), 2, "{events:#?}");
    let EventKind::FileChanged { change: edit, call: edit_call, .. } = &changes[0].kind else { unreachable!() };
    assert_eq!(edit.path, Path::new("settings.py"));
    assert_eq!((edit.added, edit.removed), (1, 1));
    let lines = &edit.hunks[0].lines;
    assert!(lines.contains(&DiffLine::Removed("B = 2".into())) && lines.contains(&DiffLine::Added("B = 20".into())));
    // The change belongs to the replace_in_file call.
    assert!(events.iter().any(|e| matches!(e, EventKind::ToolStarted { call, tool, .. } if call == edit_call && tool == "replace_in_file")));

    let EventKind::FileChanged { change: created, .. } = &changes[1].kind else { unreachable!() };
    assert!(created.is_created() && created.path == Path::new("new.py") && created.added == 1);

    // The UI gets the same diff (no git needed).
    assert_eq!(diffs.len(), 2);
    assert!(diffs[0].contains("-B = 2\n+B = 20\n"), "{}", diffs[0]);
    assert!(diffs[1].starts_with("--- /dev/null\n+++ b/new.py"), "{}", diffs[1]);
}

#[tokio::test]
async fn shell_edits_are_journaled_too() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.py"), "load_cfg()\n").unwrap();
    let (journal, _) = run_in(
        dir.path(),
        vec![
            vec![("shell_command", json!({"command": "sed -i 's/load_cfg/load_config/' app.py"}))],
            vec![("shell_command", json!({"command": "echo 'x = 1' > made.py"}))],
            vec![("shell_command", json!({"command": "cat app.py"}))],
        ],
        "mid:8b",
    )
    .await;
    let paths: Vec<_> = journal
        .file_changes()
        .iter()
        .map(|e| match &e.kind {
            EventKind::FileChanged { change, .. } => (change.path.display().to_string(), change.added, change.removed),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(paths, vec![("app.py".to_string(), 1, 1), ("made.py".to_string(), 1, 0)], "{:#?}", kinds(&journal));
}

#[tokio::test]
async fn refused_and_failed_calls_are_recorded_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("keep.py"), "SECRET = 1\n").unwrap();
    let (journal, _) = run_in(
        dir.path(),
        vec![
            // Blind overwrite of an unread file: refused by the harness.
            vec![("write_file", json!({"path": "keep.py", "content": "gone\n"}))],
            // Edit whose anchor does not exist: the tool fails.
            vec![("replace_in_file", json!({"path": "keep.py", "old_string": "NOPE", "new_string": "x"}))],
        ],
        "mid:8b",
    )
    .await;
    let events = kinds(&journal);
    let failed = events.iter().filter(|e| matches!(e, EventKind::ToolFinished { ok: false, .. })).count();
    assert_eq!(failed, 2, "{events:#?}");
    assert!(journal.file_changes().is_empty());
    assert_eq!(std::fs::read_to_string(dir.path().join("keep.py")).unwrap(), "SECRET = 1\n");
}

#[tokio::test]
async fn subagent_calls_join_the_parent_run_with_a_label() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let (journal, _) = run_in(
        dir.path(),
        vec![vec![(DELEGATE_TOOL, json!({"tasks": [{"goal": "one"}, {"goal": "two"}]}))]],
        "big:cloud",
    )
    .await;
    let events = kinds(&journal);
    let runs: std::collections::HashSet<_> = events.iter().map(EventKind::run).collect();
    assert_eq!(runs.len(), 1, "sub-agents must not open runs of their own: {events:#?}");
    let labels: std::collections::BTreeSet<_> = events
        .iter()
        .filter_map(|e| match e {
            EventKind::ToolStarted { agent: Some(n), tool, .. } if tool == "read_file" => Some(*n),
            _ => None,
        })
        .collect();
    assert_eq!(labels, [1, 2].into_iter().collect());
    assert_eq!(events.iter().filter(|e| matches!(e, EventKind::RunStarted { .. })).count(), 1);
    assert_eq!(events.iter().filter(|e| matches!(e, EventKind::RunFinished { .. })).count(), 1);
}
