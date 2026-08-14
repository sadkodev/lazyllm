//! Filesystem watchers for hot-reloading skills and agents.
//!
//! Uses the `notify` crate to watch for changes to SKILL.md and agent .md files.
//! Events are debounced (2s) to coalesce rapid editor saves before triggering
//! a full reload via ChatService.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher, Config};
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::use_cases::chat_management::ChatService;

const DEBOUNCE_DELAY: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(500);

// ---------------------------------------------------------------------------
// Skill watcher
// ---------------------------------------------------------------------------

/// Spawn a background task that watches for SKILL.md file changes and reloads
/// the skill registry on change.
///
/// Watches:
///   - `.agents/skills/` (walking up from project_root)
///   - `~/.config/lazyllm/skills/` (global)
pub fn spawn_skill_watcher(
    project_root: PathBuf,
    chat_service: Arc<Mutex<ChatService>>,
) {
    let watch_dirs = collect_skill_watch_dirs(&project_root);

    if watch_dirs.is_empty() {
        tracing::info!("skill_watcher: no .agents/skills/ dirs found to watch");
        return;
    }

    let (tx, rx) = std::sync::mpsc::channel::<()>();

    let mut watcher = match RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)) {
                    // Accept any filesystem event in the skills directory.
                    // New subdirectories (e.g. .agents/skills/new-skill/) don't get
                    // their own inotify watch automatically, so we must catch the
                    // parent IN_CREATE event. SkillRegistry::load_all() re-scans
                    // everything and is efficient with dedup.
                    let _ = tx.send(());
                }
            }
        },
        Config::default(),
    ) {
        Ok(w) => w,
        Err(e) => {
            warn!("skill_watcher: failed to create watcher: {}", e);
            return;
        }
    };

    let mut watched = 0;
    for dir in &watch_dirs {
        if let Err(e) = watcher.watch(dir, RecursiveMode::Recursive) {
            warn!("skill_watcher: cannot watch {}: {}", dir.display(), e);
        } else {
            watched += 1;
        }
    }

    if watched == 0 {
        warn!("skill_watcher: no directories could be watched, skipping");
        return;
    }

    info!("skill_watcher: watching {} director{} for SKILL.md changes", watched, if watched == 1 { "y" } else { "ies" });

    tokio::spawn(async move {
        let _watcher = watcher; // keep alive for the lifetime of the task
        let mut last_event: Option<Instant> = None;

        loop {
            tokio::time::sleep(POLL_INTERVAL).await;

            // Drain all pending events (non-blocking)
            while rx.try_recv().is_ok() {
                last_event = Some(Instant::now());
            }

            if let Some(last) = last_event {
                if last.elapsed() >= DEBOUNCE_DELAY {
                    // Debounce period passed — reload
                    let mut guard = chat_service.lock().await;
                    match guard.load_skills_async(&project_root).await {
                        Ok(()) => {
                            let count = guard
                                .skill_registry()
                                .try_read()
                                .map(|r| r.count())
                                .unwrap_or(0);
                            info!("skill_watcher: reloaded {} skills", count);
                        }
                        Err(e) => warn!("skill_watcher: reload failed: {}", e),
                    }
                    last_event = None;
                }
            }
        }
    });
}

/// Collect all `.agents/skills/` directories by walking up from project_root,
/// plus the global `~/.config/lazyllm/skills/` directory.
fn collect_skill_watch_dirs(project_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    // Walk up from project_root looking for .agents/skills/
    let mut dir: &Path = project_root;
    loop {
        let skills_dir = dir.join(".agents").join("skills");
        if skills_dir.is_dir() {
            dirs.push(skills_dir);
        }
        match dir.parent() {
            Some(parent) if parent != dir => dir = parent,
            _ => break,
        }
    }

    // Global skills: ~/.config/lazyllm/skills/
    if let Some(config) = dirs_config_dir() {
        let global = config.join("lazyllm").join("skills");
        if global.is_dir() {
            dirs.push(global);
        }
    }

    dirs
}

// ---------------------------------------------------------------------------
// Agent watcher
// ---------------------------------------------------------------------------

/// Spawn a background task that watches for agent .md file changes and reloads
/// the agent registry on change.
pub fn spawn_agent_watcher(
    agents_dir: PathBuf,
    chat_service: Arc<Mutex<ChatService>>,
) {
    if !agents_dir.is_dir() {
        tracing::info!("agent_watcher: directory {} does not exist", agents_dir.display());
        return;
    }

    let (tx, rx) = std::sync::mpsc::channel::<()>();

    let mut watcher = match RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)) {
                    if event.paths.iter().any(|p| p.extension().is_some_and(|e| e == "md")) {
                        let _ = tx.send(());
                    }
                }
            }
        },
        Config::default(),
    ) {
        Ok(w) => w,
        Err(e) => {
            warn!("agent_watcher: failed to create watcher: {}", e);
            return;
        }
    };

    if let Err(e) = watcher.watch(&agents_dir, RecursiveMode::NonRecursive) {
        warn!("agent_watcher: cannot watch {}: {}", agents_dir.display(), e);
        return;
    }

    info!("agent_watcher: watching {} for agent .md changes", agents_dir.display());

    tokio::spawn(async move {
        let _watcher = watcher;
        let mut last_event: Option<Instant> = None;

        loop {
            tokio::time::sleep(POLL_INTERVAL).await;

            while rx.try_recv().is_ok() {
                last_event = Some(Instant::now());
            }

            if let Some(last) = last_event {
                if last.elapsed() >= DEBOUNCE_DELAY {
                    let mut guard = chat_service.lock().await;
                    if let Err(e) = guard.load_agents(&agents_dir) {
                        warn!("agent_watcher: reload failed: {}", e);
                    } else {
                        let count = guard.agent_registry().count();
                        info!("agent_watcher: reloaded {} agents", count);
                    }
                    last_event = None;
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Wrapper around `dirs::config_dir()` to avoid importing dirs in this module.
fn dirs_config_dir() -> Option<PathBuf> {
    dirs::config_dir()
}
