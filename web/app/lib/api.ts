// The app's only way to reach the server (design D6, D7, D8): `query()`, `run()`, `openEditor()`
// and the `/ws` connection that keeps queries current. Panels import `query`, `run` and
// `openEditor` from here and nothing else talks to the network.
import { batch, createSignal, getOwner, onCleanup, type Accessor } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { getToken } from "./token.ts";
import { initialRunState, reduceRun, type RunState } from "../runs/model.ts";
import { usesEvents } from "../runs/events-argv.ts";
import { editHref } from "../edit/target.ts";
import type { ActiveRun, ClientMsg, EditAnswer, EditKind, EditOpened, Health, QueryResponse, Report, RunStopped, RunSummary, ServerMsg } from "./wire.ts";

/** A query answer: the server's `QueryResponse` with the report typed (`StatusReport`, ...). */
export type Answer<R extends Report = Report> = Omit<QueryResponse, "report"> & { report: R };

/** What `dots edit` takes: `ghostty`, `ghostty:config/macos`, a bundle name, an override address, a todo id, `machine`. */
export type EditTarget = string;

/** The `finished` message of a run. */
export type Finished = Extract<ServerMsg, { type: "run"; phase: "finished" }>;

/**
 * Every failed call rejects with (or exposes) one of these. `code` is the server's error code
 * (`busy`, `command-not-allowed`, `unauthorized`, `report-invalid`, `dots-unavailable`, ...), or
 * `unreachable` (status 0) when the server could not be reached at all.
 */
export class ApiFailure extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly status = 0,
    /** Set on `busy`: the run that is in progress. */
    readonly runId?: string,
  ) {
    super(message);
    this.name = "ApiFailure";
  }
}

/**
 * The result of `query(argv)`. Calling it returns the latest answer (undefined until the first
 * one arrives). The answer is a Solid store, so reading `q()?.report.data.items[3].state` tracks
 * just that field, and a refetch replaces only what changed (`reconcile`, keyed by `name`).
 * Unlike `createResource` it never throws: an error leaves the last answer in place and shows
 * in `error`.
 */
export type Query<R extends Report = Report> = {
  (): Answer<R> | undefined;
  /** A fetch is in flight (the first one, a refetch after invalidation, or a refresh). */
  readonly loading: boolean;
  /** The last fetch failed; cleared by the next success. */
  readonly error: ApiFailure | undefined;
  /** Run the query again with `refresh: true` (the server adds `--refresh` where the command takes it). */
  refresh(): Promise<void>;
};

/** The command bar's view of the last action. */
export type RunRecord = {
  runId: string;
  /** `dots todo done 3` */
  commandLine: string;
  running: boolean;
  /** Set when finished. */
  exit?: number;
  /** Set when finished: the first error's message, or "Done". */
  headline?: string;
};

export type Connection = "connecting" | "open" | "closed";

