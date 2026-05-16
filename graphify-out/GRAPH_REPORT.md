# Graph Report - lazyllm  (2026-05-10)

## Corpus Check
- 176 files · ~76,354 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1439 nodes · 2135 edges · 110 communities (76 shown, 34 thin omitted)
- Extraction: 94% EXTRACTED · 6% INFERRED · 0% AMBIGUOUS · INFERRED: 122 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `79e05396`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- [[_COMMUNITY_Community 0|Community 0]]
- [[_COMMUNITY_Community 1|Community 1]]
- [[_COMMUNITY_Community 2|Community 2]]
- [[_COMMUNITY_Community 3|Community 3]]
- [[_COMMUNITY_Community 4|Community 4]]
- [[_COMMUNITY_Community 5|Community 5]]
- [[_COMMUNITY_Community 6|Community 6]]
- [[_COMMUNITY_Community 7|Community 7]]
- [[_COMMUNITY_Community 8|Community 8]]
- [[_COMMUNITY_Community 9|Community 9]]
- [[_COMMUNITY_Community 10|Community 10]]
- [[_COMMUNITY_Community 11|Community 11]]
- [[_COMMUNITY_Community 12|Community 12]]
- [[_COMMUNITY_Community 13|Community 13]]
- [[_COMMUNITY_Community 14|Community 14]]
- [[_COMMUNITY_Community 15|Community 15]]
- [[_COMMUNITY_Community 16|Community 16]]
- [[_COMMUNITY_Community 17|Community 17]]
- [[_COMMUNITY_Community 18|Community 18]]
- [[_COMMUNITY_Community 19|Community 19]]
- [[_COMMUNITY_Community 20|Community 20]]
- [[_COMMUNITY_Community 21|Community 21]]
- [[_COMMUNITY_Community 22|Community 22]]
- [[_COMMUNITY_Community 23|Community 23]]
- [[_COMMUNITY_Community 24|Community 24]]
- [[_COMMUNITY_Community 25|Community 25]]
- [[_COMMUNITY_Community 26|Community 26]]
- [[_COMMUNITY_Community 27|Community 27]]
- [[_COMMUNITY_Community 28|Community 28]]
- [[_COMMUNITY_Community 29|Community 29]]
- [[_COMMUNITY_Community 30|Community 30]]
- [[_COMMUNITY_Community 31|Community 31]]
- [[_COMMUNITY_Community 32|Community 32]]
- [[_COMMUNITY_Community 33|Community 33]]
- [[_COMMUNITY_Community 34|Community 34]]
- [[_COMMUNITY_Community 35|Community 35]]
- [[_COMMUNITY_Community 36|Community 36]]
- [[_COMMUNITY_Community 37|Community 37]]
- [[_COMMUNITY_Community 38|Community 38]]
- [[_COMMUNITY_Community 39|Community 39]]
- [[_COMMUNITY_Community 40|Community 40]]
- [[_COMMUNITY_Community 41|Community 41]]
- [[_COMMUNITY_Community 42|Community 42]]
- [[_COMMUNITY_Community 43|Community 43]]
- [[_COMMUNITY_Community 44|Community 44]]
- [[_COMMUNITY_Community 45|Community 45]]
- [[_COMMUNITY_Community 46|Community 46]]
- [[_COMMUNITY_Community 47|Community 47]]
- [[_COMMUNITY_Community 48|Community 48]]
- [[_COMMUNITY_Community 49|Community 49]]
- [[_COMMUNITY_Community 50|Community 50]]
- [[_COMMUNITY_Community 51|Community 51]]
- [[_COMMUNITY_Community 52|Community 52]]
- [[_COMMUNITY_Community 53|Community 53]]
- [[_COMMUNITY_Community 54|Community 54]]
- [[_COMMUNITY_Community 55|Community 55]]
- [[_COMMUNITY_Community 56|Community 56]]
- [[_COMMUNITY_Community 57|Community 57]]
- [[_COMMUNITY_Community 58|Community 58]]
- [[_COMMUNITY_Community 59|Community 59]]
- [[_COMMUNITY_Community 60|Community 60]]
- [[_COMMUNITY_Community 61|Community 61]]
- [[_COMMUNITY_Community 62|Community 62]]
- [[_COMMUNITY_Community 63|Community 63]]
- [[_COMMUNITY_Community 64|Community 64]]
- [[_COMMUNITY_Community 65|Community 65]]
- [[_COMMUNITY_Community 66|Community 66]]
- [[_COMMUNITY_Community 67|Community 67]]
- [[_COMMUNITY_Community 68|Community 68]]
- [[_COMMUNITY_Community 69|Community 69]]
- [[_COMMUNITY_Community 70|Community 70]]
- [[_COMMUNITY_Community 71|Community 71]]
- [[_COMMUNITY_Community 72|Community 72]]
- [[_COMMUNITY_Community 73|Community 73]]
- [[_COMMUNITY_Community 74|Community 74]]
- [[_COMMUNITY_Community 75|Community 75]]
- [[_COMMUNITY_Community 76|Community 76]]
- [[_COMMUNITY_Community 78|Community 78]]
- [[_COMMUNITY_Community 79|Community 79]]
- [[_COMMUNITY_Community 80|Community 80]]
- [[_COMMUNITY_Community 81|Community 81]]
- [[_COMMUNITY_Community 82|Community 82]]
- [[_COMMUNITY_Community 83|Community 83]]
- [[_COMMUNITY_Community 84|Community 84]]
- [[_COMMUNITY_Community 85|Community 85]]
- [[_COMMUNITY_Community 86|Community 86]]
- [[_COMMUNITY_Community 87|Community 87]]

