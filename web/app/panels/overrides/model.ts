// The Overrides panel as data: `override list` + `lint` (+ `override diff`, `show --effective`)
// in, marked rows and details out (no DOM). Mirrors crates/dots-tui/src/panels/overrides.rs.
import type { LintReport, OverrideReport, ShowReport } from "../../lib/types.gen.ts";
import type { DiffLine } from "../_activity/diff.tsx";

type Diagnostic = LintReport["errors"][number];
export type Scope = NonNullable<OverrideReport["data"]["scopes"]>[number];
export type OverrideChange = NonNullable<OverrideReport["data"]["changes"]>[number];

export type Mark = "stale" | "redundant" | "ok";
export type Finding = { code: string; message: string; hint: string; at?: string };
export type OverrideItem = {
  scope: string;
  target: string;
  file: string;
  keys: string[];
  mark: Mark;
  findings: Finding[];
};
export type OverrideSection = { id: string; title: string; items: OverrideItem[] };

/** `file:line` of a diagnostic, or the file alone (as `location` in overrides.rs). */
function location(d: Diagnostic): string | undefined {
  const p = d.provenance.find((q) => q.file);
  if (!p?.file) return undefined;
  return p.line != null ? `${p.file}:${p.line}` : p.file;
}

const fromFile = (file: string) => (d: Diagnostic) => d.provenance.some((p) => p.file === file);
const finding = (d: Diagnostic): Finding => ({ code: d.code, message: d.message, hint: d.hint, at: location(d) });

/** What lint says about the override set by `file`: its stale-override errors and redundant-override warnings. */
export function findings(lint: LintReport | undefined, file: string): { stale: Finding[]; redundant: Finding[] } {
  if (!lint) return { stale: [], redundant: [] };
  return {
    stale: lint.errors.filter((d) => d.code === "stale-override").filter(fromFile(file)).map(finding),
    redundant: lint.warnings.filter((d) => d.code === "redundant-override").filter(fromFile(file)).map(finding),
  };
}

export function buildOverrides(list: OverrideReport["data"] | undefined, lint: LintReport | undefined): { sections: OverrideSection[]; total: number; flagged: number; stale: number } {
  const sections: OverrideSection[] = [];
  let total = 0;
  let flagged = 0;
  let stale = 0;
  for (const s of list?.scopes ?? []) {
    const items = s.overrides.map((o): OverrideItem => {
      const f = findings(lint, o.file);
      const mark: Mark = f.stale.length ? "stale" : f.redundant.length ? "redundant" : "ok";
      return { scope: s.scope, target: o.target, file: o.file, keys: o.keys, mark, findings: [...f.stale, ...f.redundant] };
    });
    total += items.length;
    flagged += items.filter((i) => i.mark !== "ok").length;
    stale += items.filter((i) => i.mark === "stale").length;
    const where = s.scope === "repo" ? "In the repo" : s.scope === "machine" ? "On this machine" : s.scope;
    if (items.length) sections.push({ id: s.scope, title: `${where} (${s.location})`, items });
  }
  return { sections, total, flagged, stale };
}

/** Overrides that lint calls stale or redundant: the nav badge. */
export function overridesNeedingAttention(list: OverrideReport["data"] | undefined, lint: LintReport | undefined): number {
  return buildOverrides(list, lint).flagged;
}

export const itemKey = (i: { scope: string; target: string }) => `${i.scope} ${i.target}`;

export const overrideHref = (i: { scope: string; target: string }, twin = false) =>
  `/overrides?address=${encodeURIComponent(i.target)}${twin ? `&scope=${i.scope}` : ""}`;

/** The same address set in more than one scope needs `scope` in the URL to say which. */
export function isAmbiguous(sections: OverrideSection[], target: string): boolean {
  return sections.flatMap((s) => s.items).filter((i) => i.target === target).length > 1;
}

/** The selected override from the query string (`scope` only disambiguates). */
export function selectOverride(sections: OverrideSection[], address: string | null, scope: string | null): OverrideItem | undefined {
  if (!address) return undefined;
  const all = sections.flatMap((s) => s.items).filter((i) => i.target === address);
  return all.find((i) => scope && i.scope === scope) ?? (scope ? undefined : all[0]);
}

/** Changes of `override diff` that this file sets (the other scope's file has its own entry). */
export function changesOf(diff: OverrideReport["data"] | undefined, file: string): OverrideChange[] {
  return (diff?.changes ?? []).filter((c) => (c.source ?? "").endsWith(`(${file})`));
}

/** A JSON value as text for `<pre>`: strings bare, unset as `(unset)`, the rest pretty JSON. */
export function valueText(v: unknown): string {
  if (v === undefined || v === null) return "(unset)";
  if (typeof v === "string") return v;
  return JSON.stringify(v, null, 2);
}

/** The line that sets `path` in `file`, from `show --effective` provenance. */
export function lineOf(show: ShowReport | undefined, file: string, path: string): number | undefined {
  const p = show?.data.provenance?.find((q) => q.file === file && q.path === path);
  return p?.line ?? undefined;
}

/** Every `file:line` in `file` that set something (for the summary when a change has no exact path). */
export function setAt(show: ShowReport | undefined, file: string): string[] {
  return (show?.data.provenance ?? [])
    .filter((p) => p.file === file)
    .map((p) => (p.line != null ? `${file}:${p.line}` : file));
}

/** `override diff`'s structured changes as diff lines: `-` the value before, `+` the value after. */
export function diffLines(changes: OverrideChange[]): DiffLine[] {
  const one = (v: unknown) => (typeof v === "string" ? JSON.stringify(v) : JSON.stringify(v));
  const out: DiffLine[] = [];
  for (const c of changes) {
    if (c.change !== "added") out.push({ kind: "del", text: `${c.path} = ${one(c.before)}`, oldNo: null, newNo: null });
    if (c.change !== "removed") out.push({ kind: "add", text: `${c.path} = ${one(c.after)}`, oldNo: null, newNo: null });
  }
  return out;
}
