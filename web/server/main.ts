// The dots web server: static app, query/run/edit API and the WebSocket (design D3-D9).
// The server never reads the setup itself; everything goes through `dots` children.
import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve, sep } from "node:path";
import type { ClientMsg, Health, QueryRequest, RunRequest, ServerMsg } from "../app/lib/wire.ts";
import { QueryCache, QueryError } from "./cache.ts";
import { allowed, Dots, QUERY_ALLOWLIST, RUN_ALLOWLIST } from "./dots.ts";
import { Edit, EDIT_PATHS } from "./edit.ts";
import { type Executor, routedExecutor, Runs, type RunsOptions } from "./runs.ts";
import {
  apiError,
  baseHeaders,
  checkBearer,
  checkHostAndOrigin,
  htmlHeaders,
  injectNonce,
  json,
  newNonce,
  wsProtocol,
} from "./security.ts";
import { startWatch, type WatchOptions } from "./watch.ts";

export type ServerOptions = {
  dots: string;
  /** 0 picks a free port. */
  port: number;
  token: string;
  version: string;
  /** Base flags appended to every `dots` child. */
  base: string[];
  /** Where to write `{pid, port, token, version}`; removed on stop. */
  record?: string;
  /** Directory holding index.html and the assets. */
  staticRoot: string;
  /** Fetch the startup queries (default true). */
  prefetch?: boolean;
  /** Watch files (default true). */
  watch?: boolean;
  watchOptions?: Partial<WatchOptions>;
  /** Replaces the run executor (default: events for apply/upgrade/restore/todo check, else the stub). */
  executor?: Executor;
  /** Output coalescing window of the events executor, ms (default 50). */
  batchMs?: number;
  /** Run log and stop tuning (tests shorten the 10 s SIGTERM delay). */
  runs?: RunsOptions;
  /** What the Edit button does by default (`ui.toml` `[web] edit`; default here). */
  editDefault?: "here" | "external";
  /** `ui.toml` `[web] editor`: the external editor command line. */
  editor?: string;
  /** Replaces the per-OS default editor command (tests). */
  defaultEditor?: string[];
  /** Grace period for a spawned editor to fail, in ms (default 1000). */
  editorGraceMs?: number;
};

export class ServerError extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly hint: string,
  ) {
    super(message);
  }
}

export type RunningServer = {
  port: number;
  /** Resolves once the file watchers are in place. */
  watching: Promise<void>;
  stop(): Promise<void>;
};

const HEALTH_PATH = "/api/health";

