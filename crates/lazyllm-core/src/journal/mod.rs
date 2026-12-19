//! Session journal: a typed, append-only record of what happened in a
//! session (agent runs, tool calls, file changes).
//!
//! The harness appends; anything that wants history (session history,
//! diff navigation, replay, headless traces) reads. Readers never receive
//! copies pushed at them: they keep a [`Cursor`], ask for what is new with
//! [`Journal::since`], and can wait for new entries with
//! [`Journal::subscribe`]. Events are `Arc`ed, so reading is cheap however
//! large the outputs and diffs are.
//!
//! A persistent journal writes one JSON line per event to
//! `<dir>/<session>.jsonl` and reloads it when the session is opened again,
//! so the history of a session survives restarts.

// Small accessors: `#[must_use]` on each would be noise.
#![allow(clippy::must_use_candidate)]

pub mod diff;

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

pub use diff::{DiffLine, FileChange, FileVersion, Hunk};

pub type Seq = u64;

/// One agent run (one user request).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunId(pub u64);

/// One tool call within a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallId(pub u64);

/// Tool output kept in the journal; the model sees its own copy.
pub const MAX_OUTPUT_BYTES: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    RunStarted {
        run: RunId,
        model: String,
        mode: String,
        prompt: String,
    },
    ToolStarted {
        run: RunId,
        call: CallId,
        /// Sub-agent number, for calls made by a delegated sub-agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<u8>,
        tool: String,
        args: serde_json::Value,
    },
    ToolFinished {
        run: RunId,
        call: CallId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<u8>,
        tool: String,
        ok: bool,
        duration_ms: u64,
        output: String,
    },
    FileChanged {
        run: RunId,
        call: CallId,
        change: FileChange,
    },
    RunFinished {
        run: RunId,
        /// Why the run stopped early (`LoopDetected`, …), if it did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        input_tokens: u32,
        output_tokens: u32,
    },
}