export type WebSocketLike = {
  onopen: ((ev: unknown) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  close(): void;
  /** Client to server messages (`attach`); optional so test doubles need not have it. */
  send?(data: any): void;
};

export type ClientDeps = {
  fetch: (url: string, init: RequestInit) => Promise<Response>;
  WebSocket: new (url: string, protocols: string[]) => WebSocketLike;
  token: () => string | undefined;
  /** `ws://127.0.0.1:<port>/ws` */
  wsUrl: () => string;
  setTimeout: (fn: () => void, ms: number) => unknown;
  clearTimeout: (id: unknown) => void;
  /** Wait before reconnect attempt `n` (0, 1, ...). */
  backoff: (n: number) => number;
};

const defaults: ClientDeps = {
  fetch: (url, init) => globalThis.fetch(url, init),
  WebSocket: class {
    constructor(url: string, protocols: string[]) {
      return new globalThis.WebSocket(url, protocols) as unknown as WebSocketLike;
    }
  } as ClientDeps["WebSocket"],
  token: getToken,
  wsUrl: () => `ws://${location.host}/ws`,
  setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout: (id) => globalThis.clearTimeout(id as number),
  backoff: (n) => Math.min(250 * 2 ** n, 5000),
};

const MAX_FINISHED_KEPT = 20;
/** Runs whose messages the client keeps state for (web-runs R6). */
const MAX_RUNS_KEPT = 5;

type Entry = {
  key: string;
  argv: string[];
  store: { answer?: Answer };
  setAnswer: (a: Answer) => void;
  loading: Accessor<boolean>;
  setLoading: (v: boolean) => void;
  error: Accessor<ApiFailure | undefined>;
  setError: (e: ApiFailure | undefined) => void;
  /** Live `query()` owners; only entries in use refetch on invalidation. */
  users: number;
  /** Invalidated while nobody (or an older fetch) was looking. */
  dirty: boolean;
  seq: number;
  inflight?: Promise<void>;
};

export const commandLine = (argv: readonly string[]): string =>
  ["dots", ...argv].map((a) => (/^[\w@%+=:,./-]+$/.test(a) ? a : JSON.stringify(a))).join(" ");

/** What the command bar says about a finished run: the first error, else "Done". */
export function headlineOf(report: Report): string {
  const first = (report.errors as { message?: unknown }[])[0];
  if (typeof first?.message === "string") return first.message;
  return report.ok ? "Done" : "Failed";
}

export function createClient(overrides: Partial<ClientDeps> = {}) {
  const d: ClientDeps = { ...defaults, ...overrides };
  const entries = new Map<string, Entry>();
  const [connection, setConnection] = createSignal<Connection>("connecting");
  const [serverVersion, setServerVersion] = createSignal<string>();
  const [lastRun, setLastRun] = createSignal<RunRecord>();
  const [notice, setNotice] = createSignal<string>();
  const waiters = new Map<string, { resolve(f: Finished): void; reject(e: ApiFailure): void }>();
  const finished = new Map<string, Finished>();
  const runSlots = new Map<string, { get: Accessor<RunState>; set: (s: RunState) => void }>();
  /** Runs this tab asked to follow (the run view) and events runs it started: re-attached after a reconnect. */
  const attached = new Set<string>();
  const ownEvents = new Set<string>();
  const startListeners = new Set<(runId: string, argv: string[]) => void>();
  let socketOpen = false;
  const [editDefault, setEditDefault] = createSignal<"here" | "external">();
  let editDefaultLoad: Promise<"here" | "external"> | undefined;
  let navigate: ((to: string) => void) | undefined;
  const invalidateListeners = new Set<() => void>();
  const notifyInvalidated = () => {
    for (const fn of [...invalidateListeners]) fn();
  };
  let socket: WebSocketLike | undefined;
  let reconnectTimer: unknown;
  let attempt = 0;
  let everOpen = false;
  let stopped = true;

  const post = <T,>(path: string, body: unknown): Promise<T> => call<T>("POST", path, body);

  async function call<T>(method: "GET" | "POST", path: string, body?: unknown): Promise<T> {
    let res: Response;
    try {
      res = await d.fetch(path, {
        method,
        headers: method === "GET"
          ? { authorization: `Bearer ${d.token() ?? ""}` }
          : { "content-type": "application/json", authorization: `Bearer ${d.token() ?? ""}` },
        ...(method === "GET" ? {} : { body: JSON.stringify(body) }),
      });
    } catch (e) {
      throw new ApiFailure("unreachable", `The server is not reachable (${(e as Error).message})`);
    }
    let json: unknown;
    try {
      json = await res.json();
    } catch {
      json = undefined;
    }
    if (!res.ok) {
      const b = (json ?? {}) as { code?: string; message?: string; runId?: string };
      throw new ApiFailure(
        b.code ?? "error",
        b.message ?? `The server answered ${res.status}`,
        res.status,
        b.runId,
      );
    }
    return json as T;
  }

  function entryFor(key: string, argv: string[]): Entry {
    let e = entries.get(key);
    if (e) return e;
    const [store, setStore] = createStore<{ answer?: Answer }>({});
    const [loading, setLoading] = createSignal(false);
    const [error, setError] = createSignal<ApiFailure>();
    e = {
      key,
      argv,
      store,
      setAnswer: (a) => setStore("answer", reconcile(a, { key: "name" })),
      loading,
      setLoading,
      error,
      setError: (v) => setError(v),
      users: 0,
      dirty: false,
      seq: 0,
    };
    entries.set(key, e);
    return e;
  }

  function load(e: Entry, refresh = false): Promise<void> {
    if (e.inflight && !refresh) return e.inflight;
    e.dirty = false;
    const seq = ++e.seq;
    e.setLoading(true);
    const p: Promise<void> = (async () => {
      try {
        const r = await post<Answer>("/api/query", refresh ? { argv: e.argv, refresh: true } : { argv: e.argv });
        if (seq !== e.seq) return;
        batch(() => {
          e.setAnswer(r);
          e.setError(undefined);
        });
        // `r.stale`: the server answered from an invalidated entry and is refetching; it sends
        // an `invalidate` for this key when the new entry is in.
      } catch (err) {
        if (seq === e.seq) e.setError(err as ApiFailure);
      } finally {
        if (seq === e.seq) {
          e.inflight = undefined;
          e.setLoading(false);
          if (e.dirty && e.users > 0) void load(e);
        }
      }
    })();
    e.inflight = p;
    return p;
  }

  function invalidate(keys: string[] | "all") {
    for (const e of entries.values()) {
      if (keys !== "all" && !keys.includes(e.key)) continue;
      if (e.users > 0 && !e.inflight) void load(e);
      else e.dirty = true;
    }
  }

  function query<R extends Report = Report>(argv: readonly string[]): Query<R> {
    const a = [...argv];
    const e = entryFor(a.join("\u0000"), a);
    if (getOwner()) {
      e.users++;
      onCleanup(() => {
        e.users--;
      });
    }
    if (e.dirty || !e.store.answer) void load(e);
    const q = (() => e.store.answer) as Query<R>;
    Object.defineProperties(q, {
      loading: { get: () => e.loading() },
      error: { get: () => e.error() },
    });
    q.refresh = () => load(e, true);
    return q;
  }

  /**
   * Start a `dots` action and return as soon as its run id is known (web-runs). Rejects like
   * `run()`: `busy` (the error carries the running `runId`; `notice` says so),
   * `command-not-allowed`, `unreachable`. Updates `lastRun`. A run of an events command (apply,
   * upgrade, restore, todo check) also tells `onOwnRunStarted` listeners, which open its live view.
   */
  async function startRun(argv: readonly string[]): Promise<{ runId: string }> {
    let started: { runId: string };
    try {
      started = await post<{ runId: string }>("/api/run", { argv });
    } catch (e) {
      if (e instanceof ApiFailure && e.code === "busy") setNotice("An action is already running.");
      throw e;
    }
    const { runId } = started;
    if (lastRun()?.runId !== runId) {
      setLastRun({ runId, commandLine: commandLine(argv), running: true });
    }
    if (usesEvents(argv)) {
      ownEvents.add(runId);
      for (const cb of [...startListeners]) cb(runId, [...argv]);
    }
    return started;
  }

  /**
   * Run a `dots` action (design D7). Resolves with the `finished` message (also for a failing
   * command: look at `exit` and `report`). Rejects with `ApiFailure`: `busy` when another action is
   * running (`notice` says so), `command-not-allowed`, `unreachable`. Updates `lastRun`. A dropped
   * WebSocket rejects a quick action, but not an events run: it outlives the page, so the waiter
   * stays and resolves from the replay after the reconnect.
   */
  async function run(argv: readonly string[]): Promise<Finished> {
    const { runId } = await startRun(argv);
    const done = finished.get(runId);
    if (done) {
      finished.delete(runId);
      return done;
    }
    return new Promise<Finished>((resolve, reject) => waiters.set(runId, { resolve, reject }));
  }

  /** `POST /api/run/<id>/stop` (web-runs R4). */
  const stopRun = (runId: string): Promise<RunStopped> =>
    post<RunStopped>(`/api/run/${encodeURIComponent(runId)}/stop`, {});
  /** `GET /api/runs/active`. */
  const activeRun = (): Promise<ActiveRun | null> => call<ActiveRun | null>("GET", "/api/runs/active");
  /** `GET /api/runs/<id>`; rejects with `ApiFailure` code `run-not-found` (404) for an unknown run. */
  const runSummary = (runId: string): Promise<RunSummary> =>
    call<RunSummary>("GET", `/api/runs/${encodeURIComponent(runId)}`);

  function slot(runId: string) {
    let sl = runSlots.get(runId);
    if (sl) return sl;
    const [get, set] = createSignal<RunState>(initialRunState());
    sl = { get, set };
    runSlots.set(runId, sl);
    while (runSlots.size > MAX_RUNS_KEPT) {
      const oldest = [...runSlots.keys()].find((k) => k !== runId)!;
      runSlots.delete(oldest);
      attached.delete(oldest);
      ownEvents.delete(oldest);
    }
    return sl;
  }

  /** The reactive state of run `runId`, folded from its `run` messages (broadcast and replays). */
  const runState = (runId: string): Accessor<RunState> => slot(runId).get;

  function sendRaw(msg: ClientMsg) {
    if (socketOpen) socket?.send?.(JSON.stringify(msg));
  }

  /**
   * Ask the server to replay run `runId` to this page and keep streaming it. Sent now when the
   * socket is open, and again after every reconnect. The state resets on `started`, so a repeated
   * attach is harmless.
   */
  function attach(runId: string) {
    attached.add(runId);
    slot(runId);
    sendRaw({ type: "attach", runId });
  }

  /** Called with the run id when THIS tab starts an events run (the shell opens `/runs/<id>`). Returns the unsubscribe. */
  function onOwnRunStarted(cb: (runId: string, argv: string[]) => void): () => void {
    startListeners.add(cb);
    return () => startListeners.delete(cb);
  }

  /** `GET /api/health`'s `editDefault`, fetched once; "here" when the server cannot say. */
  function loadEditDefault(): Promise<"here" | "external"> {
    editDefaultLoad ??= (async () => {
      try {
        const res = await d.fetch("/api/health", {
          method: "GET",
          headers: { authorization: `Bearer ${d.token() ?? ""}` },
        });
        const h = (await res.json()) as Partial<Health>;
        const v = h.editDefault === "external" ? "external" : "here";
        setEditDefault(v);
        return v;
      } catch {
        editDefaultLoad = undefined; // try again next time
        return "here" as const;
      }
    })();
    return editDefaultLoad;
  }

  /** `POST /api/edit/read`: the file behind a target (`dots edit <target> --json`). */
  const editRead = (target: EditTarget, kind?: EditKind) => post<EditAnswer>("/api/edit/read", { target, kind });
  /** `POST /api/edit/write`: `expect` is the sha that was read, or `none`. A conflict is an answer, not a rejection. */
  const editWrite = (target: EditTarget, content: string, expect: string, kind?: EditKind) =>
    post<EditAnswer>("/api/edit/write", { target, content, expect, kind });

  /**
   * Open an editor on a `dots edit` target (design D8, web-editor E1). `mode` undefined takes the
   * server's default (`[web] edit`, from `/api/health`). "here" goes to `/edit/<target>`;
   * "external" asks the server to start the editor, and the command bar says how it went.
   */
  async function openEditor(target: EditTarget, mode?: "here" | "external"): Promise<void> {
    const m = mode ?? (await loadEditDefault());
    if (m === "here") {
      const href = editHref(target);
      if (navigate) navigate(href);
      else globalThis.location.assign(href);
      return;
    }
    try {
      const r = await post<EditOpened>("/api/edit/open", { target });
      setNotice(`Opened ${r.path} in the editor`);
    } catch (e) {
      setNotice(e instanceof ApiFailure ? e.message || e.code : String(e));
    }
  }

  function onMessage(msg: ServerMsg) {
    switch (msg.type) {
      case "hello":
        setServerVersion(msg.version);
        break;
      case "invalidate":
        invalidate(msg.keys);
        notifyInvalidated();
        break;
      case "run":
        slot(msg.runId).set(reduceRun(slot(msg.runId).get(), msg));
        if (msg.phase === "started") {
          setLastRun({ runId: msg.runId, commandLine: commandLine(msg.argv), running: true });
        } else if (msg.phase === "finished") {
          const prev = lastRun();
          setLastRun({
            runId: msg.runId,
            commandLine: prev?.runId === msg.runId ? prev.commandLine : "dots",
            running: false,
            exit: msg.exit,
            headline: headlineOf(msg.report),
          });
          const w = waiters.get(msg.runId);
          if (w) {
            waiters.delete(msg.runId);
            w.resolve(msg);
          } else {
            finished.set(msg.runId, msg);
            if (finished.size > MAX_FINISHED_KEPT) finished.delete(finished.keys().next().value!);
          }
        }
        break;
    }
  }

  function connect() {
    if (stopped) return;
    const ws = new d.WebSocket(d.wsUrl(), [`dots.${d.token() ?? ""}`]);
    socket = ws;
    ws.onopen = () => {
      const reconnected = everOpen;
      everOpen = true;
      attempt = 0;
      socketOpen = true;
      setConnection("open");
      for (const id of new Set([...attached, ...(reconnected ? ownEvents : [])])) {
        if (!runSlots.get(id)?.get().result) sendRaw({ type: "attach", runId: id });
      }
      if (reconnected) {
        for (const e of entries.values()) {
          if (e.users > 0) void load(e);
          else e.dirty = true;
        }
        notifyInvalidated();
      }
    };
    ws.onmessage = (ev) => {
      try {
        onMessage(JSON.parse(String(ev.data)) as ServerMsg);
      } catch {
        // not a message of ours
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      socketOpen = false;
      setConnection("closed");
      const lost = new ApiFailure("unreachable", "The server is not reachable");
      for (const [id, w] of waiters) {
        // An events run outlives the page: keep waiting, the replay after the reconnect ends it.
        if (ownEvents.has(id)) continue;
        waiters.delete(id);
        w.reject(lost);
      }
      const last = lastRun();
      if (last?.running && !ownEvents.has(last.runId)) setLastRun({ ...lastRun()!, running: false, headline: lost.message });
      if (!stopped) reconnectTimer = d.setTimeout(connect, d.backoff(attempt++));
    };
  }

  return {
    query,
    run,
    startRun,
    stopRun,
    activeRun,
    runSummary,
    runState,
    attach,
    onOwnRunStarted,
    openEditor,
    editRead,
    editWrite,
    /** The server's `[web] edit` default once known (after the first `openEditor` without a mode, or `loadEditDefault()`). */
    editDefault: editDefault as Accessor<"here" | "external" | undefined>,
    loadEditDefault,
    /** The Shell registers the router's navigate function here; `openEditor(_, "here")` uses it. */
    setNavigate(fn: ((to: string) => void) | undefined) {
      navigate = fn;
    },
    /** `fn` runs on every `invalidate` message and after a reconnect. Returns the unsubscribe. */
    onInvalidate(fn: () => void): () => void {
      invalidateListeners.add(fn);
      return () => invalidateListeners.delete(fn);
    },
    /** Connect `/ws` (and reconnect with backoff). Call once. */
    start() {
      if (!stopped) return;
      stopped = false;
      connect();
    },
    stop() {
      stopped = true;
      socketOpen = false;
      d.clearTimeout(reconnectTimer);
      const ws = socket;
      socket = undefined;
      ws?.close();
    },
    connection: connection as Accessor<Connection>,
    serverVersion: serverVersion as Accessor<string | undefined>,
    lastRun: lastRun as Accessor<RunRecord | undefined>,
    /** A short message for the command bar ("An action is already running."). */
    notice: notice as Accessor<string | undefined>,
    dismissNotice: () => setNotice(undefined),
  };
}

export type Client = ReturnType<typeof createClient>;

/** The client of the page: `start()` it once from `main.tsx`; panels use the three functions below. */
export const client: Client = createClient();

/**
 * A reactive query of `dots <argv> --json` (design D6):
 *
 *     query<R extends Report = Report>(argv: readonly string[]): Query<R>
 *
 *     const status = query<StatusAll>(["status", "--all"]);
 *     status()?.report.data.items   // Answer: { key, report, fetchedAt, stale, exit }
 *     status.loading; status.error; await status.refresh();
 *
 * The client cache is keyed like the server's (argv joined with NUL), so every `query` of the
 * same argv shares one answer. The answer is fetched when first asked for, refetched when the
 * server invalidates its key (or "all") while a Solid owner that called `query` is alive, and
 * on `refresh()` (which sends `refresh: true`). Store updates use `reconcile`, so only changed
 * rows re-render. Call it inside a component or a reactive root: the owner's cleanup ends its
 * "in use". See `Query` for the result.
 */
export const query: <R extends Report = Report>(argv: readonly string[]) => Query<R> = client.query;

/**
 * Run a `dots` action (design D7):
 *
 *     run(argv: readonly string[]): Promise<Finished>
 *
 * Resolves with the `finished` message (also for a failing command: read `exit` and `report`)
 * and updates the command bar. Rejects with `ApiFailure`: code `busy` (status 409, `runId` of the
 * running action; the page says an action is running), `command-not-allowed`, or `unreachable`.
 */
export const run: (argv: readonly string[]) => Promise<Finished> = client.run;

/**
 * Open an editor on a `dots edit` target (design D8):
 *
 *     openEditor(target: EditTarget, mode?: "here" | "external"): Promise<void>
 *
 * With no `mode` the server's `[web] edit` decides (fallback "here"). "here" opens `/edit/<target>`
 * in the page; "external" starts the configured editor, and the command bar shows the result or
 * the server's error.
 */
export const openEditor: (target: EditTarget, mode?: "here" | "external") => Promise<void> = client.openEditor;

/** Start an action and get its run id as soon as the server has it (`run()` waits for the end). */
export const startRun: (argv: readonly string[]) => Promise<{ runId: string }> = client.startRun;
