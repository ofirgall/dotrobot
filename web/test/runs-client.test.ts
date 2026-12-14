// web-runs 3.x: the client's run plumbing (startRun, run state, attach, reconnects, own-run hook).
import { beforeEach, describe, expect, test } from "bun:test";
import { ApiFailure, createClient, type ClientDeps, type WebSocketLike } from "../app/lib/api.ts";
import type { ServerMsg } from "../app/lib/wire.ts";
import { report, settle } from "./app-helpers.ts";
import { fixtureMessages } from "./runs-model.ts";

class Sock implements WebSocketLike {
  static all: Sock[] = [];
  onopen: WebSocketLike["onopen"] = null;
  onclose: WebSocketLike["onclose"] = null;
  onmessage: WebSocketLike["onmessage"] = null;
  sent: any[] = [];
  constructor() {
    Sock.all.push(this);
  }
  close() {}
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  open() {
    this.onopen?.({});
  }
  drop() {
    this.onclose?.({});
  }
  push(m: ServerMsg) {
    this.onmessage?.({ data: JSON.stringify(m) });
  }
}

type Call = { method: string; path: string; body?: any };
function setup(respond: (c: Call) => { status?: number; body: unknown } = () => ({ body: { runId: "run1" } })) {
  const calls: Call[] = [];
  const timers: (() => void)[] = [];
  const deps: Partial<ClientDeps> = {
    fetch: async (path, init) => {
      const c: Call = { method: String(init.method), path, body: init.body ? JSON.parse(String(init.body)) : undefined };
      calls.push(c);
      const r = respond(c);
      return new Response(JSON.stringify(r.body), { status: r.status ?? 200 });
    },
    WebSocket: Sock as unknown as ClientDeps["WebSocket"],
    token: () => "tok",
    wsUrl: () => "ws://x/ws",
    setTimeout: (fn) => timers.push(fn) - 1,
    clearTimeout: () => {},
    backoff: () => 1,
  };
  const client = createClient(deps);
  return { client, calls, fire: () => timers.splice(0).forEach((f) => f()) };
}

beforeEach(() => {
  Sock.all.length = 0;
});

const started = (runId: string, argv: string[] = ["apply", "--yes"]): ServerMsg => ({ type: "run", runId, phase: "started", argv });
const finishedMsg = (runId: string, exit = 0): ServerMsg => ({ type: "run", runId, phase: "finished", exit, report: report("dots/apply@1", {}) });

describe("startRun", () => {
  test("returns the run id before the run ends; events argv tell the listeners, quick ones do not", async () => {
    const { client } = setup();
    const seen: string[] = [];
    const off = client.onOwnRunStarted((id, argv) => seen.push(`${id}:${argv[0]}`));
    expect(await client.startRun(["apply", "x", "--yes"])).toEqual({ runId: "run1" });
    expect(client.lastRun()).toMatchObject({ runId: "run1", running: true, commandLine: "dots apply x --yes" });
    await client.startRun(["todo", "done", "1"]);
    expect(seen).toEqual(["run1:apply"]);
    off();
    await client.startRun(["upgrade", "--all"]);
    expect(seen).toEqual(["run1:apply"]);
  });
  test("busy rejects with the running id and sets the notice", async () => {
    const { client } = setup(() => ({ status: 409, body: { code: "busy", runId: "other" } }));
    const e = await client.startRun(["apply", "--yes"]).catch((x) => x);
    expect(e).toBeInstanceOf(ApiFailure);
    expect(e.runId).toBe("other");
    expect(client.notice()).toBe("An action is already running.");
  });
  test("run() on top of it still resolves with the finished message", async () => {
    const { client } = setup();
    client.start();
    Sock.all[0]!.open();
    const p = client.run(["apply", "--yes"]);
    await settle();
    Sock.all[0]!.push(started("run1"));
    Sock.all[0]!.push(finishedMsg("run1"));
    expect((await p).exit).toBe(0);
  });
});