## God Nodes (most connected - your core abstractions)
1. `ChatService` - 47 edges
2. `ChatArea` - 32 edges
3. `SessionManager` - 30 edges
4. `InputArea` - 26 edges
5. `DesignSystemState` - 22 edges
6. `InputBuffer` - 20 edges
7. `Tui` - 18 edges
8. `Plan` - 16 edges
9. `WorkspaceState` - 13 edges
10. `DtcgEmitterHandler` - 12 edges

## Surprising Connections (you probably didn't know these)
- `try_capture_shortcut()` --calls--> `key_event_to_string()`  [INFERRED]
  src/application/use_cases/shortcut_management.rs → src/domain/shortcut.rs
- `handle()` --calls--> `EditorEvent`  [INFERRED]
  src/infrastructure/editor/ipc_server.rs → src/domain/editor.rs
- `run()` --calls--> `readInput()`  [EXTRACTED]
  docs/design.md/packages/cli/src/commands/export.ts → docs/design.md/packages/cli/src/utils.ts
- `lint()` --calls--> `runLinter()`  [EXTRACTED]
  docs/design.md/packages/cli/src/linter/lint.ts → docs/design.md/packages/cli/src/linter/linter/runner.ts
- `main()` --calls--> `initialize_llm_components()`  [INFERRED]
  src/main.rs → src/infrastructure/llm_api.rs

## Communities (110 total, 34 thin omitted)

### Community 0 - "Community 0"
Cohesion: 0.06
Nodes (27): CaptureResult, PickerState, ShortcutPicker, ctrl_char_to_letter(), key_event_matches_shortcut(), key_event_to_string(), letter_to_ctrl_char(), parse_alt_enter() (+19 more)

### Community 1 - "Community 1"
Cohesion: 0.09
Nodes (9): InputArea, InputBuffer, ContextAnalyzer, file_description(), file_type_label(), format_size(), Project, wayland_copy() (+1 more)

### Community 2 - "Community 2"
Cohesion: 0.06
Nodes (45): CANONICAL_ORDER, ComponentSubTokenDef, config, ConfigSchema, getSpecConfig(), loadSpecConfig(), ParsedConfig, PropertyDefSchema (+37 more)

### Community 3 - "Community 3"
Cohesion: 0.06
Nodes (7): dir_to_name(), WorkspaceInfo, WorkspaceState, EventHandler, SystemInfo, SystemInfoTool, Tui

### Community 4 - "Community 4"
Cohesion: 0.06
Nodes (5): Sandbox, test_path_sandbox(), ChatRepository, ChatService, ChatServiceError

### Community 5 - "Community 5"
Cohesion: 0.05
Nodes (33): accent, bg, black, btn, button, buttonPadding, card, handler (+25 more)

### Community 6 - "Community 6"
Cohesion: 0.05
Nodes (9): CompactionResult, Session, SessionContext, SessionError, SessionStatus, StorageBackend, TokenCounter, TokenStrategy (+1 more)

### Community 7 - "Community 7"
Cohesion: 0.05
Nodes (20): Model, ModelError, ModelProvider, GeminiCandidate, GeminiContent, GeminiPart, GeminiProvider, GeminiRequest (+12 more)

### Community 8 - "Community 8"
Cohesion: 0.06
Nodes (9): ActionItem, ActionMenu, render_footer_hint(), LayoutManager, centered_rect(), Mode, View, ModelPicker (+1 more)

### Community 9 - "Community 9"
Cohesion: 0.07
Nodes (14): run(), output, FileConfigRepository, FileModelConfigRepository, ThemeRepository, ThemesFile, ContextLimit, getRulesTable() (+6 more)

