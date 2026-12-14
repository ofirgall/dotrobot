// Query cache (design D6): last report per argv, stale-while-revalidate, shared in-flight
// queries and at most `maxChildren` `dots` processes at once.
import type { QueryResponse, Report } from "../app/lib/wire.ts";
import { acceptsRefresh, type Dots, parseReport } from "./dots.ts";

/** The child could not be run, or printed something that is not a JSON document. */
export class QueryError extends Error {
  constructor(
    readonly code: "dots-unavailable" | "report-invalid",
    message: string,
  ) {
    super(message);
  }
}

type Entry = { report: Report; fetchedAt: number; exit: number; stale: boolean };
type Flight = { refresh: boolean; promise: Promise<Entry> };

/** argv key: elements joined with NUL. */
export const keyOf = (argv: string[]): string => argv.join("\u0000");

/** Queries fetched as soon as the server starts. */
export const PREFETCH: string[][] = [["status", "--all"], ["todo"], ["log"], ["doctor"]];

export class QueryCache {
  private entries = new Map<string, Entry>();
  private flights = new Map<string, Flight>();
  private generation = 0;
  private running = 0;
  private waiting: (() => void)[] = [];

  constructor(
    private dots: Dots,
    private maxChildren = 4,
    /** Called when the background refetch of a stale hit has stored its new entry. */
    private onRefetched: (key: string) => void = () => {},
  ) {}

  async query(argv: string[], refresh = false): Promise<QueryResponse> {
    const key = keyOf(argv);
    const hit = this.entries.get(key);
    if (hit && !refresh) {
      if (hit.stale) {
        // The page was answered from the old entry; tell it when the new one is in (once, by the
        // hit that started the refetch, not by every hit that joins it).
        const starts = !this.flights.has(key);
        const refetch = this.fetch(key, argv, false);
        if (starts) refetch.then(() => this.onRefetched(key), () => {});
        else refetch.catch(() => {});
      }
      return respond(key, hit);
    }
    const entry = await this.fetch(key, argv, refresh);
    return respond(key, entry);
  }

  /** Mark entries stale; `keep` entries stay as they are. */
  markStale(keep: (argv: string[]) => boolean = () => false): void {
    this.generation++;
    for (const [key, e] of this.entries) {
      if (!keep(key.split("\u0000"))) e.stale = true;
    }
  }

  prefetch(): void {
    for (const argv of PREFETCH) this.fetch(keyOf(argv), argv, false).catch(() => {});
  }

  /** A fetch in flight is shared; one started by a refresh request only with another refresh. */
  private fetch(key: string, argv: string[], refresh: boolean): Promise<Entry> {
    const flying = this.flights.get(key);
    if (flying && (flying.refresh || !refresh)) return flying.promise;
    const generation = this.generation;
    const promise = this.slot(() => this.spawn(argv, refresh)).then(
      (r) => {
        const entry: Entry = { ...r, stale: generation !== this.generation };
        this.entries.set(key, entry);
        return entry;
      },
    );
    const flight = { refresh, promise };
    this.flights.set(key, flight);
    const done = () => {
      if (this.flights.get(key) === flight) this.flights.delete(key);
    };
    promise.then(done, done);
    return promise;
  }

  private async spawn(argv: string[], refresh: boolean) {
    let out;
    try {
      out = await this.dots.exec(refresh && acceptsRefresh(argv) ? [...argv, "--refresh"] : argv);
    } catch (e) {
      throw new QueryError("dots-unavailable", `cannot run dots: ${(e as Error).message}`);
    }
    const report = parseReport(out.stdout);
    if (!report) {
      throw new QueryError("report-invalid", `dots ${argv[0]} printed no JSON report (exit ${out.exit})`);
    }
    return { report, fetchedAt: Date.now(), exit: out.exit };
  }

  private async slot<T>(work: () => Promise<T>): Promise<T> {
    if (this.running >= this.maxChildren) await new Promise<void>((r) => this.waiting.push(r));
    else this.running++;
    try {
      return await work();
    } finally {
      const next = this.waiting.shift();
      if (next) next(); // hand the slot over
      else this.running--;
    }
  }
}

function respond(key: string, e: Entry): QueryResponse {
  return { key, report: e.report, fetchedAt: e.fetchedAt, stale: e.stale, exit: e.exit };
}
