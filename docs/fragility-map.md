# Fragility Map — LazyLLM Codebase

**Generated:** 2026-08-25 (post sprint refactor iterations)
**Graph state:** 1,778 nodes · 2,466 edges · 173 communities
**Corpus:** 215 files (189 code, 21 docs, 5 images) — our code only (inspirations/ excluded via .graphifyignore)
**Token reduction:** 62.8x (avg query ~2,325 tokens vs 146K corpus)

**Source data:** `graphify-out/graph.html`, `graphify-out/graph.json`, `graphify-out/GRAPH_REPORT.md`

---

## Fragility Indicators Used

| Indicator | Meaning | Threshold |
|-----------|---------|-----------|
| INFERRED edge % | AST can't statically verify relationships | >40% = fragile |
| Node count per file | Many functions = potential god module | >40 = large |
| In-degree | How many things depend on this node | >15 = fragile to changes |
| Out-degree | How many things this node calls | >30 = god function |
| Cross-crate edges | Tight coupling between modules | High = brittle |

---

## Tier 1 — Críticos (P0)

### 1. `tui.rs` — God Struct (36 fields) — **967 lines**

- **Location:** `crates/lazyllm-tui/src/tui.rs`
- **Pattern:** Mega-struct with 36 pub(crate) fields, no encapsulation
- **Risk:** HIGH — every TUI change touches this file
- **Impact:** Any refactor of InputArea, ChatArea, Header, etc. requires touching here
- **God function:** `Tui::run()` contains the entire event loop (~650 lines)
- **God method:** `Tui::new()` is ~150 lines with 9 parameters

**Recommended action:** Split into 3 structs using composition:
- `TuiState` — UI components (input_area, chat_area, header, status_bar, thinking_bar, etc.)
- `TuiHandlers` — logic controllers (session_ctrl, commands_ctrl, model_ctrl)
- `TuiView` — view/rendering state (current_view, explanation_buffer, etc.)
- `Tui` — coordinator holding the 3 sub-structs + communication (sender, receiver, cancel_token)

**Effort:** 3-5 days (967 lines, 36 fields, ~40 call sites)
**Status:** NOT ATTACKED (high risk — defer to next sprint)

### 2. `chat_management.rs` — ChatService hub — **1165 lines**

- **Location:** `crates/lazyllm-app/src/use_cases/chat_management.rs`
- **Pattern:** Service with 75 outgoing calls (god function)
- **Risk:** HIGH — orchestrator for agent loop + session management
- **Progress:**
  - ✅ `run_agent_loop` extracted to `agent_loop_orchestrator.rs` (commit 236081e)
  - ✅ `run_chat` extracted to `chat_session_orchestrator.rs` (commit b5f1ba1)
  - 🔜 **Remaining:** MCP management (~100 lines), session lifecycle, tool management

**God methods remaining:**
- `send_message_stream` — 93 lines
- `run_chat` (now delegate) — was 113 lines
- `run_agent_loop` (now delegate) — was 147 lines

**Recommended action:** Extract MCP management to `mcp_orchestrator.rs` next
**Effort:** 1-2 hours
**Status:** 60% done — extraction pattern proven, remaining work is mechanical

---

## Tier 2 — Moderados (P1)

### 3. `chat.rs` — ChatArea component — **633 lines**

- **Location:** `crates/lazyllm-tui/src/components/chat.rs`
- **Pattern:** 34 methods mixing rendering, visual mode, search, message management
- **Risk:** MEDIUM — most methods are <100 lines except `add_message_to_items` (161 lines)
- **God method:** `add_message_to_items` (161 lines) — most complex

**Recommended action:** Split into sub-modules:
- `chat_messages.rs` — message pushing/formatting
- `chat_visual.rs` — visual mode cursor/selection
- `chat_search.rs` — search/jump-to-match

**Effort:** 2-3 hours

### 4. `config.rs` — Config schemas — **902 lines**

- **Location:** `crates/lazyllm-core/src/config.rs`
- **Pattern:** 18 structs + Default impls in one file
- **Risk:** MEDIUM — declarative data, not logic-heavy, but a single point of failure
- **Top structs:** GlobalConfig, CommandsConfig (143 lines), ShortcutConfig, UiConfig, SessionConfig

**Recommended action:** Split by domain into `config/` subdirectory:
- `config/commands.rs` — CommandsConfig, CommandDefinition, CommandCategory
- `config/shortcuts.rs` — ShortcutConfig, ShortcutMode, ShortcutActions
- `config/session.rs` — SessionConfig, strategies
- `config/ui.rs` — UiConfig, IconConfig, LinebarConfig

