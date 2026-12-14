// Run API (design D7, web-runs R1-R4): one run at a time, started/event/finished messages over
// the WebSocket, an in-memory event log per run, and an invalidation of everything after each run.
// Two executors share the `run` messages: the D7 stub (quick actions, `--json`) and the events
// executor (`--events`, streaming) for apply, upgrade, restore and `todo check`.
import { constants } from "node:os";
import type { ActiveRun, OutputBatch, Report, RunSummary, ServerMsg } from "../app/lib/wire.ts";
import { type Dots, type Finished, invalidReport, parseReport } from "./dots.ts";

/** What an executor can tell `Runs`: how to signal the running child (absent for the stub). */
export type RunControl = { setKill(kill: (signal: "SIGINT" | "SIGTERM" | "SIGKILL") => void): void };

export type Executor = (
  argv: string[],
  emit: (event: unknown) => void,
  control?: RunControl,
) => Promise<Finished>;

/** Runs `dots <argv> --json --no-input` to completion; never emits events. */
export function stubExecutor(dots: Dots): Executor {
  return async (argv) => {
    let out;
    try {
      out = await dots.exec(argv);
    } catch (e) {
      return { exit: 1, report: invalidReport(`cannot run dots: ${(e as Error).message}`) };
    }
    const report: Report =
      parseReport(out.stdout) ?? invalidReport(`dots ${argv[0]} printed no JSON report (exit ${out.exit})`);
    return { exit: out.exit, report };
  };
}

/** The commands that accept `--events` (docs/events.md). */
export function usesEvents(argv: string[]): boolean {
  const c = argv[0];
  return c === "apply" || c === "upgrade" || c === "restore" || (c === "todo" && argv[1] === "check");
}

export type EventsOptions = {
  /** How long output lines are coalesced into one `output-batch` (default 50 ms). */
  batchMs?: number;
};

/** `events` for the commands that stream, `stub` for everything else. */
export function routedExecutor(dots: Dots, opts: EventsOptions = {}, stub = stubExecutor(dots)): Executor {
  const events = eventsExecutor(dots, opts);
  return (argv, emit, control) => (usesEvents(argv) ? events : stub)(argv, emit, control);
}

const EXIT_NO_RESULT_MESSAGE = "dots ended without a result line";

function truncatedReport(argv: string[], exit: number): Report {
  return {
    schema: "dots/web-error@1",
    ok: false,
    data: null,
    warnings: [],
    errors: [
      {
        code: "events-truncated",
        message: `${EXIT_NO_RESULT_MESSAGE} (dots ${argv[0]}, exit ${exit})`,
        hint: "The run log in History shows what happened before it stopped.",
        provenance: [],
      },
    ],
  };
}

function signalExitCode(proc: { exitCode: number | null; signalCode: string | number | null }): number {
  if (proc.exitCode !== null) return proc.exitCode;
  const sig = proc.signalCode;
  const n = typeof sig === "string" ? (constants.signals as Record<string, number>)[sig] : sig;
  return n ? 128 + n : 1;
}

/**
 * Spawns `dots <argv> --events --color never <base>` in its own process group and turns its
 * NDJSON stdout into `emit` calls. `output` lines are coalesced into `output-batch` events (R2);
 * a line that is not an event object is kept as output of step `raw`; the `result` line is not
 * forwarded as an event but becomes the returned `Finished` (exit = the process's real exit code).
 */
