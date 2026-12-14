// The run model (design R6): a pure reducer from the `run` messages of the server to the state
// the run view shows. No Solid, no DOM: tests feed it recorded streams (test/fixtures/events).
// Unknown events and fields are ignored (docs/events.md, "Versioning").
import type { Report, ServerMsg } from "../lib/wire.ts";

export type StepState = "pending" | "running" | "ok" | "failed" | "skipped" | "unfinished";

/** `StepStatus::as_str` of the engine: ok, failed, skipped-sudo, skipped-due-to-dep, deferred, not-run. */
export function resultState(state: string): "ok" | "failed" | "skipped" {
  if (state === "ok") return "ok";
  if (state === "failed") return "failed";
  return "skipped";
}
export type StepKind = "batch" | "file" | "hook" | "setting" | "service" | "shim" | "raw";

export type PackageResult = {
  package: string;
  action: string;
  from: string | null;
  to: string | null;
  state: string;
  durMs?: number;
  error?: string;
};

export type Step = {
  id: string;
  kind: StepKind;
  title: string;
  detail?: string;
  provider?: string;
  packages?: string[];
  needsSudo?: boolean;
  state: StepState;
  durMs?: number;
  results?: PackageResult[];
  error?: string;
  /** Output lines (ANSI not stripped), at most `MAX_OUTPUT_LINES`. */
  lines: string[];
  /** Lines dropped from the front (the client cap, or the server's `output-truncated`). */
  dropped: number;
};

export type Phase = { total: number; done: number; started: boolean };
export type PhaseName = "packages" | "files" | "settings" | "services" | "shims" | "hooks";

export type SudoStatus =
  | { status: "none" }
  | { status: "prompting"; method: string | null }
  | { status: "authorized"; method: string | null }
  | { status: "denied"; method: string | null; reason?: string };

export type SudoSkipped = {
  reason: string;
  steps: { name: string; what: string; provider: string }[];
  hint: string;
};

export type RunResult = { exit: number; report: Report; interrupted: boolean; tMs?: number };

export type RunState = {
  /** A `started` message was seen: the run exists as far as this client knows. */
  seen: boolean;
  argv: string[];
  /** The journal run id (`started.run_id` of the events), null for `--dry-run`. */
  journalId: string | null;
  command?: string;
  dotsVersion?: string;
  /** `t_ms` of the last event. */
  tMs: number;
  /** `Date.now()` when this client saw the run start (a replay: when the replay began). */
  seenAt: number;
  phases: Partial<Record<PhaseName, Phase>>;
  planned?: { packages: string[]; sudo: number };
  steps: Step[];
  /** Ids of the steps running now (batches can run at the same time). */
  current: string[];
  sudo: SudoStatus;
  skipped?: SudoSkipped;
  checks: { id: string; result: string }[];
  result?: RunResult;
};

export const MAX_OUTPUT_LINES = 20_000;

export function initialRunState(): RunState {
  return {
    seen: false, argv: [], journalId: null, tMs: 0, seenAt: 0,
    phases: {}, steps: [], current: [], sudo: { status: "none" }, checks: [],
  };
}

type Ev = { event?: unknown; t_ms?: unknown; [k: string]: unknown };
const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
const num = (v: unknown): number | undefined => (typeof v === "number" ? v : undefined);

/** Reduce one server message. Returns `s` itself when nothing changed. */
export function reduceRun(s: RunState, msg: ServerMsg, now: () => number = Date.now): RunState {
  if (msg.type !== "run") return s;
  if (msg.phase === "started") return { ...initialRunState(), seen: true, argv: msg.argv, seenAt: now() };
  if (msg.phase === "finished") {
    const tMs = s.tMs;
    // Steps still running when the run ends never finished (interrupted, or the run aborted):
    // they stop spinning and read as not done.
    const steps = s.current.length === 0 ? s.steps : s.steps.map((x) => (x.state === "running" ? { ...x, state: "unfinished" as const } : x));
    return {
      ...s, steps, seen: true, current: [],
      result: { exit: msg.exit, report: msg.report, interrupted: msg.exit === 130, tMs },
    };
  }
  const ev = msg.event as Ev | null;
  if (!ev || typeof ev !== "object" || typeof ev.event !== "string") return s;
  const t = num(ev.t_ms);
  const next = t !== undefined && t > s.tMs ? { ...s, tMs: t } : s;
  return reduceEvent(next, ev);
}

