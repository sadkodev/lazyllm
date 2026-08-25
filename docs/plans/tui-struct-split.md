# Plan: tui.rs God Struct Split

**Status:** PLAN ONLY — no code changes proposed
**Source:** `docs/fragility-map.md` Tier 1.1
**Estimated effort:** 3-5 days
**Risk:** HIGH

---

## The Problem

`crates/lazyllm-tui/src/tui.rs` (967 lines) contains:

1. **Tui struct** with 36 pub(crate) fields (god struct)
2. **Tui::new()** — 150 lines, 9 parameters, initializes all 36 fields
3. **Tui::run()** — ~650 lines, main event loop with tokio::select
4. **Tui::render()** — View dispatch (Normal, Help, WithPopup, etc.)
5. **~15 private helpers** — session management, MCP integration, shortcuts, etc.

**Graph evidence:**
- Top god node by out-degree (75 calls)
- 36 fields = every component state crosses this struct
- Any TUI change touches this file

---

## Proposed Split: Composition over Inheritance

Instead of one mega-struct, use composition:

```rust
// TuiState: pure UI components (no logic)
pub struct TuiState {
    pub input_area: InputArea,
    pub chat_area: ChatArea,
    pub header: Header,
    pub status_bar: StatusBar,
    pub thinking_bar: ThinkingBar,
    pub model_picker: ModelPicker,
    pub mcp_picker: McpPicker,
    pub action_menu: ActionMenu,
    pub shortcut_picker: ShortcutPicker,
    pub agent_status: AgentStatus,
}

// TuiHandlers: controllers and logic
pub struct TuiHandlers {
    pub session_ctrl: SessionController,
    pub commands_ctrl: CommandsController,
    pub model_ctrl: ModelController,
    pub config_repo: FileConfigRepository,
    pub tool_permissions: Arc<Mutex<ToolPermissions>>,
}

// TuiView: view state (no logic)
pub struct TuiView {
    pub current_view: View,
    pub explanation_buffer: String,
    pub is_waiting_explanation: bool,
    pub session_picker: SessionPicker,
    pub pending_messages: VecDeque<String>,
    pub pending_tool_input: Option<String>,
    pub agent_action_buffer: String,
    pub repetition_count: usize,
    pub last_tool_output: String,
    pub last_tool_call_hash: String,
    pub permission_bar: Option<PermissionBar>,
    pub pending_permission_tx: Option<oneshot::Sender<PermissionResponse>>,
}

// Tui: coordinator + I/O (event loop, channels)
pub struct Tui {
    pub state: TuiState,
    pub handlers: TuiHandlers,
    pub view: TuiView,
    pub terminal_manager: TerminalManager,
    pub chat_port: Arc<dyn ChatPort>,
    pub session_port: Option<Arc<dyn SessionPort>>,
    pub global_config: GlobalConfig,
    pub agent_ctx: AgentContext,
    pub event_sender: mpsc::Sender<AppEvent>,
    pub event_receiver: mpsc::Receiver<AppEvent>,
    pub active_cancel_token: Option<CancellationToken>,
    pub mcp_names: Option<Arc<RwLock<Vec<String>>>>,
    pub agent_handle: Option<Arc<RwLock<usize>>>,
    pub skill_handle: Option<Arc<RwLock<usize>>>,
    pub shared_tx: Option<SharedCommandTx>,
}
```

---

## Migration Path

### Phase 1: Add sub-structs (no breaking changes)

Add `TuiState`, `TuiHandlers`, `TuiView` alongside `Tui`. Move fields one at a time:

```rust
pub struct Tui {
    pub state: TuiState,
    pub handlers: TuiHandlers,
    pub view: TuiView,
    // Keep some fields directly during transition...
    pub event_sender: mpsc::Sender<AppEvent>, // I/O — stays
    // ...
}
```

Add proxy methods that delegate to sub-structs:
```rust
impl Tui {
    pub fn input_area(&mut self) -> &mut InputArea {
        &mut self.state.input_area
    }
    pub fn chat_area(&mut self) -> &mut ChatArea {
        &mut self.state.chat_area
    }
    // ... etc
}
```

**Compile errors guide the migration:** find each `self.field_name` and update to `self.state.field_name` or via the proxy method.

### Phase 2: Update call sites

For each call site in other files:
- `tui.input_area` → `tui.state.input_area` (or use proxy)
- `tui.session_ctrl` → `tui.handlers.session_ctrl`
- `tui.current_view` → `tui.view.current_view`

~40 files use Tui fields. Most are in `crates/lazyllm-tui/src/handle/`.

### Phase 3: Split Tui::run()

The main event loop can become:

```rust
impl Tui {
    pub async fn run(mut self) -> io::Result<()> {
        self.initialize().await;
        self.event_loop().await
    }

    async fn initialize(&mut self) -> io::Result<()> {
        self.initialize_session().await;
        // ...
    }

    async fn event_loop(&mut self) -> io::Result<()> {
        let mut reader = crossterm::event::EventStream::new();
        let mut tick_interval = tokio::time::interval(...);

        loop {
            self.render()?;
            tokio::select! {
                // ... event handling
            }
        }
    }
}
```

### Phase 4: Remove redundant code

After migration:
- Remove proxy methods
- Make state/handlers/view fields non-pub (or pub(super))
- Clean up unused imports

---

## Field-to-Sub-Struct Mapping

