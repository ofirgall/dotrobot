// Home's content as data: reports in, sections out. No DOM, no reactivity, so it is tested with
// canned reports. It mirrors the terminal's Home (`home` in crates/dots-tui/src/panels/home.rs):
// the same sections in the same order with the same rules, and the same headline count.
import type { Answer } from "../../lib/api.ts";
import { failed, loadErrors, where, type ReportError } from "../../lib/report.ts";
import { needsAttention, type StateWord, urgency } from "../../lib/states.ts";
import { type Age, ageOf } from "../../lib/time.ts";
import type { DoctorReport, LintReport, LogReport, SourcesReport, StatusReport } from "../../lib/types.gen.ts";

export type HomeInput = {
  status?: Answer<StatusReport>;
  /** Only used when the repo loads. */
  lint?: Answer<LintReport>;
  log?: Answer<LogReport>;
  doctor?: Answer<DoctorReport>;
  sources?: Answer<SourcesReport>;
  /** Milliseconds since the epoch; decides the age text and staleness. */
  now: number;
};

export type HomeRow = {
  key: string;
  /** The state symbol and word to lead the row, when the row has one. */
  state?: StateWord;
  text: string;
  detail?: string;
  /** `file:line` of the cause, when known. */
  where?: string;
  /** What to run or do about it, when the report says. */
  hint?: string;
};

export type HomeSectionId = "problems" | "attention" | "updates" | "todo" | "files" | "sources";

export type HomeSection = {
  id: HomeSectionId;
  title: string;
  rows: HomeRow[];
  /** The age of the oldest report the section is built from. */
  age: Age;
};

export type HomeModel = {
  /** `loading`: the status report has not arrived; `broken`: the repo failed to load. */
  kind: "loading" | "ok" | "attention" | "broken";
  headline: string;
  /** What the headline counts: status's `attention` plus the problems found here. */
  count: number;
  sections: HomeSection[];
  /** "12 packages · 30 files ok", or undefined when nothing is ok. */
  okLine?: string;
};

type Item = NonNullable<StatusReport["data"]["items"]>[number];

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function oldest(now: number, answers: (Answer | undefined)[]): Age {
  const present = answers.filter((a): a is Answer => a !== undefined);
  const worst = present.reduce((a, b) => (a.fetchedAt <= b.fetchedAt ? a : b));
  return { text: ageOf(worst, now).text, stale: present.some((a) => ageOf(a, now).stale) };
}

/** A load or lint error: the sentence, its code, and its file and line. */
function errorRow(prefix: string, e: ReportError, i: number): HomeRow {
  const p = e.provenance.find((x) => x.file);
  return {
    key: `${prefix}-${i}`,
    text: e.message,
    detail: e.code,
    where: where(p),
    hint: e.hint || undefined,
  };
}

/** The failed steps of the most recent run (the log is newest first): journal entries with a non-zero exit. */
function failedSteps(log: Answer<LogReport>): HomeRow[] {
  if (failed(log.report)) return [];
  const entries = log.report.data.entries;
  const last = entries.find((e) => e.run)?.run;
  if (!last) return [];
  return entries
    .filter((e) => e.run === last && e.exit != null && e.exit !== 0)
    .map((e, i) => ({
      key: `run-${last}-${i}`,
      state: "failed" as const,
      text: e.pkg ?? e.op,
      detail: `${e.op}${e.to ? ` ${e.to}` : ""} failed in the last run`,
    }));
}

/** Doctor findings with severity `error`. */
function doctorRows(doctor: Answer<DoctorReport>): HomeRow[] {
  if (failed(doctor.report)) return [];
  return doctor.report.data.checks.flatMap((c) =>
    c.findings
      .filter((f) => f.severity === "error")
      .map((f, i) => ({
        key: `doctor-${c.id}-${i}`,
        state: "failed" as const,
        text: f.subject,
        detail: f.message,
        hint: f.fix || undefined,
      })),
  );
}

const itemRow = (it: Item): HomeRow => ({
  key: `${it.area}:${it.name}`,
  state: it.state,
  text: it.name,
  detail: it.detail || undefined,
  hint: it.hints[0],
});