function reduceEvent(s: RunState, ev: Ev): RunState {
  switch (ev.event) {
    case "started":
      return { ...s, journalId: str(ev.run_id) ?? null, command: str(ev.command), dotsVersion: str(ev.dots_version) };
    case "planned": {
      const c = (k: string) => num(ev[k]) ?? 0;
      const phases = { ...s.phases };
      for (const [name, key] of [
        ["packages", "batches"], ["files", "files"], ["settings", "settings"],
        ["services", "services"], ["shims", "shims"], ["hooks", "hooks"],
      ] as [PhaseName, string][]) {
        if (c(key) > 0) phases[name] = { total: c(key), done: 0, started: false };
      }
      const packages = Array.isArray(ev.packages) ? (ev.packages as unknown[]).filter((p): p is string => typeof p === "string") : [];
      return { ...s, phases, planned: { packages, sudo: c("sudo") } };
    }
    case "phase-started": {
      const name = str(ev.phase) as PhaseName | undefined;
      if (!name) return s;
      const prev = s.phases[name];
      return { ...s, phases: { ...s.phases, [name]: { total: num(ev.total) ?? prev?.total ?? 0, done: prev?.done ?? 0, started: true } } };
    }
    case "batch-started": {
      const id = str(ev.step);
      if (!id) return s;
      const packages = Array.isArray(ev.packages) ? (ev.packages as string[]) : [];
      const phases = markStarted(s.phases, "packages");
      return upsert({ ...s, phases }, id, {
        kind: "batch",
        title: packages.join(", ") || id,
        provider: str(ev.provider),
        packages,
        needsSudo: ev.sudo === true,
        state: "running",
      });
    }
    case "batch-finished": {
      const id = str(ev.step);
      if (!id) return s;
      const results: PackageResult[] = (Array.isArray(ev.results) ? (ev.results as Record<string, unknown>[]) : []).map((r) => ({
        package: str(r.package) ?? "",
        action: str(r.action) ?? "",
        from: str(r.from) ?? null,
        to: str(r.to) ?? null,
        state: str(r.state) ?? "ok",
        durMs: num(r.dur_ms),
        error: str(r.error),
      }));
      const failed = results.find((r) => r.state === "failed");
      const state: StepState = failed ? "failed" : results.length > 0 && results.every((r) => resultState(r.state) === "skipped") ? "skipped" : "ok";
      const done = upsert(s, id, {
        kind: "batch", state, results, error: failed?.error, durMs: results.reduce((a, r) => Math.max(a, r.durMs ?? 0), 0) || undefined,
      });
      return bump(done, "packages");
    }
    case "file-done": {
      const dst = str(ev.dst) ?? "";
      const id = str(ev.step) ?? `file:${str(ev.package) ?? ""}:${dst}`;
      const ok = ev.ok !== false;
      const err = ev.error;
      const done = upsert(s, id, {
        kind: "file", title: dst, detail: str(ev.detail), provider: str(ev.kind), packages: [str(ev.package) ?? ""],
        state: ok ? "ok" : "failed", durMs: num(ev.dur_ms),
        error: ok ? undefined : typeof err === "string" ? err : typeof (err as { message?: unknown })?.message === "string" ? (err as { message: string }).message : str(ev.detail),
      });
      return bump(done, "files");
    }
    case "setting-done": {
      const pkg = str(ev.package) ?? "";
      const label = str(ev.label) ?? "";
      const ok = ev.ok !== false;
      return bump(upsert(s, `setting:${pkg}:${label}`, {
        kind: "setting", title: label, detail: str(ev.detail), packages: [pkg], state: ok ? "ok" : "failed",
        durMs: num(ev.dur_ms), error: ok ? undefined : str(ev.detail),
      }), "settings");
    }
    case "service-done": {
      const pkg = str(ev.package) ?? "";
      const svc = str(ev.service) ?? "";
      const ok = ev.ok !== false;
      return bump(upsert(s, `service:${pkg}:${svc}`, {
        kind: "service", title: svc, detail: [str(ev.action), str(ev.detail)].filter(Boolean).join(": "), packages: [pkg],
        state: ok ? "ok" : "failed", durMs: num(ev.dur_ms), error: ok ? undefined : str(ev.detail),
      }), "services");
    }
    case "shim-done": {
      const pkg = str(ev.package) ?? "";
      const bin = str(ev.bin) ?? "";
      const ok = ev.ok !== false;
      return bump(upsert(s, `shim:${pkg}:${bin}`, {
        kind: "shim", title: bin, detail: [str(ev.action), str(ev.detail)].filter(Boolean).join(": "), packages: [pkg],
        state: ok ? "ok" : "failed", error: ok ? undefined : str(ev.detail),
      }), "shims");
    }
    case "hook-started": {
      const id = str(ev.step);
      if (!id) return s;
      return upsert(s, id, { kind: "hook", title: `${str(ev.package) ?? ""} ${str(ev.hook) ?? ""}`.trim(), packages: [str(ev.package) ?? ""], state: "running" });
    }
    case "hook-done": {
      // A pre_install hook has only hook-done: the step is created here.
      const pkg = str(ev.package) ?? "";
      const hook = str(ev.hook) ?? "";
      const id = str(ev.step) ?? `hook:${pkg}/${hook}`;
      const ok = ev.ok !== false;
      return bump(upsert(s, id, {
        kind: "hook", title: `${pkg} ${hook}`.trim(), detail: str(ev.detail), packages: [pkg],
        state: ok ? "ok" : "failed", durMs: num(ev.dur_ms), error: ok ? undefined : str(ev.detail),
      }), "hooks");
    }
    case "output":
      return addOutput(s, [{ step: str(ev.step) ?? "raw", line: str(ev.line) ?? "" }]);
    case "output-batch": {
      const lines = Array.isArray(ev.lines) ? (ev.lines as { step?: unknown; line?: unknown }[]) : [];
      return addOutput(s, lines.map((l) => ({ step: str(l.step) ?? "raw", line: str(l.line) ?? "" })));
    }
    case "output-truncated": {
      const id = str(ev.step);
      const dropped = num(ev.dropped) ?? 0;
      if (!id || dropped <= 0) return s;
      const step = s.steps.find((x) => x.id === id) ?? stub(id);
      return replace(s, { ...step, dropped: step.dropped + dropped });
    }
    case "sudo": {
      const method = (str(ev.method) ?? null) as string | null;
      switch (ev.state) {
        case "prompting": return { ...s, sudo: { status: "prompting", method } };
        case "authorized": return { ...s, sudo: { status: "authorized", method } };
        case "denied": return { ...s, sudo: { status: "denied", method, reason: str(ev.reason) } };
        case "skipped": {
          const steps = (Array.isArray(ev.steps) ? (ev.steps as Record<string, unknown>[]) : []).map((x) => ({
            name: str(x.name) ?? "", what: str(x.what) ?? "", provider: str(x.provider) ?? "",
          }));
          return { ...s, skipped: { reason: str(ev.reason) ?? "", steps, hint: str(ev.hint) ?? "" } };
        }
        default: return s;
      }
    }
    case "check-done":
      return { ...s, checks: [...s.checks, { id: str(ev.id) ?? "", result: str(ev.result) ?? "" }] };
    default:
      return s;
  }
}