### Community 10 - "Community 10"
Cohesion: 0.09
Nodes (7): AdaptiveTokenCounter, NoOpStrategy, RagCompactStrategy, ScoredMessage, SimpleTokenCounter, SummarizeStrategy, TruncateStrategy

### Community 11 - "Community 11"
Cohesion: 0.09
Nodes (25): run(), ExportFormat, FORMATS, run(), run(), content, displayLg, path (+17 more)

### Community 13 - "Community 13"
Cohesion: 0.07
Nodes (10): BarModule, StatusBar, ModeModule, PwdModule, CallStatus, Header, HeaderData, Theme (+2 more)

### Community 14 - "Community 14"
Cohesion: 0.06
Nodes (31): code:yaml (version: <string>          # optional, current version: "alp), code:markdown (## Colors), code:markdown (## Typography), code:markdown (## Layout), code:yaml (spacing:), code:markdown (## Elevation & Depth), code:markdown (## Shapes), code:yaml (rounded:) (+23 more)

### Community 15 - "Community 15"
Cohesion: 0.14
Nodes (25): computeLuminance(), ModelHandler, parseColor(), parseDimension(), parseTypography(), resolveReference(), ComponentDef, CSS_UNITS (+17 more)

### Community 16 - "Community 16"
Cohesion: 0.08
Nodes (20): black, blackComponents, colorGroup, components, handler, heading, headingToken, md (+12 more)

### Community 17 - "Community 17"
Cohesion: 0.12
Nodes (17): AgentCommand, AgentResponse, EditorEvent, EditorPosition, TextChange, create_shared_tx(), encode_cmd(), handle() (+9 more)

### Community 18 - "Community 18"
Cohesion: 0.11
Nodes (16): brokenRef(), errors, findings, state, subTokenDiag, missingPrimary(), findings, state (+8 more)

### Community 19 - "Community 19"
Cohesion: 0.16
Nodes (14): LinterHandler, isDescriptorArray(), preEvaluate(), runLinter(), graded, modelHandler, result, state (+6 more)

### Community 20 - "Community 20"
Cohesion: 0.11
Nodes (3): AgentContext, FileState, TerminalManager

### Community 21 - "Community 21"
Cohesion: 0.14
Nodes (17): ChatConfig, CommandDefinition, ConfigError, default_colon(), default_ctrl_k(), default_ctrl_l(), default_ctrl_s(), default_h() (+9 more)

### Community 22 - "Community 22"
Cohesion: 0.26
Nodes (10): DesignSystemState, brokenRefRule, DEFAULT_RULE_DESCRIPTORS, missingPrimaryRule, missingSectionsRule, missingTypographyRule, LintRule, RuleDescriptor (+2 more)

### Community 23 - "Community 23"
Cohesion: 0.15
Nodes (4): Agent, AgentError, AgentMetadata, AgentRegistry

### Community 24 - "Community 24"
Cohesion: 0.12
Nodes (3): Plan, PlanStep, StepStatus

### Community 25 - "Community 25"
Cohesion: 0.18
Nodes (7): Chat, ChatError, should_add_and_retrieve_messages(), should_not_add_empty_message(), should_remove_message(), should_return_error_on_invalid_remove(), should_set_and_get_model()

### Community 26 - "Community 26"
Cohesion: 0.16
Nodes (9): css, cssPath, handler, installProc, proc, report, result, tmpDir (+1 more)

### Community 27 - "Community 27"
Cohesion: 0.21
Nodes (3): row_to_session(), SqliteSessionStorage, string_to_status()

### Community 28 - "Community 28"
Cohesion: 0.23
Nodes (4): CachedModelInfo, ContextSource, default_ttl(), ModelInfoCache

### Community 29 - "Community 29"
Cohesion: 0.15
Nodes (3): Guardian, ShellCommandInput, ShellCommandTool

### Community 30 - "Community 30"
Cohesion: 0.14
Nodes (3): Tool, ToolResult, NvimReadFileTool

### Community 32 - "Community 32"
Cohesion: 0.22
Nodes (10): extractSectionsFromContent(), lint(), LintOptions, LintReport, ResolvedDimension, TailwindEmitterResult, TailwindEmitterResultSchema, TailwindEmitterSpec (+2 more)

### Community 33 - "Community 33"
Cohesion: 0.27
Nodes (3): ActivityEntry, EditorChangeInterpreter, format_duration()

### Community 34 - "Community 34"
Cohesion: 0.15
Nodes (12): Brand & Style, Buttons, Calendar Widget, Cards & Appointment Summaries, Colors, Components, Elevation & Depth, Input Fields (+4 more)

### Community 35 - "Community 35"
Cohesion: 0.15
Nodes (12): Brand & Style, Buttons, Colors, Components, Data Panels, Elevation & Depth, Input Fields, Layout & Spacing (+4 more)

### Community 36 - "Community 36"
Cohesion: 0.29
Nodes (10): DtcgColorValue, DtcgDimensionValue, DtcgEmitterResult, DtcgEmitterResultSchema, DtcgEmitterSpec, DtcgGroup, DtcgToken, DtcgTokenFile (+2 more)

### Community 38 - "Community 38"
Cohesion: 0.18
Nodes (9): contrastWarnings, errors, graded, infos, linter, modelHandler, result, state (+1 more)

### Community 39 - "Community 39"
Cohesion: 0.24
Nodes (9): contrastRatio(), ResolvedColor, ResolvedValue, contrastCheck(), contrastCheckRule, resolveToColor(), contrastWarnings, findings (+1 more)

### Community 40 - "Community 40"
Cohesion: 0.2
Nodes (3): Message, MessageRole, should_create_message()

### Community 41 - "Community 41"
Cohesion: 0.18
Nodes (9): default_a(), default_j(), default_k(), default_n(), default_shift_n(), default_slash(), default_vis_v(), default_vis_y() (+1 more)

### Community 42 - "Community 42"
Cohesion: 0.2
Nodes (3): GlobalConfig, NormalModeShortcuts, ShortcutConfig

### Community 43 - "Community 43"
Cohesion: 0.18
Nodes (10): Brand & Style, Colors, Components, Do:, Do's and Don'ts, Don't:, Elevation & Depth, Layout & Spacing (+2 more)

### Community 44 - "Community 44"
Cohesion: 0.31
Nodes (6): fixSectionOrder(), input, result, FixerInput, FixerInputSchema, FixerResult

### Community 46 - "Community 46"
Cohesion: 0.22
Nodes (6): CommandModeShortcuts, default_alt_enter(), default_enter(), default_esc(), default_shift_enter(), InsertModeShortcuts

### Community 58 - "Community 58"
Cohesion: 0.25
Nodes (7): Brand & Style, Colors, Components, Elevation & Depth, Layout & Spacing, Shapes, Typography

### Community 59 - "Community 59"
Cohesion: 0.25
Nodes (7): Brand & Style, Colors, Components, Elevation & Depth, Layout & Spacing, Shapes, Typography

### Community 60 - "Community 60"
Cohesion: 0.25
Nodes (7): Brand & Style, Colors, Components, Elevation & Depth, Layout & Spacing, Shapes, Typography

### Community 61 - "Community 61"
Cohesion: 0.25
Nodes (7): Colors, Components, Design System, Do's and Don'ts, Elevation, Shape, Typography

### Community 62 - "Community 62"
Cohesion: 0.25
Nodes (7): Brand & Style, Colors, Components, Elevation & Depth, Layout & Spacing, Shapes, Typography

### Community 69 - "Community 69"
Cohesion: 0.6
Nodes (3): CommandsConfig, default_dollar_commands(), default_slash_commands()

### Community 70 - "Community 70"
Cohesion: 0.33
Nodes (5): LlmError, LlmMessage, LlmRequest, LlmResponse, ToolCall

### Community 72 - "Community 72"
Cohesion: 0.4
Nodes (4): code:yaml (colors:), Colors, Overview, Test System

### Community 73 - "Community 73"
Cohesion: 0.5
Nodes (3): LlmProvider, ModelInfo, StatusLLM

### Community 75 - "Community 75"
Cohesion: 0.5
Nodes (3): ContextMatch, ContextTrigger, Suggestion

## Knowledge Gaps
- **316 isolated node(s):** `main`, `currentDir`, `pkgPath`, `pkg`, `LintOptions` (+311 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **34 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `ratio` connect `Community 13` to `Community 5`?**
  _High betweenness centrality (0.130) - this node is a cross-community bridge._
- **Why does `ChatService` connect `Community 4` to `Community 23`?**
  _High betweenness centrality (0.110) - this node is a cross-community bridge._
- **What connects `main`, `currentDir`, `pkgPath` to the rest of the system?**
  _316 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.06 - nodes in this community are weakly interconnected._
- **Should `Community 1` be split into smaller, more focused modules?**
  _Cohesion score 0.09 - nodes in this community are weakly interconnected._
- **Should `Community 2` be split into smaller, more focused modules?**
  _Cohesion score 0.06 - nodes in this community are weakly interconnected._
- **Should `Community 3` be split into smaller, more focused modules?**
  _Cohesion score 0.06 - nodes in this community are weakly interconnected._