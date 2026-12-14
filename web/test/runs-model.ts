// Feeds recorded event streams to the run reducer the way the server forwards them: `output`
// lines become `output-batch` (consecutive ones batched), `result` becomes `finished`.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initialRunState, reduceRun, type RunState } from "../app/runs/model.ts";
import type { ServerMsg } from "../app/lib/wire.ts";

export const fixtureLines = (name: string): any[] =>
  readFileSync(join(import.meta.dir, "fixtures", "events", `${name}.ndjson`), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));

/** The `run` messages the page gets for a fixture. */
export function fixtureMessages(name: string, runId = "run1", argv = ["apply", "--yes"]): ServerMsg[] {
  const out: ServerMsg[] = [{ type: "run", runId, phase: "started", argv }];
  let batch: { step: string; line: string; truncated?: true }[] = [];
  const flush = () => {
    if (batch.length) out.push({ type: "run", runId, phase: "event", event: { event: "output-batch", lines: batch } });
    batch = [];
  };
  for (const e of fixtureLines(name)) {
    if (e.event === "output") {
      batch.push({ step: e.step, line: e.line, ...(e.truncated ? { truncated: true as const } : {}) });
      continue;
    }
    flush();
    if (e.event === "result") out.push({ type: "run", runId, phase: "finished", exit: e.exit, report: e.report });
    else out.push({ type: "run", runId, phase: "event", event: e });
  }
  flush();
  return out;
}

export const fold = (msgs: ServerMsg[], from: RunState = initialRunState()): RunState => msgs.reduce((s, m) => reduceRun(s, m), from);
