// Reading the parts every report shares.
import type { Report } from "./wire.ts";

export type Provenance = { source: string; file?: string | null; line?: number | null; col?: number | null };
export type ReportError = { code: string; message: string; hint: string; provenance: Provenance[] };

/**
 * The errors of a failed report. A repo that cannot be loaded (TOML syntax error, unknown
 * reference, no repo) makes every command that needs the model fail with `ok: false` and these
 * errors, each with the file and line it came from.
 */
export function loadErrors(report: Report | undefined): ReportError[] {
  if (!report || report.ok) return [];
  return report.errors as ReportError[];
}

/** `packages/ripgrep/package.toml:2` (file and line, as the terminal shows it), or undefined when the error names no file. */
export function where(p: Provenance | undefined): string | undefined {
  if (!p?.file) return undefined;
  return p.line != null ? `${p.file}:${p.line}` : p.file;
}