describe("stop and the read endpoints", () => {
  test("paths and methods", async () => {
    const { client, calls } = setup((c) => ({ body: c.path.endsWith("active") ? null : { runId: "run1", signal: "SIGINT" } }));
    expect(await client.stopRun("run1")).toEqual({ runId: "run1", signal: "SIGINT" });
    expect(await client.activeRun()).toBeNull();
    await client.runSummary("run 1");
    expect(calls.map((c) => `${c.method} ${c.path}`)).toEqual(["POST /api/run/run1/stop", "GET /api/runs/active", "GET /api/runs/run%201"]);
  });
  test("an unknown run is a 404 ApiFailure", async () => {
    const { client } = setup(() => ({ status: 404, body: { code: "run-not-found" } }));
    const e = await client.runSummary("nope").catch((x) => x);
    expect([e.status, e.code]).toEqual([404, "run-not-found"]);
  });
});

describe("run state", () => {
  test("folds the messages of a run, broadcast or replayed", () => {
    const { client } = setup();
    client.start();
    const ws = Sock.all[0]!;
    ws.open();
    const state = client.runState("run1");
    expect(state().seen).toBe(false);
    for (const m of fixtureMessages("apply-success", "run1")) ws.push(m);
    expect(state().steps.map((s) => s.id)).toEqual(["batch:0", "batch:1", "batch:2"]);
    expect(state().result?.exit).toBe(0);
  });
  test("keeps the last 5 runs", () => {
    const { client } = setup();
    client.start();
    const ws = Sock.all[0]!;
    ws.open();
    for (let i = 1; i <= 7; i++) ws.push(started(`r${i}`));
    expect(client.runState("r7")().seen).toBe(true);
    expect(client.runState("r3")().seen).toBe(true);
    expect(client.runState("r1")().seen).toBe(false);
  });
});

describe("attach", () => {
  test("queued until the socket opens, then sent", () => {
    const { client } = setup();
    client.start();
    const ws = Sock.all[0]!;
    client.attach("run1");
    expect(ws.sent).toEqual([]);
    ws.open();
    expect(ws.sent).toEqual([{ type: "attach", runId: "run1" }]);
    client.attach("run2");
    expect(ws.sent.at(-1)).toEqual({ type: "attach", runId: "run2" });
  });
  test("re-sent for unfinished runs after every reconnect; the replay is idempotent", async () => {
    const { client, fire } = setup();
    client.start();
    let ws = Sock.all[0]!;
    ws.open();
    client.attach("run1");
    client.attach("done");
    ws.push(started("done"));
    ws.push(finishedMsg("done"));
    const replay = fixtureMessages("apply-success", "run1").slice(0, 8);
    for (const m of replay) ws.push(m);
    const before = client.runState("run1")();
    ws.drop();
    fire();
    ws = Sock.all[1]!;
    ws.open();
    expect(ws.sent).toEqual([{ type: "attach", runId: "run1" }]);
    for (const m of replay) ws.push(m);
    expect({ ...client.runState("run1")(), seenAt: 0 }).toEqual({ ...before, seenAt: 0 });
  });
});

describe("disconnects", () => {
  test("an events run survives a dropped socket and resolves from the replay", async () => {
    const { client, fire } = setup();
    client.start();
    let ws = Sock.all[0]!;
    ws.open();
    const p = client.run(["apply", "x", "--yes"]);
    await settle();
    ws.push(started("run1", ["apply", "x", "--yes"]));
    ws.drop();
    await settle();
    expect(client.lastRun()!.running).toBe(true);
    fire();
    ws = Sock.all[1]!;
    ws.open();
    expect(ws.sent).toEqual([{ type: "attach", runId: "run1" }]);
    ws.push(started("run1", ["apply", "x", "--yes"]));
    ws.push(finishedMsg("run1"));
    expect((await p).exit).toBe(0);
    expect(client.lastRun()).toMatchObject({ running: false, exit: 0 });
  });
  test("a quick run is still rejected", async () => {
    const { client } = setup();
    client.start();
    const ws = Sock.all[0]!;
    ws.open();
    const p = client.run(["todo", "done", "1"]).catch((e) => e);
    await settle();
    ws.drop();
    expect((await p).code).toBe("unreachable");
  });
});
