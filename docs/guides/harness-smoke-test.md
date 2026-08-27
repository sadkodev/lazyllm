# Harness Smoke Test via Headless Mode

**Why headless:** The TUI path and the headless path share the same
harness (`ChatService` → `run_agent_loop` → `agent_loop.rs` → all the
new `chat/*` submodules). Running headless lets us exercise the harness
end-to-end without spinning up a TUI, so any regression from the
chat-management split surfaces immediately.

## Prerequisites

- `cargo build --release -p lazyllm-cli` (binary at `target/release/lazyllm`)
- Ollama running on `localhost:11434` with `qwen3:4b` pulled
  (configurable in `~/.config/lazyllm/lazyllm.toml`)
- A scratch directory for the agent to write into

## Layer A — Smoke test (no LLM calls)

Verifies the refactor wired all submodules together. Hits every
public accessor that goes through a `chat/*` submodule:

```bash
printf '/inspect\n/exit\n' | ./target/release/lazyllm --headless
```

**Expected output:**

```
╔══ SYSTEM STATE ══╗
  Model: qwen3:4b
  Context limit: 40960
  Agent mode: None
  Tools defined: 7
  Agents loaded: 3
  Skills loaded: 0
  Active chats: 1
╚═════════════════════╝
```

**What this proves:**
| Output line | Submodule exercised |
|---|---|
| `Model: qwen3:4b` | `LlmCoordinator::current_model` |
| `Context limit: 40960` | `LlmCoordinator::context_limit` |
| `Tools defined: 7` | `ToolRegistry::definitions` |
| `Agents loaded: 3` | `AgentManager::registry` |
| `Skills loaded: 0` | `SkillRegistryWrapper::handle` |
| `Active chats: 1` | `ChatSessionService::list_chat_sessions` |

Additional smoke commands worth running:
- `/tools` — lists all 7 tool definitions via `ToolRegistry::definitions()`
- `/agents` — lists agents via `AgentManager::list_agents()`
- `/mode build` then `/inspect` — verifies mode state persists in stdin loop

## Layer B — End-to-end harness test

Drives the full agent loop with a small local model (`qwen3:4b`). The
prompt asks the agent to do something concrete that requires tool calls
so we exercise the loop, the permission flow, and the event consumer.

### Quick variant (5 seconds, one tool call)

```bash
cd /tmp && rm -rf lazyllm-verify-write && mkdir lazyllm-verify-write \
  && cd lazyllm-verify-write \
  && printf '/mode build\nuse the write_file tool to create a file called hi.txt with content hi. call the tool.\n/exit\n' \
    | timeout 90 /path/to/lazyllm --headless --debug
```

**Expected (truncated for brevity):**
```
build> [spawn] agent_loop start | mode=Build | input=86chars
[auto-allow] write_file  args={"content":"hi","path":"hi.txt"}

[thinking...] [event] Other
[✓ write_file] Successfully wrote to hi.txt
- Created hi.txt with content "hi" using write_file.
─── [tokens: in=5273 out=762]
[spawn] agent_loop done | elapsed=31496ms
build>
[goodbye]
```

**What this proves:**
- `LlmCoordinator::provider()` returns a working ollama stream ✅
- `ToolRegistry::executor()` is reachable from `agent_loop` ✅
- `PermissionsHolder::handle()` exposes the `Arc<Mutex<ToolPermissions>>` correctly ✅
- `RequestToolPermission` event reaches the consumer and the response
  flows back to `agent_loop` ✅
- `AgentLoopToolResult` event reaches the consumer ✅
- `LlmResponseEnd` with token counts emitted ✅
- `agent_loop done` instrumentation prints elapsed time ✅
- The file `hi.txt` actually exists in the working directory ✅

### Full variant (5 minutes, multi-step task)