export async function createServer(opts: ServerOptions): Promise<RunningServer> {
  const dots = new Dots(opts.dots, opts.base);
  const cache = new QueryCache(dots, undefined, (key) => publish({ type: "invalidate", keys: [key] }));
  let port = opts.port;

  const publish = (msg: ServerMsg) => server.publish("all", JSON.stringify(msg));
  const runs = new Runs(
    opts.executor ?? routedExecutor(dots, { batchMs: opts.batchMs }),
    publish,
    () => cache.markStale(),
    opts.runs,
  );

  const edit = new Edit({
    dots,
    editor: opts.editor,
    defaultEditor: opts.defaultEditor,
    editorGraceMs: opts.editorGraceMs,
    // The watcher invalidates too; this does not rely on it.
    onWritten: () => {
      cache.markStale();
      publish({ type: "invalidate", keys: "all" });
    },
  });

  const root = resolve(opts.staticRoot);

  async function api(req: Request, path: string): Promise<Response> {
    if (path === HEALTH_PATH) {
      if (req.method !== "GET") return apiError(405, "method-not-allowed");
      const body: Health = { version: opts.version, dots: opts.dots, editDefault: opts.editDefault ?? "here" };
      return json(200, body);
    }
    // Runs: GET /api/runs/active, GET /api/runs/<id>, POST /api/run/<id>/stop (web-runs R3, R4).
    const runPath = /^\/api\/runs\/([^/]+)$/.exec(path);
    if (runPath) {
      if (req.method !== "GET") return apiError(405, "method-not-allowed");
      if (runPath[1] === "active") return json(200, runs.activeRun());
      const summary = runs.summary(decodeURIComponent(runPath[1]!));
      return summary ? json(200, summary) : apiError(404, "run-not-found");
    }
    const stopPath = /^\/api\/run\/([^/]+)\/stop$/.exec(path);
    if (stopPath) {
      if (req.method !== "POST") return apiError(405, "method-not-allowed");
      const runId = decodeURIComponent(stopPath[1]!);
      const r = runs.stop(runId);
      if (r === "unknown") return apiError(404, "run-not-found");
      // 409: nothing to interrupt (already finished, or a quick action that cannot be stopped).
      if (r === "finished") return apiError(409, "run-finished");
      if (r === "not-stoppable") return apiError(409, "run-not-stoppable");
      return json(200, { runId, signal: r.signal });
    }
    const isQuery = path === "/api/query";
    const isRun = path === "/api/run";
    if (!isQuery && !isRun && !EDIT_PATHS.includes(path)) return apiError(404, "not-found");
    if (req.method !== "POST") return apiError(405, "method-not-allowed");
    if (EDIT_PATHS.includes(path)) return edit.handle(req, path);

    let body: unknown;
    try {
      body = await req.json();
    } catch {
      return apiError(400, "bad-request", "body is not JSON");
    }
    const { argv } = (body ?? {}) as { argv?: unknown };
    if (!Array.isArray(argv) || !argv.every((a) => typeof a === "string")) {
      return apiError(400, "bad-request", "argv must be an array of strings");
    }
    if (isQuery) {
      if (!allowed(QUERY_ALLOWLIST, argv)) return apiError(400, "command-not-allowed");
      try {
        return json(200, await cache.query(argv, (body as QueryRequest).refresh === true));
      } catch (e) {
        if (e instanceof QueryError) return apiError(502, e.code, e.message);
        throw e;
      }
    }
    if (!allowed(RUN_ALLOWLIST, argv)) return apiError(400, "command-not-allowed");
    const started = runs.start(argv as RunRequest["argv"]);
    return "busy" in started ? json(409, { code: "busy", runId: started.busy }) : json(200, started);
  }

  /** An HTML page with a fresh style nonce in its CSP and in `<meta name="csp-nonce">` (E6). */
  async function html(file: string): Promise<Response> {
    const nonce = newNonce();
    return new Response(injectNonce(await Bun.file(file).text(), nonce), { headers: htmlHeaders(port, nonce) });
  }

  async function staticFile(pathname: string): Promise<Response> {
    let rel: string;
    try {
      rel = decodeURIComponent(pathname);
    } catch {
      return apiError(400, "bad-request");
    }
    if (rel.includes("\0") || rel.split(/[\\/]/).includes("..")) return apiError(404, "not-found");
    const file = resolve(root, "." + rel);
    if (file !== root && !file.startsWith(root + sep)) return apiError(404, "not-found");
    const isFile = existsSync(file) && statSync(file).isFile();
    const last = rel.split("/").pop() ?? "";
    if (isFile) {
      const f = Bun.file(file);
      return f.type.startsWith("text/html") ? html(file) : new Response(f, { headers: baseHeaders });
    }
    // Deep links (/packages, /packages/foo) get the app; missing assets stay 404.
    if (!last.includes(".")) return html(join(root, "index.html"));
    return apiError(404, "not-found");
  }

  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: opts.port,
    async fetch(req, srv) {
      const denied = checkHostAndOrigin(req, port);
      if (denied) return denied;
      const { pathname } = new URL(req.url);
      if (pathname === "/ws") {
        const proto = wsProtocol(req, opts.token);
        if (!proto) return apiError(401, "unauthorized", "Missing or wrong token");
        if (srv.upgrade(req, { headers: { "sec-websocket-protocol": proto } })) return undefined as never;
        return apiError(400, "bad-request", "WebSocket upgrade failed");
      }
      if (pathname === "/api" || pathname.startsWith("/api/")) {
        const unauth = checkBearer(req, opts.token);
        if (unauth) return unauth;
        return api(req, pathname);
      }
      if (req.method !== "GET" && req.method !== "HEAD") return apiError(405, "method-not-allowed");
      return staticFile(pathname);
    },
    websocket: {
      open(ws) {
        ws.subscribe("all");
        const hello: ServerMsg = { type: "hello", version: opts.version, dots: opts.dots };
        ws.send(JSON.stringify(hello));
      },
      message(ws, raw) {
        // Client to server: only `attach` (web-runs R3). Anything else is ignored.
        let m: unknown;
        try {
          m = JSON.parse(String(raw));
        } catch {
          return;
        }
        const { type, runId } = (m ?? {}) as Partial<ClientMsg>;
        if (type !== "attach" || typeof runId !== "string") return;
        // Synchronous, so no live broadcast lands in the middle of the replay. An unknown
        // run id gets nothing; the client learns that from GET /api/runs/<id> (404).
        runs.replay(runId, (msg) => ws.send(JSON.stringify(msg)));
      },
    },
    error(e) {
      console.error(`dots web: ${e.message}`);
      return apiError(500, "internal-error");
    },
  });
  port = server.port as number;
  // Bun listens before this point only if the port was free.

  const writeRecord = () => {
    if (!opts.record) return;
    mkdirSync(dirname(opts.record), { recursive: true });
    rmSync(opts.record, { force: true });
    writeFileSync(
      opts.record,
      JSON.stringify({ pid: process.pid, port, token: opts.token, version: opts.version }),
      { mode: 0o600 },
    );
    chmodSync(opts.record, 0o600);
  };
  writeRecord();

  if (opts.prefetch !== false) cache.prefetch();

  // The watcher needs `dots roots` first; it starts in the background so the address is
  // printed (and the page served) at once.
  let watcher: { close(): void } | undefined;
  let stopped = false;
  let watching: Promise<void> = Promise.resolve();
  if (opts.watch !== false) {
    watching = startWatch({
      dots,
      onChange: (lock) => {
        cache.markStale((argv) => argv[0] === "outdated" && !lock);
        publish({ type: "invalidate", keys: "all" });
      },
      ...opts.watchOptions,
    }).then((w) => {
      if (stopped) w.close();
      else watcher = w;
    }, (e) => console.error(`dots web: file watching is off: ${(e as Error).message}`));
  }

  return {
    port,
    watching,
    async stop() {
      stopped = true;
      watcher?.close();
      await runs.shutdown();
      if (opts.record) removeOwnRecord(opts.record, port);
      await server.stop(true);
    },
  };
}