export function eventsExecutor(dots: Dots, opts: EventsOptions = {}): Executor {
  const batchMs = opts.batchMs ?? 50;
  return async (argv, emit, control) => {
    let pending: OutputBatch["lines"] = [];
    let timer: ReturnType<typeof setTimeout> | null = null;
    const flush = () => {
      if (timer) clearTimeout(timer);
      timer = null;
      if (pending.length === 0) return;
      const lines = pending;
      pending = [];
      emit({ event: "output-batch", lines } satisfies OutputBatch);
    };
    const output = (step: string, line: string, truncated?: boolean) => {
      pending.push(truncated ? { step, line, truncated: true } : { step, line });
      timer ??= setTimeout(flush, batchMs);
    };

    let proc: ReturnType<typeof Bun.spawn>;
    try {
      // detached: the child leads its own process group (setsid), so `process.kill(-pid, sig)`
      // reaches dots and everything it started, and a Ctrl-C on the server's terminal does not.
      proc = Bun.spawn(dots.eventsCommand(argv), {
        stdin: "ignore",
        stdout: "pipe",
        stderr: "ignore",
        detached: true,
      });
    } catch (e) {
      return { exit: 1, report: invalidReport(`cannot run dots: ${(e as Error).message}`) };
    }
    const pid = proc.pid;
    control?.setKill((signal) => {
      try {
        if (process.platform === "win32") {
          // No process groups to signal on Windows; best effort: ask Bun to terminate the child.
          // (A CTRL_BREAK_EVENT needs a native call that Bun does not expose.)
          proc.kill();
        } else process.kill(-pid, signal);
      } catch {
        // Already gone.
      }
    });

    let result: Report | null = null;
    const handle = (line: string) => {
      if (line.trim() === "") return;
      let v: unknown;
      try {
        v = JSON.parse(line);
      } catch {
        return output("raw", line);
      }
      if (v === null || typeof v !== "object" || Array.isArray(v) || typeof (v as { event?: unknown }).event !== "string") {
        return output("raw", line);
      }
      const e = v as { event: string; step?: unknown; line?: unknown; truncated?: unknown; report?: unknown };
      if (e.event === "result") {
        const r = e.report;
        if (r !== null && typeof r === "object" && !Array.isArray(r)) result = r as Report;
        return;
      }
      if (e.event === "output" && typeof e.step === "string" && typeof e.line === "string") {
        return output(e.step, e.line, e.truncated === true);
      }
      flush(); // keep the order between output and the events around it
      emit(e);
    };

    const stdout = proc.stdout as ReadableStream<Uint8Array>;
    const reader = stdout.getReader();
    const decoder = new TextDecoder();
    const read = (async () => {
      let buf = "";
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        let nl: number;
        while ((nl = buf.indexOf("\n")) >= 0) {
          handle(buf.slice(0, nl));
          buf = buf.slice(nl + 1);
        }
      }
      buf += decoder.decode();
      handle(buf);
    })().catch(() => {});

    await proc.exited;
    // A grandchild may still hold the pipe open; do not wait for it forever.
    await Promise.race([read, new Promise((r) => setTimeout(r, 2000))]);
    reader.cancel().catch(() => {});
    flush();
    const exit = signalExitCode(proc);
    return { exit, report: result ?? truncatedReport(argv, exit) };
  };
}

type Entry = { msg: ServerMsg };

type Run = {
  runId: string;
  argv: string[];
  startedAt: number;
  log: Entry[];
  /** Output lines held per step, and how many were dropped from the front. */
  held: Map<string, number>;
  dropped: Map<string, number>;
  finished: { exit: number } | null;
  kill: ((signal: "SIGINT" | "SIGTERM" | "SIGKILL") => void) | null;
  stopRequestedAt: number | null;
  /** Signals Stop has sent so far (1 after the first Stop). */
  stopsSent: number;
  done: Promise<void>;
};

export type RunsOptions = {
  /** Output lines kept per step (default 20,000). */
  stepCap?: number;
  /** Runs kept, including the active one (default 10). */
  keep?: number;
  /** After this long a second Stop sends a second SIGINT, and as long again later SIGTERM (default 10 s). */
  termAfterMs?: number;
  /** Shutdown waits this long after SIGTERM before SIGKILL (default 2 s). */
  killAfterMs?: number;
};

export class Runs {
  private active: Run | null = null;
  private runs = new Map<string, Run>();
  private stepCap: number;
  private keep: number;
  private termAfterMs: number;
  private killAfterMs: number;

  constructor(
    private execute: Executor,
    private broadcast: (msg: ServerMsg) => void,
    /** Called after each run, before `invalidate: "all"` goes out (the cache marks itself stale). */
    private onFinished: () => void,
    opts: RunsOptions = {},
  ) {
    this.stepCap = opts.stepCap ?? 20_000;
    this.keep = opts.keep ?? 10;
    this.termAfterMs = opts.termAfterMs ?? 10_000;
    this.killAfterMs = opts.killAfterMs ?? 2_000;
  }

  /** Start a run, or return the id of the one in progress. */
  start(argv: string[]): { runId: string } | { busy: string } {
    if (this.active) return { busy: this.active.runId };
    const runId = crypto.randomUUID();
    const run: Run = {
      runId,
      argv,
      startedAt: Date.now(),
      log: [],
      held: new Map(),
      dropped: new Map(),
      finished: null,
      kill: null,
      stopRequestedAt: null,
      stopsSent: 0,
      done: Promise.resolve(),
    };
    this.active = run;
    this.runs.set(runId, run);
    for (const [id, r] of this.runs) {
      if (this.runs.size <= this.keep) break;
      if (r.finished) this.runs.delete(id);
    }
    this.send(run, { type: "run", runId, phase: "started", argv });
    const emit = (event: unknown) => this.send(run, { type: "run", runId, phase: "event", event });
    const control: RunControl = { setKill: (k) => (run.kill = k) };
    run.done = this.execute(argv, emit, control)
      .catch((e): Finished => ({ exit: 1, report: invalidReport(`run failed: ${(e as Error).message}`) }))
      .then(({ exit, report }) => {
        run.finished = { exit };
        run.kill = null;
        this.active = null;
        this.onFinished();
        this.send(run, { type: "run", runId, phase: "finished", exit, report });
        this.broadcast({ type: "invalidate", keys: "all" });
      });
    return { runId };
  }

