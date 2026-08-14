//! Filesystem watchers for hot-reloading skills and agents.
//!
//! Uses the `notify` crate to watch for changes to SKILL.md and agent .md files.
//! Events are debounced (2s) to coalesce rapid editor saves before triggering
//! a full reload via ChatService.
//!
//! Uses `tokio::sync::mpsc` so the debounce loop can `rx.recv().await` instead
//! of polling with `try_recv()`. The notify callback runs on a background
//! thread (inotify backend) and uses `tx.try_send(())` which is non-blocking.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher, Config};
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use crate::use_cases::chat_management::ChatService;

const DEBOUNCE_DELAY: Duration = Duration::from_secs(2);
const LOCK_WARN_THRESHOLD: Duration = Duration::from_secs(1);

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
        info!("skill_watcher: no .agents/skills/ dirs found to watch");
        return;
    }

    let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(64);

    let mut watcher = match RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                if matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) {
                    debug!(
                        "skill_watcher: event {:?} paths={:?}",
                        event.kind,
                        event.paths
                    );
                    // Accept any filesystem event in the skills directory.
                    // New subdirectories don't get their own inotify watch,
                    // so we catch the parent event and reload re-scans everything.
                    let _ = tx.try_send(());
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

    info!(
        "skill_watcher: watching {} director{} for changes: {:?}",
        watched,
        if watched == 1 { "y" } else { "ies" },
        watch_dirs
    );

    tokio::spawn(async move {
        let _watcher = watcher; // keep alive for the lifetime of the task

        loop {
            // Wait for the first event
            match rx.recv().await {
                Some(()) => debug!("skill_watcher: first event received, starting debounce"),
                None => {
                    warn!("skill_watcher: channel closed, exiting");
                    break;
                }
            }

            // Debounce: keep resetting the deadline while events keep arriving.
            // Only reload after DEBOUNCE_DELAY of silence.
            let mut deadline = tokio::time::Instant::now() + DEBOUNCE_DELAY;

            loop {
                tokio::select! {
                    biased;
                    event = rx.recv() => {
                        match event {
                            Some(()) => {
                                debug!("skill_watcher: event during debounce, resetting timer");
                                deadline = tokio::time::Instant::now() + DEBOUNCE_DELAY;
                            }
                            None => {
                                warn!("skill_watcher: channel closed during debounce, exiting");
                                return;
                            }
                        }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        // No events for DEBOUNCE_DELAY — reload now
                        debug!("skill_watcher: debounce elapsed, triggering reload");
                        break;
                    }
                }
            }

            // Acquire lock and reload
            let lock_start = tokio::time::Instant::now();
            let mut guard = chat_service.lock().await;
            let lock_elapsed = lock_start.elapsed();
            if lock_elapsed > LOCK_WARN_THRESHOLD {
                warn!(
                    "skill_watcher: took {:?} to acquire chat_service lock",
                    lock_elapsed
                );
            }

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
        info!("agent_watcher: directory {} does not exist", agents_dir.display());
        return;
    }

    let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(64);

    let mut watcher = match RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                if matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) {
                    if event.paths.iter().any(|p| p.extension().is_some_and(|e| e == "md")) {
                        debug!(
                            "agent_watcher: event {:?} paths={:?}",
                            event.kind,
                            event.paths
                        );
                        let _ = tx.try_send(());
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

        loop {
            // Wait for first event
            match rx.recv().await {
                Some(()) => debug!("agent_watcher: first event received, starting debounce"),
                None => {
                    warn!("agent_watcher: channel closed, exiting");
                    break;
                }
            }

            // Debounce: keep resetting the deadline while events keep arriving.
            let mut deadline = tokio::time::Instant::now() + DEBOUNCE_DELAY;

            loop {
                tokio::select! {
                    biased;
                    event = rx.recv() => {
                        match event {
                            Some(()) => {
                                debug!("agent_watcher: event during debounce, resetting timer");
                                deadline = tokio::time::Instant::now() + DEBOUNCE_DELAY;
                            }
                            None => {
                                warn!("agent_watcher: channel closed during debounce, exiting");
                                return;
                            }
                        }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        debug!("agent_watcher: debounce elapsed, triggering reload");
                        break;
                    }
                }
            }

            // Reload
            let lock_start = tokio::time::Instant::now();
            let mut guard = chat_service.lock().await;
            let lock_elapsed = lock_start.elapsed();
            if lock_elapsed > LOCK_WARN_THRESHOLD {
                warn!(
                    "agent_watcher: took {:?} to acquire chat_service lock",
                    lock_elapsed
                );
            }

            if let Err(e) = guard.load_agents(&agents_dir) {
                warn!("agent_watcher: reload failed: {}", e);
            } else {
                let count = guard.agent_registry().count();
                info!("agent_watcher: reloaded {} agents", count);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn dirs_config_dir() -> Option<PathBuf> {
    dirs::config_dir()
}