const stub = (id: string): Step => ({ id, kind: "raw", title: id, state: "pending", lines: [], dropped: 0 });

function stubFor(id: string): Step {
  if (id === "raw") return { ...stub(id), title: "Other output", state: "ok" };
  const m = /^(batch|file|hook):(.*)$/.exec(id);
  return { ...stub(id), kind: (m?.[1] as StepKind | undefined) ?? "raw", title: m?.[2] ?? id };
}

function replace(s: RunState, step: Step): RunState {
  const i = s.steps.findIndex((x) => x.id === step.id);
  const steps = i < 0 ? [...s.steps, step] : s.steps.map((x, j) => (j === i ? step : x));
  const current = steps.filter((x) => x.state === "running").map((x) => x.id);
  return { ...s, steps, current };
}

function upsert(s: RunState, id: string, patch: Partial<Step>): RunState {
  const prev = s.steps.find((x) => x.id === id) ?? stubFor(id);
  const merged: Step = { ...prev };
  for (const [k, v] of Object.entries(patch)) if (v !== undefined) (merged as Record<string, unknown>)[k] = v;
  return replace(s, merged);
}

function addOutput(s: RunState, lines: { step: string; line: string }[]): RunState {
  if (lines.length === 0) return s;
  const by = new Map<string, string[]>();
  for (const l of lines) {
    const a = by.get(l.step);
    if (a) a.push(l.line);
    else by.set(l.step, [l.line]);
  }
  let out = s;
  for (const [id, add] of by) {
    const prev = out.steps.find((x) => x.id === id) ?? stubFor(id);
    let all = prev.lines.length === 0 ? add : prev.lines.concat(add);
    let dropped = prev.dropped;
    if (all.length > MAX_OUTPUT_LINES) {
      dropped += all.length - MAX_OUTPUT_LINES;
      all = all.slice(all.length - MAX_OUTPUT_LINES);
    }
    out = replace(out, { ...prev, lines: all, dropped });
  }
  return out;
}

function markStarted(phases: RunState["phases"], name: PhaseName): RunState["phases"] {
  const p = phases[name];
  return p ? { ...phases, [name]: { ...p, started: true } } : phases;
}

function bump(s: RunState, name: PhaseName): RunState {
  const p = s.phases[name] ?? { total: 0, done: 0, started: true };
  return { ...s, phases: { ...s.phases, [name]: { ...p, done: p.done + 1, total: Math.max(p.total, p.done + 1) } } };
}

/** Counts for the summary: package results count one each, other steps one each, plus skipped sudo steps. */
export function counts(s: RunState): { changed: number; failed: number; skipped: number } {
  let changed = 0;
  let failed = 0;
  let skipped = 0;
  for (const st of s.steps) {
    const items = st.results && st.results.length > 0
      ? st.results.map((r) => resultState(r.state))
      : [st.state];
    for (const x of items) {
      if (x === "ok") changed++;
      else if (x === "failed") failed++;
      else if (x === "skipped") skipped++;
    }
  }
  return { changed, failed, skipped: skipped + (s.skipped?.steps.length ?? 0) };
}