impl EventKind {
    pub fn run(&self) -> RunId {
        match self {
            EventKind::RunStarted { run, .. }
            | EventKind::ToolStarted { run, .. }
            | EventKind::ToolFinished { run, .. }
            | EventKind::FileChanged { run, .. }
            | EventKind::RunFinished { run, .. } => *run,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalEvent {
    pub seq: Seq,
    /// Unix time, milliseconds.
    pub at_ms: i64,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// Where a reader is. `generation` changes when the journal switches to
/// another session: the reader must then drop what it built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub generation: u64,
    pub seq: Seq,
}

/// What a reader gets from [`Journal::since`].
#[derive(Debug, Clone)]
pub struct Delta {
    /// The session changed: discard everything, `events` is the full log.
    pub reset: bool,
    pub events: Vec<Arc<JournalEvent>>,
    pub cursor: Cursor,
}

#[derive(Default)]
struct State {
    session: Option<String>,
    generation: u64,
    events: Vec<Arc<JournalEvent>>,
    next_seq: Seq,
    next_run: u64,
    next_call: u64,
    file: Option<File>,
}

pub struct Journal {
    dir: Option<PathBuf>,
    state: RwLock<State>,
    notify: watch::Sender<Cursor>,
}

impl Default for Journal {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let cursor = self.cursor();
        f.debug_struct("Journal").field("dir", &self.dir).field("cursor", &cursor).finish_non_exhaustive()
    }
}

impl Journal {
    /// A journal that lives only as long as the process (headless runs,
    /// tests, `--isolated`).
    pub fn in_memory() -> Self {
        let state = State { next_seq: 1, next_run: 1, next_call: 1, ..State::default() };
        Self { dir: None, state: RwLock::new(state), notify: watch::channel(Cursor::default()).0 }
    }

    /// A journal persisted under `dir`, one file per session.
    pub fn persistent(dir: impl Into<PathBuf>) -> Self {
        Self { dir: Some(dir.into()), ..Self::in_memory() }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn session(&self) -> Option<String> {
        self.read().session.clone()
    }

    /// Make `session` the current one, loading its saved history. Does
    /// nothing if it already is.
    pub fn open_session(&self, session: &str) {
        let mut st = self.write();
        if st.session.as_deref() == Some(session) {
            return;
        }
        let path = self.dir.as_ref().map(|d| d.join(format!("{}.jsonl", file_stem(session))));
        let events = path.as_deref().map(load).unwrap_or_default();
        st.next_seq = events.last().map_or(1, |e| e.seq + 1);
        st.next_run = events.iter().map(|e| e.kind.run().0).max().unwrap_or(0) + 1;
        st.next_call = events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::ToolStarted { call, .. } | EventKind::ToolFinished { call, .. } | EventKind::FileChanged { call, .. } => {
                    Some(call.0)
                }
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1;
        st.events = events;
        st.session = Some(session.to_string());
        st.generation += 1;
        st.file = path.and_then(|p| {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
                .map_err(|e| tracing::warn!("JOURNAL_OPEN_FAILED | {} | {e}", p.display()))
                .ok()
        });
        let cursor = Cursor { generation: st.generation, seq: st.next_seq - 1 };
        drop(st);
        self.notify.send_replace(cursor);
    }

    pub fn new_run(&self) -> RunId {
        let mut st = self.write();
        let id = RunId(st.next_run);
        st.next_run += 1;
        id
    }

    pub fn new_call(&self) -> CallId {
        let mut st = self.write();
        let id = CallId(st.next_call);
        st.next_call += 1;
        id
    }

    /// Record an event; returns its sequence number.
    pub fn append(&self, mut kind: EventKind) -> Seq {
        if let EventKind::ToolFinished { output, .. } = &mut kind {
            truncate(output, MAX_OUTPUT_BYTES);
        }
        let mut st = self.write();
        let seq = st.next_seq;
        st.next_seq += 1;
        let event = Arc::new(JournalEvent { seq, at_ms: chrono::Utc::now().timestamp_millis(), kind });
        if let Some(file) = st.file.as_mut() {
            match serde_json::to_string(&*event) {
                Ok(line) => {
                    if let Err(e) = writeln!(file, "{line}") {
                        tracing::warn!("JOURNAL_WRITE_FAILED | {e}");
                    }
                }
                Err(e) => tracing::warn!("JOURNAL_ENCODE_FAILED | {e}"),
            }
        }
        st.events.push(event);
        let cursor = Cursor { generation: st.generation, seq };
        drop(st);
        self.notify.send_replace(cursor);
        seq
    }

    /// Position after the newest event.
    pub fn cursor(&self) -> Cursor {
        let st = self.read();
        Cursor { generation: st.generation, seq: st.next_seq - 1 }
    }

    /// Events after `cursor` (all of them if the session changed since).
    pub fn since(&self, cursor: Cursor) -> Delta {
        let st = self.read();
        let now = Cursor { generation: st.generation, seq: st.next_seq - 1 };
        let reset = cursor.generation != st.generation;
        let from = if reset { 0 } else { st.events.partition_point(|e| e.seq <= cursor.seq) };
        Delta { reset, events: st.events[from..].to_vec(), cursor: now }
    }

    /// Wake-ups for readers: the value is the newest cursor.
    pub fn subscribe(&self) -> watch::Receiver<Cursor> {
        self.notify.subscribe()
    }

    pub fn len(&self) -> usize {
        self.read().events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every file change of the session, oldest first.
    pub fn file_changes(&self) -> Vec<Arc<JournalEvent>> {
        self.read().events.iter().filter(|e| matches!(e.kind, EventKind::FileChanged { .. })).cloned().collect()
    }

    /// Changes to one file, oldest first.
    pub fn history_of(&self, path: &Path) -> Vec<Arc<JournalEvent>> {
        self.read()
            .events
            .iter()
            .filter(|e| matches!(&e.kind, EventKind::FileChanged { change, .. } if change.path == path))
            .cloned()
            .collect()
    }
}

/// Session ids are used as file names: keep them to safe characters.
fn file_stem(session: &str) -> String {
    let stem: String = session
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    if stem.is_empty() || stem.starts_with('.') { format!("s{stem}") } else { stem }
}

/// Read a saved journal; lines that do not parse (a torn last write, a
/// newer format) are skipped.
fn load(path: &Path) -> Vec<Arc<JournalEvent>> {
    let Ok(file) = File::open(path) else { return Vec::new() };
    let mut events: Vec<Arc<JournalEvent>> = Vec::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        match serde_json::from_str::<JournalEvent>(&line) {
            Ok(e) if events.last().is_none_or(|last| e.seq > last.seq) => events.push(Arc::new(e)),
            Ok(_) => {}
            Err(e) => tracing::warn!("JOURNAL_SKIP_LINE | {} | {e}", path.display()),
        }
    }
    events
}

fn truncate(s: &mut String, max: usize) {
    if s.len() > max {
        let cut = s.floor_char_boundary(max);
        s.truncate(cut);
        s.push_str("\n… [truncated]");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool_finished(run: RunId, call: CallId, output: &str) -> EventKind {
        EventKind::ToolFinished { run, call, agent: None, tool: "read_file".into(), ok: true, duration_ms: 3, output: output.into() }
    }

    #[test]
    fn readers_get_only_what_is_new() {
        let j = Journal::in_memory();
        j.open_session("s1");
        let start = j.cursor();
        let run = j.new_run();
        j.append(EventKind::RunStarted { run, model: "m".into(), mode: "Build".into(), prompt: "hi".into() });
        let d = j.since(start);
        assert!(!d.reset);
        assert_eq!(d.events.len(), 1);
        j.append(tool_finished(run, j.new_call(), "ok"));
        let d2 = j.since(d.cursor);
        assert_eq!(d2.events.len(), 1);
        assert!(matches!(d2.events[0].kind, EventKind::ToolFinished { .. }));
        assert!(j.since(d2.cursor).events.is_empty());
    }

    #[test]
    fn switching_session_resets_readers() {
        let j = Journal::in_memory();
        j.open_session("a");
        let run = j.new_run();
        j.append(EventKind::RunStarted { run, model: "m".into(), mode: "Chat".into(), prompt: "x".into() });
        let c = j.cursor();
        j.open_session("b");
        let d = j.since(c);
        assert!(d.reset);
        assert!(d.events.is_empty(), "in-memory session b starts empty");
    }

    #[test]
    fn subscribers_are_woken() {
        let j = Journal::in_memory();
        let mut rx = j.subscribe();
        j.open_session("s");
        j.append(EventKind::RunStarted { run: j.new_run(), model: "m".into(), mode: "Build".into(), prompt: "p".into() });
        assert!(rx.has_changed().unwrap());
        assert_eq!(rx.borrow_and_update().seq, 1);
    }

    #[test]
    fn persisted_sessions_reload_and_continue() {
        let dir = tempfile::tempdir().unwrap();
        {
            let j = Journal::persistent(dir.path());
            j.open_session("chat 1/x");
            let run = j.new_run();
            let call = j.new_call();
            j.append(EventKind::RunStarted { run, model: "m".into(), mode: "Build".into(), prompt: "edit".into() });
            let change = FileChange::compute("a.txt", Some(b"1\n"), Some(b"2\n")).unwrap();
            j.append(EventKind::FileChanged { run, call, change });
            j.append(EventKind::RunFinished { run, reason: None, input_tokens: 10, output_tokens: 5 });
        }
        // The session id was made file-safe.
        assert!(dir.path().join("chat_1_x.jsonl").exists());

        let j = Journal::persistent(dir.path());
        j.open_session("chat 1/x");
        assert_eq!(j.len(), 3);
        assert_eq!(j.file_changes().len(), 1);
        assert_eq!(j.history_of(Path::new("a.txt")).len(), 1);
        // Ids continue after the saved ones.
        assert_eq!(j.new_run(), RunId(2));
        assert_eq!(j.new_call(), CallId(2));
        assert_eq!(j.append(EventKind::RunStarted { run: RunId(2), model: "m".into(), mode: "Build".into(), prompt: "again".into() }), 4);
    }

    #[test]
    fn torn_lines_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let ok = serde_json::to_string(&JournalEvent {
            seq: 1,
            at_ms: 0,
            kind: EventKind::RunStarted { run: RunId(1), model: "m".into(), mode: "Build".into(), prompt: "p".into() },
        })
        .unwrap();
        std::fs::write(dir.path().join("s.jsonl"), format!("{ok}\n{{\"seq\":2,\"ty")).unwrap();
        let j = Journal::persistent(dir.path());
        j.open_session("s");
        assert_eq!(j.len(), 1);
    }

    #[test]
    fn tool_output_is_bounded() {
        let j = Journal::in_memory();
        j.open_session("s");
        j.append(tool_finished(RunId(1), CallId(1), &"ñ".repeat(10_000)));
        let d = j.since(Cursor::default());
        let EventKind::ToolFinished { output, .. } = &d.events[0].kind else { panic!() };
        assert!(output.len() <= MAX_OUTPUT_BYTES + 20);
    }

    #[test]
    fn events_serialize_flat() {
        let e = JournalEvent { seq: 7, at_ms: 1, kind: EventKind::RunFinished { run: RunId(1), reason: None, input_tokens: 1, output_tokens: 2 } };
        let json = serde_json::to_value(&e).unwrap();
        assert_eq!(json["type"], "run_finished");
        assert_eq!(json["seq"], 7);
        assert!(json.get("reason").is_none());
    }
}