  /** Log a message and broadcast it. */
  private send(run: Run, msg: ServerMsg) {
    run.log.push({ msg });
    if (msg.type === "run" && msg.phase === "event") this.capOutput(run, msg.event);
    this.broadcast(msg);
  }

  /** Keep at most `stepCap` output lines per step, dropping the oldest (R3). */
  private capOutput(run: Run, event: unknown) {
    const e = event as Partial<OutputBatch> | null;
    if (!e || e.event !== "output-batch" || !Array.isArray(e.lines)) return;
    const over = new Map<string, number>();
    for (const l of e.lines) {
      const n = (run.held.get(l.step) ?? 0) + 1;
      run.held.set(l.step, n);
      if (n > this.stepCap) over.set(l.step, n - this.stepCap);
    }
    if (over.size === 0) return;
    for (const entry of run.log) {
      if (over.size === 0) break;
      const m = entry.msg;
      if (m.type !== "run" || m.phase !== "event") continue;
      const ev = m.event as Partial<OutputBatch> | null;
      if (!ev || ev.event !== "output-batch" || !Array.isArray(ev.lines)) continue;
      const kept = ev.lines.filter((l) => {
        const k = over.get(l.step);
        if (!k) return true;
        run.dropped.set(l.step, (run.dropped.get(l.step) ?? 0) + 1);
        run.held.set(l.step, run.held.get(l.step)! - 1);
        if (k === 1) over.delete(l.step);
        else over.set(l.step, k - 1);
        return false;
      });
      if (kept.length !== ev.lines.length) (ev as OutputBatch).lines = kept;
    }
    run.log = run.log.filter((en) => {
      const m = en.msg;
      const ev = m.type === "run" && m.phase === "event" ? (m.event as Partial<OutputBatch> | null) : null;
      return !(ev && ev.event === "output-batch" && Array.isArray(ev.lines) && ev.lines.length === 0);
    });
  }

  /**
   * Replay a run's whole log to one client, synchronously (so no live broadcast interleaves).
   * Starts with the `started` message. Returns false for an unknown run (R3: nothing is sent).
   */
  replay(runId: string, send: (msg: ServerMsg) => void): boolean {
    const run = this.runs.get(runId);
    if (!run) return false;
    const marked = new Set<string>();
    for (const { msg } of run.log) {
      if (msg.type === "run" && msg.phase === "event") {
        const ev = msg.event as Partial<OutputBatch> | null;
        if (ev && ev.event === "output-batch" && Array.isArray(ev.lines)) {
          for (const l of ev.lines) {
            const d = run.dropped.get(l.step);
            if (d && !marked.has(l.step)) {
              marked.add(l.step);
              send({
                type: "run",
                runId,
                phase: "event",
                event: { event: "output-truncated", step: l.step, dropped: d },
              });
            }
          }
        }
      }
      send(msg);
    }
    return true;
  }

  activeRun(): ActiveRun | null {
    const r = this.active;
    return r ? { runId: r.runId, argv: r.argv, startedAt: r.startedAt } : null;
  }

  summary(runId: string): RunSummary | null {
    const r = this.runs.get(runId);
    if (!r) return null;
    const base = { runId, argv: r.argv, startedAt: r.startedAt };
    return r.finished ? { ...base, phase: "finished", exit: r.finished.exit } : { ...base, phase: "running" };
  }

  /**
   * Stop = Ctrl-C: SIGINT to the run's process group, and dots stops after the current action.
   * Later Stops within `termAfterMs` change nothing. After that, the next Stop is a second Ctrl-C
   * (SIGINT: dots writes its minimal `result`, exit 130, and quits at once, cli-events D4), and one
   * more, `termAfterMs` after that, sends SIGTERM.
   */
  stop(runId: string): { signal: "SIGINT" | "SIGTERM" | null } | "unknown" | "finished" | "not-stoppable" {
    const r = this.runs.get(runId);
    if (!r) return "unknown";
    if (r.finished) return "finished";
    if (!r.kill) return "not-stoppable";
    if (r.stopRequestedAt === null) {
      r.stopRequestedAt = Date.now();
      r.stopsSent = 1;
      r.kill("SIGINT");
      return { signal: "SIGINT" };
    }
    if (Date.now() - r.stopRequestedAt < this.termAfterMs) return { signal: null };
    r.stopRequestedAt = Date.now();
    const signal = r.stopsSent++ === 1 ? "SIGINT" : "SIGTERM";
    r.kill(signal);
    return { signal };
  }

  /** Server exit: end the active run's process group (SIGTERM, then SIGKILL) and wait for it. */
  async shutdown(): Promise<void> {
    const r = this.active;
    if (!r) return;
    r.kill?.("SIGTERM");
    const timedOut = Symbol();
    const first = await Promise.race([r.done, new Promise<symbol>((res) => setTimeout(() => res(timedOut), this.killAfterMs))]);
    if (first === timedOut) {
      r.kill?.("SIGKILL");
      await Promise.race([r.done, new Promise((res) => setTimeout(res, this.killAfterMs))]);
    }
  }
}
