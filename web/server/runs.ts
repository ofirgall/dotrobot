// Run API (design D7): one run at a time, started/finished messages over the WebSocket,
// and an invalidation of everything after each run. The executor is swappable: `web-runs`
// replaces `stubExecutor` with one that streams `--events` through `emit`.
import type { Report, ServerMsg } from "../app/lib/wire.ts";
import { type Dots, type Finished, invalidReport, parseReport } from "./dots.ts";

export type Executor = (argv: string[], emit: (event: unknown) => void) => Promise<Finished>;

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

export class Runs {
  private active: string | null = null;

  constructor(
    private execute: Executor,
    private broadcast: (msg: ServerMsg) => void,
    /** Called after each run, before `invalidate: "all"` goes out (the cache marks itself stale). */
    private onFinished: () => void,
  ) {}

  /** Start a run, or return the id of the one in progress. */
  start(argv: string[]): { runId: string } | { busy: string } {
    if (this.active) return { busy: this.active };
    const runId = crypto.randomUUID();
    this.active = runId;
    this.broadcast({ type: "run", runId, phase: "started", argv });
    const emit = (event: unknown) => this.broadcast({ type: "run", runId, phase: "event", event });
    void this.execute(argv, emit)
      .catch((e): Finished => ({ exit: 1, report: invalidReport(`run failed: ${(e as Error).message}`) }))
      .then(({ exit, report }) => {
        this.active = null;
        this.onFinished();
        this.broadcast({ type: "run", runId, phase: "finished", exit, report });
        this.broadcast({ type: "invalidate", keys: "all" });
      });
    return { runId };
  }
}