```bash
cd /tmp && rm -rf lazyllm-verify-todo && mkdir lazyllm-verify-todo \
  && cd lazyllm-verify-todo \
  && printf '/mode build\nCreate a minimal Rust todo CLI app: cargo init, add clap, write add/list/done subcommands, run cargo test.\n/exit\n' \
    | timeout 300 /path/to/lazyllm --headless --debug 2>&1 | tee headless-todo.log
```

This exercises many iterations of the agent loop, including:
- The simulation guardrail (`AGENT_LOOP_SIMULATION`) when the model
  writes pseudo-commands in text instead of calling tools.
- The LoopGuard (`AGENT_LOOP_GUARD | LOOP DETECTED`) when the model
  calls the same tool with identical args too many times.
- The token budget guard (`AGENT_LOOP_BUDGET_EXCEEDED`) when the
  conversation crosses the 100k token budget.

If the harness is healthy, the log should contain at least one
`OLLAMA_TOOL_CALLS` line showing tool names were emitted by ollama,
at least one `AGENT_LOOP | iteration=N | tool_calls=M` line, and
finish with `LlmResponseEnd`.

## Layer C — Diagnostic instrumentation (always on)

These two `info!` traces were added permanently in Phase 10 of the
chat-management split refactor. They make previously-silent harness
events visible in the debug log:

### 1. `AGENT_PERMISSION_WAIT` and `AGENT_PERMISSION_RESOLVED`

Location: `crates/lazyllm-app/src/agent_loop.rs:628-650`

```
AGENT_PERMISSION_WAIT    | tool=write_file | risk=Medium | waiting_for_user (max 120s)
AGENT_PERMISSION_RESOLVED | tool=write_file | allowed=true | remember=true
```

This was the **root cause of the original "todo-rs hang"**: the agent
finished streaming, requested permission to write a file, and then sat
silent for up to 120 seconds waiting for the user to approve. With this
log line, the silent wait is now visible in the debug log so the
mystery never recurs.

### 2. Headless event-consumer trace

Location: `crates/lazyllm-cli/src/headless.rs:39-77`

Every `AppEvent` that the consumer receives but doesn't explicitly
render is now logged as `[event] <EventName>` to stderr. This means
silent drops (e.g. `AgentPipelineStarted`, `SkillsLoaded`) are visible
in the smoke-test output instead of disappearing.

### 3. Headless spawn timing

Location: `crates/lazyllm-cli/src/headless.rs:253-264`

```
[spawn] agent_loop start | mode=Build | input=86chars
[spawn] agent_loop done | elapsed=31496ms
```

Lets you see at a glance whether the agent finished quickly or
blocked for the full 5-minute timeout.

## Verification checklist (run after every refactor that touches `chat/`)

1. [ ] `cargo build --release -p lazyllm-cli` succeeds
2. [ ] Layer A: `/inspect` shows non-zero tools/agents/chats
3. [ ] Layer B quick: `write_file` tool actually creates a file
4. [ ] Layer B quick: log contains `AGENT_PERMISSION_WAIT` then `AGENT_PERMISSION_RESOLVED`
5. [ ] Layer B quick: log contains `OLLAMA_TOOL_CALLS`
6. [ ] Layer B quick: log contains `LlmResponseEnd` with token counts
7. [ ] Layer B quick: `[spawn] agent_loop done | elapsed=Xms` prints
8. [ ] No `[FATAL]` lines in the output

If any step fails, bisect via:
```
git log --oneline -- crates/lazyllm-app/src/use_cases/chat/<suspect>.rs
```

## What the headless path does NOT exercise

The following TUI-only paths are not covered by headless mode:
- `Tui` rendering, ratatui layout, raw-mode handling
- `PermissionBar` UI rendering (we only test the underlying event)
- Watcher-triggered agent/skill reload
- Slash commands handled by TUI (`:q`, `:w`, `:e`, etc.)
- Input buffer / vim mode

For those, run the TUI directly: `./target/release/lazyllm` (no
`--headless` flag).