/**
 * Remove the record only while it still describes this server: a server that started after
 * this one (same repo, machine and home) has replaced it, and its record must stay.
 */
function removeOwnRecord(path: string, port: number) {
  try {
    const r = JSON.parse(readFileSync(path, "utf8")) as { pid?: number; port?: number };
    if (r.pid !== process.pid || r.port !== port) return;
  } catch {
    return;
  }
  rmSync(path, { force: true });
}

// ---- command line ----

type Args = {
  dots: string;
  port: number;
  record?: string;
  version: string;
  tokenFd: boolean;
  tokenEnv?: string;
  open: boolean;
  editDefault?: "here" | "external";
  editor?: string;
  base: string[];
};

export function parseArgs(argv: string[]): Args {
  const dd = argv.indexOf("--");
  const own = dd >= 0 ? argv.slice(0, dd) : argv;
  const base = dd >= 0 ? argv.slice(dd + 1) : [];
  const a: Args = { dots: "dots", port: 0, version: "unknown", tokenFd: false, open: false, base };
  for (let i = 0; i < own.length; i++) {
    const flag = own[i]!;
    const value = () => {
      const v = own[++i];
      if (v === undefined) throw new Error(`${flag} needs a value`);
      return v;
    };
    switch (flag) {
      case "--dots": a.dots = value(); break;
      case "--port": a.port = Number(value()); break;
      case "--record": a.record = value(); break;
      case "--version": a.version = value(); break;
      case "--token-fd": value(); a.tokenFd = true; break;
      case "--token-env": a.tokenEnv = value(); break;
      case "--open": a.open = true; break;
      case "--edit-default": {
        const v = value();
        if (v !== "here" && v !== "external") throw new Error("--edit-default must be here or external");
        a.editDefault = v;
        break;
      }
      case "--editor": a.editor = value(); break;
      default: throw new Error(`unknown argument ${flag}`);
    }
  }
  if (!Number.isInteger(a.port) || a.port < 0 || a.port > 65535) throw new Error("--port must be 0-65535");
  return a;
}

