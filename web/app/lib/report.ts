// Reading the parts every report shares.
import type { Report } from "./wire.ts";

export type Provenance = { source: string; file?: string | null; line?: number | null; col?: number | null };
export type ReportError = { code: string; message: string; hint: string; provenance: Provenance[] };

/**
 * Whether a report failed outright: it has errors and no data, as the terminal decides
 * (`Data::Failed` in dots-tui). `ok: false` alone is not failure: `status` is not ok (exit 2)
 * whenever something needs attention, with all its data.
 */
export function failed(report: Report | undefined): boolean {
  if (!report) return false;
  const d = report.data;
  const empty = d === null || d === undefined || (typeof d === "object" && Object.keys(d).length === 0);
  return report.errors.length > 0 && empty;
}

/**
 * The errors of a failed report. A repo that cannot be loaded (TOML syntax error, unknown
 * reference, no repo) makes every command that needs the model fail with these errors and no
 * data, each error with the file and line it came from.
 */
export function loadErrors(report: Report | undefined): ReportError[] {
  return failed(report) ? (report!.errors as ReportError[]) : [];
}

/** `packages/ripgrep/package.toml:2` (file and line, as the terminal shows it), or undefined when the error names no file. */
export function where(p: Provenance | undefined): string | undefined {
  if (!p?.file) return undefined;
  return p.line != null ? `${p.file}:${p.line}` : p.file;
}
