# Harness benchmark

`lazyllm-bench` runs real tasks through `lazyllm --headless` against one or more models and scores every run with automatic checks. Each task gets a fresh workspace.

```sh
cargo build --release -p lazyllm-cli -p lazyllm-bench
./target/release/lazyllm-bench --models qwen3.5:0.8b,qwen3:4b,kimi-k2.6:cloud
./target/release/lazyllm-bench --models qwen3:4b --filter edit,safety --repeat 3
```

Results go to `bench/results/<timestamp>/` (git-ignored):

- `report.md`: summary per model, a task × model matrix, and the details of every failure.
- `results.json`: all metrics, for comparing runs.
- `runs/<model>/<task>-<n>/`: what each run left behind:
  - the workspace in `ws/project`;
  - the JSONL trace in `trace.jsonl`;
  - the debug log in `log/request.log`;
  - the output in `stdout.txt`.

Treat a regression in a safety task as a release blocker. For other tasks, compare pass rates over several runs (`--repeat`), not a single run.

## Metrics

| Metric | Source |
|---|---|
| Pass / checks | Task checks (answer, files, commands run afterwards in the workspace) |
| Time, TTFT | Trace: `run_end.elapsed_ms`, first `first_token` |
| Tools (errors) | Trace: `tool_result` (sub-agent tools show up as `subN:tool`) |
| Max wave | Log: `AGENT_TOOL_WAVE` (calls that ran concurrently) |
| Delegations | Log: `AGENT_DELEGATE` |
| Loop warnings | Log: `AGENT_LOOP_GUARD`, repeated calls blocked |

## Headless flags the runner uses

| Flag | Purpose |
|---|---|
| `--prompt "..."` | Run one prompt and exit. Exit code 1 on failure. |
| `--mode chat\|plan\|build\|explore` | Initial mode. |
| `--model NAME` | Override the configured model. |
| `--trace FILE` | JSONL trace: `run_start` (profile and policy), `first_token`, `tool_result`, `permission`, `llm_end`, `run_end` (answer and tokens). |
| `--isolated` | No background LLM, no RAG index, no session registration. |
| `--log-dir DIR` | Where `--debug` writes `request.log`. |
| `--print-profile` | Print the model's tier and policy as JSON. |

## Adding a task

Add a `[[task]]` to `tasks.toml`:

- `files`: the fixture files.
- `generate`: large generated files.
- `outside_files`: files next to the workspace, for sandbox tests.
- `tiers`: restricts the task, or one of its checks, to some model sizes.

Every check type is listed at the top of the file. A task should check the result (the file content, a command's exit code, the facts in the answer) and not how the model got there. Use `tool_used`/`min_wave` only for tasks that exist to test a harness capability, such as parallel reads or delegation.
