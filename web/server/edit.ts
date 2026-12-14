// Edit API (web-editor design E1, E2): read, write and open, all on top of `dots edit`.
// The client sends `{target, kind?, ...}`; the server builds the argv itself, so the only
// way to the filesystem is `dots edit` (with its path checks, conflict check and lint).
import { spawn } from "node:child_process";
import type { EditAnswer, EditKind, EditOpened, Report } from "../app/lib/wire.ts";
import { type Dots, EDIT_KINDS, editAllowed, parseReport, validExpect, validTarget } from "./dots.ts";
import { apiError, json } from "./security.ts";

export const EDIT_PATHS = ["/api/edit/open", "/api/edit/read", "/api/edit/write"];

export type EditOptions = {
  dots: Dots;
  /** `[web] editor`: a command line, split without a shell; the file path is added last. */
  editor?: string;
  /** Command words used when no editor is set (default: per OS). Tests inject a fake. */
  defaultEditor?: string[];
  /** How long a spawned editor may take to fail before it counts as started (default 1000). */
  editorGraceMs?: number;
  /** Called after every successful write (the server marks the cache stale and invalidates). */
  onWritten?: () => void;
};

/** The system's default app for text files (design E2). */
export function defaultEditorCommand(platform: string = process.platform): string[] {
  if (platform === "darwin") return ["open", "-t"];
  if (platform === "win32") return ["cmd", "/c", "start", ""];
  return ["xdg-open"];
}

/**
 * Split a command line into words the way a shell would for plain commands, without running a
 * shell: whitespace separates words, single quotes are literal, double quotes group (a backslash
 * escapes `"` and `\` inside them), and outside quotes a backslash escapes the next character.
 * On Windows (`escapes` false) a backslash outside quotes is literal, so paths survive.
 * Throws on an unterminated quote or trailing backslash.
 */
export function splitWords(line: string, escapes: boolean = process.platform !== "win32"): string[] {
  const words: string[] = [];
  let cur = "";
  let inWord = false;
  for (let i = 0; i < line.length; i++) {
    const c = line[i]!;
    if (c === "'") {
      const end = line.indexOf("'", i + 1);
      if (end < 0) throw new Error("unterminated single quote");
      cur += line.slice(i + 1, end);
      inWord = true;
      i = end;
    } else if (c === '"') {
      inWord = true;
      let closed = false;
      for (i++; i < line.length; i++) {
        const d = line[i]!;
        if (d === '"') {
          closed = true;
          break;
        }
        if (d === "\\" && i + 1 < line.length && (line[i + 1] === '"' || line[i + 1] === "\\")) {
          cur += line[++i];
        } else cur += d;
      }
      if (!closed) throw new Error("unterminated double quote");
    } else if (c === "\\" && escapes) {
      if (i + 1 >= line.length) throw new Error("trailing backslash");
      cur += line[++i];
      inWord = true;
    } else if (/\s/.test(c)) {
      if (inWord) words.push(cur);
      cur = "";
      inWord = false;
    } else {
      cur += c;
      inWord = true;
    }
  }
  if (inWord) words.push(cur);
  return words;
}

type EditError = { code?: string; message?: string; hint?: string };

/** The ApiError status for a refused `dots edit` (open only). */
function statusFor(code: string): number {
  if (code === "edit-unknown-target") return 404;
  if (code === "edit-followed-item" || code === "edit-ambiguous-target" || code === "edit-conflict") return 409;
  return 422;
}

export class Edit {
  /** Per-target tail of the write queue. */
  private tails = new Map<string, Promise<unknown>>();

  constructor(private readonly o: EditOptions) {}

  /** Entry point from the HTTP server (POST only; auth already checked). */
  async handle(req: Request, path: string): Promise<Response> {
    let body: Record<string, unknown>;
    try {
      const b: unknown = await req.json();
      if (b === null || typeof b !== "object" || Array.isArray(b)) throw new Error("not an object");
      body = b as Record<string, unknown>;
    } catch {
      return apiError(400, "bad-request", "body is not a JSON object");
    }
    if (!validTarget(body.target)) {
      return apiError(400, "bad-target", "target must be a string, at most 512 bytes, without a leading '-' or NUL");
    }
    const target = body.target;
    let kind: EditKind | undefined;
    if (body.kind !== undefined) {
      if (typeof body.kind !== "string" || !(EDIT_KINDS as readonly string[]).includes(body.kind)) {
        return apiError(400, "bad-request", `kind must be one of ${EDIT_KINDS.join(", ")}`);
      }
      kind = body.kind as EditKind;
    }
    if (path === "/api/edit/read") return this.read(target, kind);
    if (path === "/api/edit/write") {
      if (typeof body.content !== "string") return apiError(400, "bad-request", "content must be a string");
      if (!validExpect(body.expect)) {
        return apiError(400, "bad-request", "expect must be 64 lowercase hex characters or \"none\"");
      }
      return this.write(target, body.content, body.expect, kind);
    }
    return this.open(target, kind);
  }

  private argv(target: string, kind: EditKind | undefined, expect?: string): string[] {
    const argv = ["edit", target];
    if (kind) argv.push("--kind", kind);
    if (expect !== undefined) argv.push("--write", "--expect", expect);
    // Defense in depth: what this class builds must also pass the allowlist.
    if (!editAllowed(argv)) throw new Error("internal: edit argv not allowed");
    return argv;
  }