/** The launch token: fd 3, an environment variable, or (dev loop only) a random one. */
function readToken(a: Args): string {
  let token: string | undefined;
  if (a.tokenFd) token = readFileSync(3, "utf8").trim();
  else if (a.tokenEnv) token = process.env[a.tokenEnv]?.trim();
  else return Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString("hex");
  if (!token || token.length < 32) throw new Error("the access token is missing or shorter than 128 bits");
  return token;
}

function fail(code: string, message: string, hint: string): never {
  console.error(`error[${code}]: ${message}\n  -> ${hint}`);
  process.exit(1);
}

function openBrowser(url: string) {
  const cmd =
    process.platform === "darwin" ? ["open", url] : process.platform === "win32" ? ["cmd", "/c", "start", "", url] : ["xdg-open", url];
  try {
    Bun.spawn(cmd, { stdin: "ignore", stdout: "ignore", stderr: "ignore" }).exited.catch(() => {});
  } catch {
    // No browser: the address is printed anyway.
  }
}

type Live = { stop(): Promise<void>; port: number; token: string };
const g = globalThis as { __dotsWeb?: Live };

export async function main(argv: string[]): Promise<void> {
  let a: Args;
  try {
    a = parseArgs(argv);
  } catch (e) {
    return fail("usage-error", (e as Error).message, "See web/README.md for the server arguments.");
  }
  // `bun --hot` re-runs this module: stop the previous server and keep its port and token.
  const prev = g.__dotsWeb;
  if (prev) await prev.stop();
  const token = prev?.token ?? (() => {
    try {
      return readToken(a);
    } catch (e) {
      return fail("usage-error", (e as Error).message, "Pass --token-fd 3 or --token-env <var>.");
    }
  })();
  const here = import.meta.dir;
  // In dist/ the app sits next to server.js; under `bun --hot server/main.ts` it is ../dist.
  const staticRoot = existsSync(join(here, "index.html")) ? here : join(here, "..", "dist");
  let srv: RunningServer;
  try {
    srv = await createServer({
      dots: a.dots,
      port: a.port || prev?.port || 0,
      token,
      version: a.version,
      base: a.base,
      record: a.record,
      staticRoot,
      editDefault: a.editDefault,
      editor: a.editor,
    });
  } catch (e) {
    const err = e as { code?: string; message: string };
    if (err.code === "EADDRINUSE") {
      return fail("port-in-use", `port ${a.port} is already in use`, "Choose another port with `--port`, or omit it for a free one.");
    }
    return fail("server-failed", err.message, "Run again; if it persists, report it.");
  }
  g.__dotsWeb = { stop: srv.stop, port: srv.port, token };
  const url = `http://127.0.0.1:${srv.port}/#t=${token}`;
  console.error(`dots web: ${url}`);
  if (a.open) openBrowser(url);

  if (!prev) {
    const quit = () => {
      void g.__dotsWeb?.stop().finally(() => process.exit(0));
    };
    process.on("SIGINT", quit);
    process.on("SIGTERM", quit);
  }
}

if (import.meta.main) await main(Bun.argv.slice(2));
