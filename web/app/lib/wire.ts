// Wire types shared by the server (server/*.ts) and the app (app/lib/api.ts).
// Type-only: both sides import them with `import type`, so nothing here ships at run time.
// The shapes are the contracts of design D6 (query), D7 (run, WebSocket) and D8 (errors).

/** A command's `--json` envelope, unchanged. `data` is typed per command in `types.gen.ts`. */
export type Report = {
  schema: string;
  ok: boolean;
  data: unknown;
  warnings: unknown[];
  errors: unknown[];
};

/** Body of every non-2xx answer of the server (400/401/403/405/409/501/502). */
export type ApiError = { code: string; message?: string };

/** `POST /api/query` request. */
export type QueryRequest = { argv: string[]; refresh?: boolean };

/**
 * `POST /api/query` answer. `key` is `argv.join("\u0000")`. `fetchedAt` is milliseconds since the
 * Unix epoch (`Date.now()` on the server) at which the child finished. `stale` is true when the
 * entry was invalidated and a refetch is running. `exit` is the child's exit code (a failing
 * command still has a report).
 */
export type QueryResponse = {
  key: string;
  report: Report;
  fetchedAt: number;
  stale: boolean;
  exit: number;
};

/** `POST /api/run` request. */
export type RunRequest = { argv: string[] };
/** `POST /api/run` answer, 200. A run in progress gives 409 `RunBusy`. */
export type RunStarted = { runId: string };
export type RunBusy = { code: "busy"; runId: string };

/** `GET /api/health` answer. */
export type Health = { version: string; dots: string; editDefault: "here" | "external" };

/** What `dots edit --kind` takes. */
export type EditKind = "package" | "file" | "bundle" | "override" | "todo" | "machine";

/** `POST /api/edit/read` request. Answer: `EditAnswer`. */
export type EditReadRequest = { target: string; kind?: EditKind };
/**
 * `POST /api/edit/write` request. `expect` is the sha the client read (64 lowercase hex) or
 * `none` ("the file must not exist yet"). Answer: `EditAnswer`; a conflict is HTTP 200 with
 * `report.ok = false` and error `edit-conflict`.
 */
export type EditWriteRequest = { target: string; content: string; expect: string; kind?: EditKind };
/** `POST /api/edit/open` request. Answer, 200: `EditOpened`; errors are `ApiError` (`edit-followed-item`, `editor-failed`, ...). */
export type EditOpenRequest = { target: string; kind?: EditKind; mode?: "here" | "external" };
/** The exit code of `dots edit` and its report (`dots/edit@1`). */
export type EditAnswer = { exit: number; report: Report };
export type EditOpened = { path: string; created: boolean };

/** `data` of a `dots/edit@1` read, as saved in `test/fixtures/edit/`. */
export type EditFile = {
  target: string;
  kind: EditKind;
  path: string;
  exists: boolean;
  read_only: boolean;
  language: "toml" | "markdown" | "json" | "yaml" | "text";
  content: string;
  /** Lowercase hex SHA-256 of the bytes; null when the file does not exist. */
  sha: string | null;
};
export type EditDiagnostic = { severity: string; code: string; message: string; line?: number; col?: number };
/** `data` of a successful write: the read fields without `content`, and the lint feedback. */
export type EditWritten = Omit<EditFile, "content" | "sha"> & {
  sha: string;
  written: boolean;
  created: boolean;
  valid: boolean;
  diagnostics: EditDiagnostic[];
};
/** `data` of an `edit-conflict` error. */
export type EditConflict = { target: string; kind: EditKind; path: string; current_sha: string };

/** WebSocket `/ws`, server to client. */
export type ServerMsg =
  | { type: "hello"; version: string; dots: string }
  | { type: "invalidate"; keys: string[] | "all" }
  | { type: "run"; runId: string; phase: "started"; argv: string[] }
  | { type: "run"; runId: string; phase: "event"; event: unknown }
  | { type: "run"; runId: string; phase: "finished"; exit: number; report: Report };

/** WebSocket `/ws`, client to server. `attach` replays a run's log to this socket (design R3). */
export type ClientMsg = { type: "attach"; runId: string };

/** `GET /api/runs/active` answer (`null` when nothing runs). */
export type ActiveRun = { runId: string; argv: string[]; startedAt: number };
/** `GET /api/runs/<id>` answer. `exit` is set once `phase` is `finished`. */
export type RunSummary = ActiveRun & { phase: "running" | "finished"; exit?: number };
/** `POST /api/run/<id>/stop` answer, 200. `signal` is what was sent now (`null`: Stop was already requested). */
export type RunStopped = { runId: string; signal: "SIGINT" | "SIGTERM" | null };

/**
 * Server-side event types sent inside `{type:"run", phase:"event"}` besides the lines of
 * `docs/events.md` (design R2, R3). `output-batch` replaces runs of `output` events;
 * `output-truncated` appears only in replays, before the first retained batch holding `step`.
 */
export type OutputBatch = {
  event: "output-batch";
  lines: { step: string; line: string; truncated?: true }[];
};
export type OutputTruncated = { event: "output-truncated"; step: string; dropped: number };
