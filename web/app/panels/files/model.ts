// The Files panel as data: `status --all` items in, sections and the diff out (no DOM).
import { needsAttention, urgency } from "../../lib/states.ts";
import type { ShowReport, StatusReport } from "../../lib/types.gen.ts";
import type { DiffLine } from "../_activity/diff.tsx";

export type FileItem = NonNullable<StatusReport["data"]["items"]>[number];
type StructuredDiff = NonNullable<FileItem["diff"]>;

export type FileSection = { id: "attention" | "ok"; title: string; items: FileItem[] };

/** File items, those that need attention first (by urgency, then name), in two sections. */
export function buildFiles(items: readonly FileItem[]): { sections: FileSection[]; attention: number; total: number } {
  const files = items
    .filter((i) => i.area === "files")
    .sort((a, b) => urgency(a.state) - urgency(b.state) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  const attention = files.filter((i) => needsAttention(i.state));
  const ok = files.filter((i) => !needsAttention(i.state));
  const sections: FileSection[] = [];
  if (attention.length) sections.push({ id: "attention", title: "Needs attention", items: attention });
  if (ok.length) sections.push({ id: "ok", title: "Up to date", items: ok });
  return { sections, attention: attention.length, total: files.length };
}

/** `status <pkg>`'s structured diff as lines for `<Diff>`: `-` only on disk, `+` what dots would write. */
export function diffLines(diff: StructuredDiff | null | undefined): DiffLine[] {
  if (!diff) return [];
  return diff.lines.map((l) => ({
    kind: l.tag === "+" ? "add" : l.tag === "-" ? "del" : l.tag === "~" ? "changed" : "context",
    text: l.text,
    oldNo: null,
    newNo: null,
  }));
}

/** The deep-status item of `dst`, for its diff. */
export function deepFile(report: StatusReport | undefined, dst: string): FileItem | undefined {
  return (report?.data.files as FileItem[] | undefined)?.find((f) => f.name === dst);
}

/** The package-relative source of `dst` from `show <pkg> --effective` (`value.files[]`), if any. */
export function fileSource(report: ShowReport | undefined, dst: string): string | undefined {
  const files = (report?.data.value as { files?: { dst?: unknown; src?: unknown }[] } | null | undefined)?.files;
  const src = files?.find((f) => f.dst === dst)?.src;
  return typeof src === "string" && src !== "" ? src : undefined;
}

/** Adopt takes an absolute or `~/` path. */
export const adoptable = (dst: string) => dst.startsWith("/") || dst.startsWith("~/");

export const filesHref = (dst: string) => `/files?path=${encodeURIComponent(dst)}`;
