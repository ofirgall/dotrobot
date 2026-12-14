// The History panel as data: `log` in, run summaries and a run's changes out (no DOM).
// Mirrors crates/dots-tui/src/panels/history.rs.
import type { LogReport } from "../../lib/types.gen.ts";

export type Entry = LogReport["data"]["entries"][number];
export type RunSummary = { id: string; ts: string; command: string | null; changes: number; failures: number; rev: string | null };

export const isFailed = (e: Entry): boolean => e.exit != null && e.exit !== 0;

/** Journal entries that belong to a run (commit entries carry no run). */
const runEntries = (log: LogReport["data"]): Entry[] => (log.entries ?? []).filter((e) => e.run);

/** Run summaries newest first: `runs[]`, or worked out from the entries when the log reports none. */
export function summaries(log: LogReport["data"]): RunSummary[] {
  if (log.runs && log.runs.length > 0) {
    return log.runs.map((r) => ({ id: r.run, ts: r.ts, command: r.command ?? null, changes: r.changes, failures: r.failures, rev: r.rev ?? null }));
  }
  const order: string[] = [];
  const by = new Map<string, Entry[]>();
  for (const e of runEntries(log)) {
    if (!by.has(e.run!)) {
      by.set(e.run!, []);
      order.push(e.run!);
    }
    by.get(e.run!)!.push(e);
  }
  return order.map((id) => {
    const es = by.get(id)!;
    const first = es.reduce((a, b) => (b.ts < a.ts ? b : a));
    return {
      id,
      ts: first.ts,
      command: null,
      changes: es.length,
      failures: es.filter(isFailed).length,
      rev: es.find((e) => e.rev)?.rev ?? null,
    };
  });
}

/** Failed steps of the newest run (what the nav badge counts). */
export function lastRunFailures(log: LogReport["data"]): number {
  const last = runEntries(log)[0]?.run;
  if (!last) return 0;
  return (log.entries ?? []).filter((e) => e.run === last && isFailed(e)).length;
}

/** A run's changes, failed first (stable otherwise). */
export function runChanges(log: LogReport["data"], id: string): { failed: Entry[]; ok: Entry[] } {
  const es = (log.entries ?? []).filter((e) => e.run === id);
  return { failed: es.filter(isFailed), ok: es.filter((e) => !isFailed(e)) };
}

/** `apply (older run)` etc. for runs whose command was not recorded (unrecorded_label in history.rs). */
export function commandLabel(s: RunSummary, log: LogReport["data"]): string {
  if (s.command) return s.command;
  const ops = (log.entries ?? []).filter((e) => e.run === s.id).map((e) => e.op);
  const APPLY = new Set(["install", "upgrade", "uninstall", "link", "unlink", "copy", "render", "dir", "env", "inject", "terminfo", "reverse", "setting-set", "setting_set"]);
  const isApply = (o: string) => APPLY.has(o) || o.startsWith("hook") || o.startsWith("service");
  if (ops.length > 0 && ops.every(isApply)) return "apply (older run)";
  if (ops.length > 0 && ops.every((o) => o === "adopt")) return "adopt (older run)";
  return "run";
}

export const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The run allowlist only accepts these ids. */
export const undoable = (id: string) => /^r-[0-9a-f]{1,16}$/.test(id);

export const undoQuestion = (id: string, changes: number) =>
  `Undo run ${id}? It made ${plural(changes, "change", "changes")}; dots restore puts them back.`;

export const historyHref = (id?: string) => (id ? `/history/${encodeURIComponent(id)}` : "/history");

/** The run id from `/history/<run>`. */
export function runFromPath(pathname: string): string | undefined {
  const m = /^\/history\/(.+)$/.exec(pathname);
  if (!m) return undefined;
  try {
    return decodeURIComponent(m[1]!.replace(/\/$/, ""));
  } catch {
    return m[1];
  }
}

/** `Nov 29 14:02` in the local zone, or the raw string when it does not parse. */
export function absoluteTime(ts: string): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return ts;
  return d.toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
}

/** `from → to`, `to`, or empty. */
export function version(e: Entry): string {
  if (e.from && e.to) return `${e.from} → ${e.to}`;
  return e.to ?? "";
}
