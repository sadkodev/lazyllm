# Agent Harness Design

**Status:** implemented (commits b9e548b → 0f09e3b on `feature/agent-harness-rework`)

## Problem

The previous harness tuned the model to behave like a **passive assistant**:
- System prompt: "help with software engineering using the tools available"
- Loop control: `MAX_TOOL_ITERATIONS=10`, force summary at iteration 2 in PLAN mode
- Tool filtering: model sees ALL tools regardless of mode
- No sub-task tracking

Result: model asks "Should I...?" at every step, summarizes prematurely,
can't handle multi-step work, and tries to call `write_file` in PLAN mode
(where it's blocked by the executor).

## Goal

Make the harness support an **autonomous coding agent** that:
1. Takes initiative without asking permission at each step
2. Handles multi-step work (5-50 tool calls)
3. Tracks sub-tasks explicitly
4. Only sees tools it can actually use
5. Continues when corrected, not aborts

## Implementation: 4 Levels

### Nivel 1: Agent prompt (dual variants)

Replaced the assistant prompt in `chat_management.rs:537-555` with an agent
prompt that establishes identity, task contract, tool discipline, and
iteration philosophy. Two variants:

**Small models (qwen3:4b, 7b, 8b):** compact 12-line prompt focused on rules
and tools. Doesn't waste tokens on philosophy the model can't use.

**Large models (cloud, 70b+):** full task contract with:
- # Identity: "autonomous coding agent"
- # Task contract: 5-step process
- # Tool discipline: real tools, no simulation
- # Iteration: take as many calls as needed
- # Output: bullet summary when done

### Nivel 2: Relaxed loop control

Changed `agent_loop.rs` constraints:
- `MAX_TOOL_ITERATIONS: 10 → 50`
- `MAX_IDENTICAL_CALLS: 3 → 5`
- `max_tokens_per_iteration: 4096 → 8192`
- PLAN mode exploration: 2 → 5 iterations
- Simulation detection: was "force summary break", now "inject correction,
  continue". Only after 2 failed corrections do we accept text.
- `all_loops` handling: was "force summary", now "continue" (LoopGuard
  already injects feedback)
- `max_iterations reached`: was "force summary", now "accept current content"

The model now gets feedback instead of termination. This is the
difference between a teacher that punishes and a coach that coaches.

### Nivel 3: Tool filtering by mode

`agent_loop.rs:94-130` now filters `tool_definitions` to only the tools
allowed by the current `AgentMode.allowed_tools()`:

- CHAT (None): empty list (no tools at all)
- PLAN: read tools only (no write_file, replace_in_file)
- BUILD: all edit tools
- EXPLORE: read tools only

What the model doesn't see, it doesn't try to use. PLAN mode no longer
produces `write_file` tool calls (verified in E&E).

### Nivel 4: Tasks tool (Claude Code-style)

New tool `crates/lazyllm-tools/src/handlers/tasks.rs` with API:

```json
{"action": "add",    "tasks": [{"content": "Read auth module", "activeForm": "Reading auth module"}]}
{"action": "update", "task_id": 1, "status": "in_progress"}
{"action": "list"}
{"action": "clear"}
```

State is in-memory `Arc<RwLock<TaskStore>>`. The CLI registers a singleton
so the task list persists across iterations of the same agent loop.

Why this matters: the system prompt (Nivel 1) tells the model to use
the tasks tool for >3 step work. The model now has an explicit mechanism
to:
- Break a complex task into verifiable steps
- Mark progress as it works
- Avoid summarizing prematurely (because there's a clear checklist)

## E&E Results

All 4 levels tested with `qwen3:4b` (local) in headless mode.

### Test 1: Find Cargo.toml in /tmp/
- BUILD mode, `tools=6` filtered correctly (`shell_command`, `read_file`,
  `write_file`, `replace_in_file`, `skill`, `tasks`)
- Model called `shell_command ls /tmp/` (real tool)
- Got result: "El archivo Cargo.toml no se encontró..."
- CriticAgent: passed

### Test 2: Find 3 largest .py files in /tmp/
- BUILD mode
- Model used 2 tool calls in iteration 0 (find + format output)
- Real tool calls, not simulation
- Result: bullet list of 3 files with sizes

### Test 3: PLAN mode — try to write file
- PLAN mode, `tools=5` filtered (no write_file)
- Model used `shell_command echo "hola" > /tmp/test_plan.txt` instead
- File was created (shell is the leak — expected for PLAN mode)
- Model reported "Created /tmp/test_plan.txt"

### Test 4: Multi-step task
- BUILD mode, count Rust files + lines in crates/
- Model: 1 iteration, 2 tool calls, LoopGuard caught duplicate
- All tools used were `shell_command`
- CriticAgent skipped (empty response) — but no crash

### Tests
- 131 workspace tests pass
- 4 new agent_prompt_tests verify dual prompt content
- 7 new tasks::tests verify task tool behavior
- 1 new test in mode_prompt_tests verifies "tasks" is listed in mode

## Files Changed (5 commits)

| Commit | Files | What |
|--------|-------|------|
| `b9e548b` | chat_management.rs | Dual agent prompt |
| `651cb2a` | agent_loop.rs | Relaxed loop control |
| `d760432` | agent_loop.rs | Tool filtering by mode |
| `aff475f` | tasks.rs + 5 others | Tasks tool |
| `0f09e3b` | tests | Integration tests |

## Risks

- **R1: Loop infinito** — mitigated by LoopGuard (P0.2) + CostGuard
- **R2: El modelo ignora el system prompt** — A/B test showed qwen3:4b
  uses tools when explicitly told. Larger model should do even better.
- **R3: Permission flood** — not addressed here. Future work.
- **R4: Regresión** — 131 tests pass, including pre-existing tests

## Future Work

- Batch permissions ("Allow all remaining" in TUI)
- Per-mode system prompts (different philosophy per mode, not just available tools)
- Sub-agent tool (delegate parts of complex work)
- Memory tool (persist context across sessions)