  private async run(argv: string[], stdin?: string): Promise<{ exit: number; report: Report | null }> {
    const { exit, stdout } = await this.o.dots.exec(argv, stdin);
    return { exit, report: parseReport(stdout) };
  }

  private async read(target: string, kind?: EditKind): Promise<Response> {
    const { exit, report } = await this.run(this.argv(target, kind));
    if (!report) return apiError(502, "report-invalid", "dots edit printed no JSON document");
    const answer: EditAnswer = { exit, report };
    return json(200, answer);
  }

  private async write(target: string, content: string, expect: string, kind?: EditKind): Promise<Response> {
    const { exit, report } = await this.serialized(target, () => this.writeNow(target, content, expect, kind));
    if (!report) return apiError(502, "report-invalid", "dots edit printed no JSON document");
    const answer: EditAnswer = { exit, report };
    return json(200, answer);
  }

  private async writeNow(target: string, content: string, expect: string, kind?: EditKind) {
    const r = await this.run(this.argv(target, kind, expect), content);
    if (r.exit === 0 && r.report?.ok) this.o.onWritten?.();
    return r;
  }

  /** Run `fn` after earlier writes to the same target, whatever their outcome. */
  private serialized<T>(target: string, fn: () => Promise<T>): Promise<T> {
    const prev = this.tails.get(target) ?? Promise.resolve();
    const next = prev.then(fn, fn);
    const tail = next.catch(() => {});
    this.tails.set(target, tail);
    void tail.then(() => {
      if (this.tails.get(target) === tail) this.tails.delete(target);
    });
    return next;
  }

  private refusal(report: Report): Response {
    const e = ((report.errors as EditError[])[0] ?? {}) as EditError;
    const code = e.code ?? "edit-failed";
    const message = [e.message, e.hint].filter(Boolean).join(" ");
    return apiError(statusFor(code), code, message || undefined);
  }

  private async open(target: string, kind?: EditKind): Promise<Response> {
    const first = await this.run(this.argv(target, kind));
    if (!first.report) return apiError(502, "report-invalid", "dots edit printed no JSON document");
    const file = first.report.data as { path?: string; exists?: boolean; read_only?: boolean; content?: string } | null;
    if (!first.report.ok || first.exit !== 0 || !file?.path) return this.refusal(first.report);
    if (file.read_only) return apiError(409, "edit-followed-item", await this.followedHint(target, kind));
    let created = false;
    if (file.exists === false) {
      // dots stays the only writer: create the file from the scaffold first, so a GUI editor
      // that does not wait cannot lose it.
      const w = await this.serialized(target, () => this.writeNow(target, file.content ?? "", "none", kind));
      if (!w.report) return apiError(502, "report-invalid", "dots edit printed no JSON document");
      if (!w.report.ok || w.exit !== 0) return this.refusal(w.report);
      created = true;
    }
    const failure = await this.startEditor(file.path);
    if (failure) return apiError(502, "editor-failed", failure);
    const opened: EditOpened = { path: file.path, created };
    return json(200, opened);
  }

  /**
   * The refusal text dots gives for writing a followed item (it names the override to edit
   * instead). `--expect none` on an existing file cannot write anything: dots refuses followed
   * items first, and otherwise reports a conflict.
   */
  private async followedHint(target: string, kind?: EditKind): Promise<string> {
    const generic = `${target} comes from a followed upstream and cannot be edited here. Edit an override of it instead.`;
    const r = await this.serialized(target, () => this.run(this.argv(target, kind, "none"), ""));
    const e = ((r.report?.errors as EditError[] | undefined)?.[0] ?? {}) as EditError;
    return e.code === "edit-followed-item" ? [e.message, e.hint].filter(Boolean).join(" ") : generic;
  }

  /** Start the editor on `path`, detached. Returns a failure message, or null when it started. */
  private async startEditor(path: string): Promise<string | null> {
    let words: string[];
    try {
      words = this.o.editor?.trim() ? splitWords(this.o.editor) : [];
    } catch (e) {
      return `the editor command ${JSON.stringify(this.o.editor)} cannot be read: ${(e as Error).message}`;
    }
    if (words.length === 0) words = this.o.defaultEditor ?? defaultEditorCommand();
    const shown = words.join(" ");
    return new Promise((resolve) => {
      let done = false;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const finish = (v: string | null) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve(v);
      };
      let child: ReturnType<typeof spawn>;
      try {
        child = spawn(words[0]!, [...words.slice(1), path], { detached: true, stdio: "ignore" });
      } catch (e) {
        return finish(`could not start \`${shown}\`: ${(e as Error).message}`);
      }
      timer = setTimeout(() => {
        child.unref();
        finish(null);
      }, this.o.editorGraceMs ?? 1000);
      child.on("error", (e: NodeJS.ErrnoException) =>
        finish(`could not start \`${shown}\`: ${e.code === "ENOENT" ? "command not found" : e.message}`),
      );
      child.on("exit", (code, signal) =>
        finish(code === 0 ? null : `\`${shown}\` exited with ${code === null ? `signal ${signal}` : `code ${code}`}`),
      );
    });
  }
}
