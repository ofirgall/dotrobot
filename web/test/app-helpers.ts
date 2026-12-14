// Fakes for the app's network layer: a fetch that answers from a script and a WebSocket the
// test drives by hand.
import type { QueryResponse, Report, ServerMsg } from "../app/lib/wire.ts";
import type { ClientDeps, WebSocketLike } from "../app/lib/api.ts";

export const report = (schema: string, data: unknown, extra: Partial<Report> = {}): Report => ({
  schema,
  ok: true,
  data,
  warnings: [],
  errors: [],
  ...extra,
});

export const answer = (argv: string[], r: Report, extra: Partial<QueryResponse> = {}): QueryResponse => ({
  key: argv.join("\u0000"),
  report: r,
  fetchedAt: Date.now(),
  stale: false,
  exit: 0,
  ...extra,
});

export type Call = { path: string; body: any; headers: Record<string, string> };
export type Reply = { status?: number; body: unknown };

export class FakeSocket implements WebSocketLike {
  static all: FakeSocket[] = [];
  onopen: WebSocketLike["onopen"] = null;
  onclose: WebSocketLike["onclose"] = null;
  onmessage: WebSocketLike["onmessage"] = null;
  closed = false;
  constructor(
    readonly url: string,
    readonly protocols: string[],
  ) {
    FakeSocket.all.push(this);
  }
  close() {
    this.closed = true;
  }
  open() {
    this.onopen?.({});
  }
  send(msg: ServerMsg) {
    this.onmessage?.({ data: JSON.stringify(msg) });
  }
  drop() {
    this.onclose?.({});
  }
}

export function fakeNetwork(respond: (call: Call) => Reply | Promise<Reply>) {
  const calls: Call[] = [];
  const timers: { fn: () => void; ms: number; id: number; cleared: boolean }[] = [];
  const deps: Partial<ClientDeps> = {
    fetch: async (path, init) => {
      const call: Call = {
        path,
        body: init.body ? JSON.parse(String(init.body)) : undefined,
        headers: init.headers as Record<string, string>,
      };
      calls.push(call);
      const r = await respond(call);
      return new Response(JSON.stringify(r.body), { status: r.status ?? 200 });
    },
    WebSocket: FakeSocket as unknown as ClientDeps["WebSocket"],
    token: () => "tok",
    wsUrl: () => "ws://127.0.0.1:1/ws",
    setTimeout: (fn, ms) => {
      const t = { fn, ms, id: timers.length, cleared: false };
      timers.push(t);
      return t.id;
    },
    clearTimeout: (id) => {
      const t = timers[id as number];
      if (t) t.cleared = true;
    },
    backoff: (n) => 100 * (n + 1),
  };
  return {
    deps,
    calls,
    timers,
    /** Run the pending timers (once each, in order). */
    fire() {
      for (const t of timers.splice(0)) if (!t.cleared) t.fn();
    },
  };
}

/** Let promises settle. */
export const settle = () => new Promise<void>((r) => setTimeout(r, 0));

/**
 * Solid delegates events on the `document` that existed when a component module was first
 * imported. A test file that registers a fresh happy-dom window after another file did must
 * delegate again on its own document, or clicks, keys and input never reach the handlers.
 */
export async function rebindEvents() {
  const { delegateEvents } = await import("solid-js/web");
  delegateEvents(["click", "input", "keydown", "focusin", "focusout", "change"], document);
}

/** Settle until the lazy panel has loaded (a `main h1` exists), at most 50 turns. */
export async function settleMounted(root: Element) {
  for (let i = 0; i < 50 && !root.querySelector("main h1"); i++) await settle();
  await settle();
}