const byUrgency = (a: Item, b: Item) =>
  urgency(a.state) - urgency(b.state) || a.area.localeCompare(b.area) || a.name.localeCompare(b.name);

/** `3 commits behind · 2 changed · pull would stop` */
function behindText(s: NonNullable<SourcesReport["data"]["sources"]>[number]): string {
  let t = `${plural(s.behind ?? 0, "commit", "commits")} behind`;
  if ((s.changed ?? 0) > 0) t += ` · ${s.changed} changed`;
  if (s.pull_blockers.length > 0) t += " · pull would stop";
  return t;
}

const AREA_NAMES: [string, string, string][] = [
  ["packages", "package", "packages"],
  ["files", "file", "files"],
  ["settings", "setting", "settings"],
  ["services", "service", "services"],
];

function okLine(status: Answer<StatusReport>): string | undefined {
  const counts = status.report.data.counts;
  const parts = AREA_NAMES.flatMap(([area, one, many]) => {
    const n = counts?.[area as keyof typeof counts]?.["ok"] ?? 0;
    return n > 0 ? [plural(n, one, many)] : [];
  });
  return parts.length > 0 ? `${parts.join(" · ")} ok` : undefined;
}

export function buildHome(input: HomeInput): HomeModel {
  const { status, lint, log, doctor, sources, now } = input;
  if (!status) return { kind: "loading", headline: "Loading", count: 0, sections: [] };

  const sections: HomeSection[] = [];
  const add = (id: HomeSectionId, title: string, rows: HomeRow[], from: (Answer | undefined)[]) => {
    if (rows.length > 0) sections.push({ id, title, rows, age: oldest(now, from) });
  };

  // Problems: load errors (a broken repo still opens here), lint errors (only when the repo
  // loads), failed steps of the last run, doctor failures.
  const loaded = !failed(status.report);
  const problems: [HomeRow[], Answer | undefined][] = [
    [loadErrors(status.report).map((e, i) => errorRow("error", e, i)), status],
    [loaded && lint ? (lint.report.errors as ReportError[]).map((e, i) => errorRow("lint", e, i)) : [], lint],
    [log ? failedSteps(log) : [], log],
    [doctor ? doctorRows(doctor) : [], doctor],
  ];
  const problemRows = problems.flatMap(([rows]) => rows);
  add("problems", "Problems", problemRows, problems.filter(([r]) => r.length > 0).map(([, a]) => a));

  const items = loaded ? (status.report.data.items ?? []) : [];
  const of = (area: string) => items.filter((i) => i.area === area);
  const attention = (list: Item[]) => list.filter((i) => needsAttention(i.state)).sort(byUrgency);

  add(
    "attention",
    "Needs attention",
    [
      ...attention(of("packages").filter((i) => i.state !== "outdated")),
      ...attention(["bins", "settings", "services"].flatMap(of)),
    ].map(itemRow),
    [status],
  );
  add("updates", "Updates", of("packages").filter((i) => i.state === "outdated").map(itemRow), [status]);
  add(
    "todo",
    "Todo",
    of("todos")
      .filter((i) => i.state === "pending")
      .map((i) => ({ ...itemRow(i), text: i.detail || i.name, detail: i.package })),
    [status],
  );
  add("files", "Files", attention(of("files")).map(itemRow), [status]);
  if (sources && !failed(sources.report)) {
    add(
      "sources",
      "Bundle updates",
      (sources.report.data.sources ?? [])
        .filter((s) => (s.behind ?? 0) > 0)
        .map((s) => ({ key: `source:${s.name}`, state: "outdated" as const, text: s.name, detail: behindText(s) })),
      [sources],
    );
  }

  const count = (loaded ? (status.report.data.attention ?? 0) : 0) + problemRows.length;
  const base = { count, sections, okLine: loaded ? okLine(status) : undefined };
  if (!loaded) return { ...base, kind: "broken", headline: "The repo could not be loaded" };
  return count === 0
    ? { ...base, kind: "ok", headline: "All good" }
    : { ...base, kind: "attention", headline: `${plural(count, "thing needs", "things need")} attention` };
}
