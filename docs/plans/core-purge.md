# Plan: Purge `lazyllm-core` of TUI / Storage / Protocol Dependencies

**Status:** PLAN ONLY — no code changes proposed yet
**Created:** 2026-08-26
**Goal:** Reduce `lazyllm-core` from 20 → 13 dependencies by moving
TUI, storage, and protocol-adapter code to the crates that own those
concerns.

## Diagnosis

`lazyllm-core/Cargo.toml` depends on 7 crates that don't belong in a
core/domain crate:

| Dependency | Used by | Belongs to |
|---|---|---|
| `crossterm` | `events.rs:25` (`AppEvent::Input(KeyEvent)`), `shortcut.rs:1` | `lazyllm-tui` |
| `ratatui` | `theme.rs:44-52` (`to_ratatui_color`) | `lazyllm-tui` |
| `rusqlite` | `session.rs:153` (`impl From<rusqlite::Error>`) | `lazyllm-storage` |
| `rmcp` | `mcp.rs:16-88` (whole module) | `lazyllm-app` (or new `lazyllm-mcp`) |
| `dirs` | `skill.rs`, `workspace.rs` | `lazyllm-app` (filesystem concern) |
| `sha2` | `skill.rs` | `lazyllm-app` (skill hashing) |
| `shlex` | `shell_resolver.rs` | `lazyllm-tools` (shell parsing) |

Every downstream crate (`lazyllm-tools`, `lazyllm-storage`, `lazyllm-llm`)
that depends on `lazyllm-core` transitively compiles crossterm + ratatui +
rusqlite + rmcp — even if they never use TUI/SQLite/MCP.

## Target Layout

```
crates/lazyllm-core/
├── Cargo.toml          # 13 deps (was 20)
└── src/
    ├── lib.rs          # removed: theme, mcp
    ├── agent.rs
    ├── agent_tool.rs
    ├── chat.rs
    ├── config.rs
    ├── context.rs
    ├── editor.rs
    ├── error.rs
    ├── events.rs       # cleaned: Input/Mouse use a trait, not crossterm
    ├── guardian.rs
    ├── icons.rs
    ├── ipc.rs
    ├── llm.rs
    ├── memory.rs
    ├── message.rs
    ├── model.rs
    ├── mode.rs
    ├── permissions.rs
    ├── pipeline/
    ├── plan.rs
    ├── ports.rs
    ├── prelude.rs
    ├── sandbox.rs
    ├── security.rs
    ├── session.rs      # cleaned: From<rusqlite::Error> moved out
    ├── shortcut.rs     # cleaned: crossterm parsing moved to TUI
    ├── skill.rs        # cleaned: sha2 + dirs moved to lazyllm-app
    ├── text_utils.rs
    ├── tool.rs
    ├── typed_tool.rs
    ├── user_profile.rs
    ├── util.rs
    └── workspace.rs    # cleaned: dirs moved to lazyllm-app
```

## Phases

### Phase 0 — Preparation
- Document this plan
- Capture baseline: `cargo build --workspace` + tests pass
- Inventory all imports of the 7 deps to be purged

### Phase 1 — Move `theme.rs` to `lazyllm-tui`
- 61 LOC, the smallest move
- `lazyllm-tui` already has `components/` with theme-related code
- Update 13 import sites in `lazyllm-tui/src/components/*.rs`
- Drop `ratatui` from `lazyllm-core/Cargo.toml`

### Phase 2 — Move `mcp.rs` to `lazyllm-app/src/mcp/`
- 177 LOC
- `lazyllm-app` already has `mcp_client.rs`; consolidate
- Update 1 import site in `lazyllm-app/src/mcp_client.rs:9`
- Drop `rmcp` from `lazyllm-core/Cargo.toml`

### Phase 3 — Move `From<rusqlite::Error>` to `lazyllm-storage`
- `session.rs:153-158` is one `impl From` block
- Move to `lazyllm-storage/src/error.rs` (or wherever the storage layer
  already maps SQLite errors)
- Drop `rusqlite` from `lazyllm-core/Cargo.toml`

### Phase 4 — Abstract `AppEvent::Input` and `Mouse` behind a trait
- Replace `crossterm::event::KeyEvent` with a new `InputEvent` trait
  in `lazyllm-core` that `crossterm::KeyEvent` can implement in
  `lazyllm-tui`
- Same for `MouseEvent`
- Drop `crossterm` from `lazyllm-core/Cargo.toml`
- ⚠️ This is the most invasive change — touches every consumer of
  `AppEvent::Input` in the TUI

### Phase 5 — Move `shortcut.rs` crossterm parsing to TUI
- 349 LOC; the trait/model `ShortcutAction` stays in core
- The `crossterm::event::{KeyCode, KeyEvent, KeyModifiers}` parsing
  moves to `lazyllm-tui/src/input_keys.rs` (or similar)
- Update import sites in TUI

### Phase 6 — Move `sha2`, `dirs`, `shlex` to their proper crates
- `sha2` in `skill.rs` → `lazyllm-app` (or `lazyllm-tools` skill handler)
- `dirs` in `skill.rs`, `workspace.rs` → `lazyllm-app` (filesystem)
- `shlex` in `shell_resolver.rs` → `lazyllm-tools` (shell parsing)
- Each is small; the trick is identifying the right target crate

### Phase 7 — Cleanup
- `cargo build --workspace` must still pass
- All 131 tests pass
- `lazyllm-core/Cargo.toml` has 13 deps, not 20
- Document the final dep list in `docs/architecture/core-deps.md`

## Risks

| Risk | Mitigation |
|---|---|
| Phase 4 (InputEvent trait) is invasive | Do it last; if it's too risky, document and skip |
| `lazyllm-storage` may already have a SQLite error type | Audit before Phase 3 to avoid duplicate From impls |
| `lazyllm-app` may not be the right home for `mcp.rs` if we want to publish `lazyllm-core` separately | Decide crate target before Phase 2 |

## Success criteria

- [ ] `lazyllm-core/Cargo.toml` has ≤ 13 deps
- [ ] `cargo build --workspace` clean
- [ ] 131 tests pass
- [ ] `cargo clippy -p lazyllm-core` clean (after auto-fixes)
- [ ] No `crossterm`, `ratatui`, `rusqlite`, `rmcp` in `lazyllm-core`