**Effort:** 2-3 hours

### 5. `shell_lex.rs` — Lexer module — **652 lines**

- **Location:** `crates/lazyllm-core/src/shell_lex.rs`
- **Pattern:** 42 functions in one file (tokenizer, pipe parser, redirect parser, wrapper stripper)
- **Risk:** MEDIUM — recently written, well-tested (37 unit tests pass), but monolithic
- **Note:** This is OUR code from the shell v2 refactor (commit 374b9c5)

**Recommended action:** Split into:
- `shell_lex.rs` — Lexer facade + public API
- `shell_tokenizer.rs` — `tokenize_argv` + `ArgvToken`
- `shell_pipe_parser.rs` — `pipe_segments` + `unsafe_compound_indicator`
- `shell_redirect.rs` — `redirection_operator_len` + `redirection_kind`
- `shell_wrappers.rs` — `wrapper_strip_argv` + strip_env/nice/stdbuf/timeout

**Effort:** 2-3 hours

---

## Tier 3 — Menores (P2)

### 6. `ollama.rs` — LLM streaming — **569 lines**

- **God method:** `generate_response_stream` — 189 lines (NDJSON parsing + tool calls + thinking blocks)
- **Risk:** MEDIUM — complex but high-value (LLM provider core)
- **Recommended action:** Split NDJSON parsing into `ollama_stream_parser.rs`

### 7. `session/strategies.rs` — Token counting — **590 lines**

- Multiple strategies (AdaptiveTokenCounter, etc.)
- **Risk:** LOW — well-delimited, additive

### 8. `thinking_bar.rs` — UI component — **358 lines**

- **Risk:** LOW — well-structured

### 9. `markdown.rs` — Markdown renderer — **726 lines**

- 30+ helpers for markdown parsing/rendering
- **Risk:** LOW — isolated, deterministic output, well-tested

---

## Refactor History (this sprint)

| Commit | Description | Impact |
|--------|-------------|--------|
| `e4c1d60` | Split 3 TUI god handlers (588+467+247 lines) into 10 modules | -1302 → 1448 lines (with shims) |
| `236081e` | Split `input.rs` (1334 lines) into 5 modules + extract `run_agent_loop` | -1334 → 122 (shim) + 147 extracted |
| `b5f1ba1` | Extract `run_chat` to `chat_session_orchestrator.rs` | -1165 lines in chat_management.rs |

**Total impact:** 4 god functions/components split into 13 focused modules.
**Pattern proven:** Method → free function extraction (uses ChatService fields directly via pub(crate))

---

## Fragility Trends

| Date | Nodes | Edges | Communities | Key event |
|------|-------|-------|-------------|-----------|
| May 10 | 1439 | 2135 | ? | Initial workspace split |
| Aug 24 | 1439 | 2135 | ? | .graphifyignore added |
| Aug 24 (post-TUI) | 1734 | 2391 | 164 | 3 god handlers split |
| Aug 25 (post-input) | 1778 | 2466 | 173 | input.rs + run_agent_loop extracted |
| Aug 25 (post-chat) | 1778 | 2466 | 173 | run_chat extracted |

**Key insight:** Node count increases when we refactor (more granular visibility).
Community count increases (better modularization). This is GOOD.

---

## How to Use This Map

1. **Before touching a file** — check this map. If it's in Tier 1, plan a refactor first.
2. **When adding features** — prefer to extend Tier 3 files first (low risk, high value).
3. **When debugging** — the graph HTML (`graphify-out/graph.html`) shows call relationships visually.
4. **When reviewing PRs** — Tier 1 files should not grow. If a PR adds lines to `tui.rs`, push back.

---

## Recommended Next Sprint

**Priority order:**
1. Tier 1.2 — Extract MCP management from ChatService (~100 lines) — LOW RISK
2. Tier 1.1 — Plan tui.rs god struct split — NO CODE CHANGE, just plan
3. Tier 2.3 — Split `shell_lex.rs` (our own code, well-tested)
4. Tier 2.4 — Split `config.rs` by domain

**Avoid:** Tier 1.1 implementation unless dedicated sprint (3-5 days, high risk)

---

## Related Documents

- `docs/harness.md` — Agent harness evaluation checklist (P0.1-P0.4)
- `docs/architecture/` — System architecture overview
- `graphify-out/GRAPH_REPORT.md` — Latest graph analysis
- `.graphifyignore` — Files excluded from graph analysis