| Field (current) | Sub-struct | Justification |
|----------------|-----------|---------------|
| `input_area` | state | UI component |
| `chat_area` | state | UI component |
| `header` | state | UI component |
| `status_bar` | state | UI component |
| `thinking_bar` | state | UI component |
| `model_picker` | state | UI component |
| `mcp_picker` | state | UI component |
| `action_menu` | state | UI component |
| `shortcut_picker` | state | UI component |
| `agent_status` | state | UI component |
| `session_ctrl` | handlers | Controller |
| `commands_ctrl` | handlers | Controller |
| `model_ctrl` | handlers | Controller |
| `config_repo` | handlers | Persistence |
| `tool_permissions` | handlers | Authorization |
| `current_view` | view | View state |
| `explanation_buffer` | view | View state |
| `is_waiting_explanation` | view | View state |
| `session_picker` | view | View state |
| `pending_messages` | view | View state |
| `pending_tool_input` | view | View state |
| `agent_action_buffer` | view | View state |
| `repetition_count` | view | View state |
| `last_tool_output` | view | View state |
| `last_tool_call_hash` | view | View state |
| `permission_bar` | view | View state |
| `pending_permission_tx` | view | View state |
| `terminal_manager` | Tui (coordinator) | I/O boundary |
| `chat_port` | Tui (coordinator) | I/O boundary |
| `session_port` | Tui (coordinator) | I/O boundary |
| `global_config` | Tui (coordinator) | Shared state |
| `agent_ctx` | Tui (coordinator) | Shared state |
| `event_sender` | Tui (coordinator) | Channel |
| `event_receiver` | Tui (coordinator) | Channel |
| `active_cancel_token` | Tui (coordinator) | Cancellation |
| `mcp_names` | Tui (coordinator) | Shared counter |
| `agent_handle` | Tui (coordinator) | Shared counter |
| `skill_handle` | Tui (coordinator) | Shared counter |
| `shared_tx` | Tui (coordinator) | Channel |

**Distribution:**
- `state`: 10 fields (28%)
- `handlers`: 5 fields (14%)
- `view`: 12 fields (33%)
- `Tui` (coordinator): 9 fields (25%)

---

## Risks

### Risk 1: Borrow checker conflicts
Multiple sub-structs borrowing from `Tui` can create conflicts:
```rust
self.state.input_area.render(...);  // borrows state mutably
self.handlers.session_ctrl.open();    // tries to borrow handlers mutably
// ERROR: cannot borrow as mutable more than once
```

**Mitigation:** Extract methods that operate on multiple sub-structs to take them as separate parameters or use a RefCell pattern.

### Risk 2: Backwards compatibility
If external code (or future plugins) uses `tui.input_area`, this breaks.

**Mitigation:** Phase 1 adds proxy methods (`fn input_area(&mut self) -> &mut InputArea`) to preserve API.

### Risk 3: Async method complexity
`Tui::run()` is async and uses `tokio::select!`. Splitting it requires careful handling of borrows across await points.

**Mitigation:** Test thoroughly. Use `cargo build && cargo test && E&E` after each phase.

### Risk 4: P0.1/P0.2 regression
The event loop touches CriticAgent, CostGuard, LoopGuard logic indirectly via AppEvent.

**Mitigation:** E&E with minimax-m3:cloud after each phase to validate agent loop still works.

---

## Estimated Timeline

| Phase | Effort | Risk |
|-------|--------|------|
| 1. Add sub-structs + proxy methods | 1 day | LOW |
| 2. Migrate field access (compile-driven) | 1 day | MEDIUM |
| 3. Split Tui::run() into event_loop() | 0.5 day | MEDIUM |
| 4. Cleanup, tests, E&E | 1 day | LOW |
| 5. Buffer for unexpected issues | 1-2 days | — |
| **Total** | **3-5 days** | **MEDIUM** |

---

## Validation Checklist

Before merging:
- [ ] `cargo build --bin lazyllm` → 0 errors
- [ ] `cargo clippy --bin lazyllm` → no new warnings
- [ ] `cargo test -p lazyllm-app --tests` → 14/14 pass
- [ ] `cargo test -p lazyllm-core --lib shell_` → 37/37 pass
- [ ] E&E: qwen3:4b BUILD (version bump) — works
- [ ] E&E: qwen3:4b PLAN (tree exploration) — works
- [ ] E&E: qwen3:4b CHAT (conversation) — works
- [ ] E&E: minimax-m3:cloud BUILD — CriticAgent fires correctly
- [ ] Manual: terminal opens, mode switches, scrolling, shortcuts all work
- [ ] Visual regression: header, status bar, thinking bar render correctly

---

## When NOT to Do This

- Don't do this if there's no need to touch Tui in the next sprint
- Don't do this alongside other major refactors
- Don't do this without at least 3-5 dedicated days
- Don't do this without manual testing time

---

## Alternative: Simpler Tui Cleanup

If the full split is too risky, a simpler alternative:

1. Group related fields with sub-structs (`pub ui_state: UiStateBundle`)
2. Add helper methods `fn ui_state_mut(&mut self) -> (&mut InputArea, &mut ChatArea, ...)`
3. Don't change the Tui struct signature
4. Result: 50% of the benefit at 20% of the risk

This is a viable middle-ground that should be done regardless of the full split.

---

## Related Documents

- `docs/fragility-map.md` Tier 1.1
- `graphify-out/GRAPH_REPORT.md` — Top god node analysis
- `crates/lazyllm-tui/src/tui.rs` — Current implementation
