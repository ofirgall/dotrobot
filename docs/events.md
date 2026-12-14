# `--events`: following a run

`dots apply`, `dots upgrade`, `dots restore` and `dots todo check` accept `--events`. Stdout then holds newline-delimited JSON, one event per line, written and flushed as each thing happens. It is meant for programs without a terminal (a web UI, a script, an agent). It conflicts with `--json` (exit 64), implies `--no-input` (a run that needs confirmation and has no `--yes` ends with a `confirmation-required` result and exit 1), and keeps human progress off stderr. The run log is still written as usual. Every line is described by [`schemas/dots-events.schema.json`](../schemas/dots-events.schema.json) (`dots/events@1`).

## Framing

- Every line is a JSON object with `event` (kebab-case) and `t_ms` (milliseconds since the command started).
- The first line is `started`, the last is `result`. `result` is written for every `--events` invocation, including usage errors (even on a command that does not take the flag, when `--events` is in the arguments), lock contention (exit 75) and failed plans.
- `result.report` is exactly the document `--json` prints for the same run, and `result.exit` is the process exit code.
- `run_id` in `started` is null when nothing will be journaled (for example `--dry-run`, or a usage error).

## Events

| Event | Fields |
|---|---|
| `started` | `schema` (`dots/events@1`), `command`, `run_id`, `dots_version` |
| `planned` | `batches`, `files`, `settings`, `services`, `shims`, `hooks`, `sudo` (counts), `packages` (names) |
| `batch-started` | `step`, `provider`, `instance` (or null), `packages`, `interactive`, `sudo` |
| `output` | `step`, `line`, `truncated` (only when true) |
| `batch-finished` | `step`, `results`: `{ package, action, from, to, state, dur_ms, error?, log? }` |
| `phase-started` | `phase` (`files`, `settings` or `services`), `total` |
| `file-done` | `step`, `package`, `dst`, `kind`, `ok`, `dur_ms`, `detail?`, `error?` |
| `setting-done` | `package`, `label`, `ok`, `dur_ms`, `detail?` |
| `service-done` | `package`, `service`, `action`, `ok`, `dur_ms`, `detail?` |
| `hook-started` | `step`, `package`, `hook` |
| `hook-done` | `step`, `package`, `hook`, `ok`, `dur_ms`, `detail?`, `log?` |
| `shim-done` | `package`, `bin`, `action`, `ok`, `detail?` |
| `sudo` | `state` (`prompting`, `authorized`, `denied`, `skipped`), `method` (`cached`, `terminal`, `askpass` or null); for `skipped` also `reason`, `steps` (`name`, `what`, `provider`) and `hint` |
| `check-done` | `id`, `result` (`closed`, `reopened`, `not-yet`), from `todo check` |
| `result` | `report`, `exit` |

`restore` emits only `started` and `result`. `todo check` emits a `check-done` per action with a check. Steps left alone because they need sudo are reported in a `sudo` event with `state` `skipped` before `result`; `hint` is the command that runs them.

## Step ids

Events about one step carry the same `step` on start, output and finish: `batch:<n>` for a batch, `hook:<package>/<event>` for a hook, `file:<package>:<destination>` for a file. A `pre_install` hook runs inside its batch, so it has a `hook-done` but no `hook-started`, and its output carries the batch's step. Batches can run at the same time, so use `step` to tell their `output` lines apart.

## Output lines

`output` holds what a step's commands print. Terminal escape sequences are removed, and lines longer than 4096 bytes are cut and marked `truncated: true`.

## Versioning

Within `dots/events@1`, new events and new fields can be added. Consumers must ignore events and fields they do not know (every event is `additionalProperties: true` in the schema). Removing or renaming an event or field changes the schema to `@2`.

## Interrupts and closed pipes

- The first SIGINT stops the run after the current action, and the stream ends with `result` with exit 130.
- A second SIGINT writes a minimal `result` (error `interrupted`, exit 130) and exits at once. If the consumer has stopped reading (a write is blocked on a full pipe), the process still exits 130 promptly and that line may be missing.
- If the consumer closes the pipe, the run continues to the end without events and keeps its journal and run log.

## Example

```jsonl
{"event":"started","t_ms":0,"schema":"dots/events@1","command":"apply","run_id":"r-1","dots_version":"1.2.0"}
{"event":"planned","t_ms":41,"batches":1,"files":0,"settings":0,"services":0,"shims":0,"hooks":0,"sudo":0,"packages":["hello"]}
{"event":"batch-started","t_ms":42,"step":"batch:0","provider":"script","instance":"hello","packages":["hello"],"interactive":false,"sudo":false}
{"event":"output","t_ms":80,"step":"batch:0","line":"installing hello"}
{"event":"batch-finished","t_ms":95,"step":"batch:0","results":[{"package":"hello","action":"install","from":null,"to":"1.0.0","state":"ok","dur_ms":52}]}
{"event":"result","t_ms":101,"report":{"schema":"dots/apply@1","ok":true,"data":{},"warnings":[],"errors":[]},"exit":0}
```
