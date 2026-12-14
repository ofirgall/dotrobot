import { afterEach, describe, expect, test } from "bun:test";
import type { Executor } from "../server/runs.ts";
import { connect, start, type Started, TOKEN, until, VERSION } from "./helpers.ts";

let s: Started;
afterEach(() => s.stop());

describe("run API", () => {
  test("a run sends started, finished and then invalidate all", async () => {
    s = await start();
    const { ws, messages } = await connect(s.port);
    const r = await s.post("/api/run", { argv: ["todo", "done", "t1"] });
    expect(r.status).toBe(200);
    const { runId } = await r.json();
    expect(typeof runId).toBe("string");
    await until(() => messages.some((m) => m.type === "invalidate"));
    const run = messages.filter((m) => m.type === "run");
    expect(run.map((m) => m.phase)).toEqual(["started", "finished"]);
    expect(run[0]).toEqual({ type: "run", runId, phase: "started", argv: ["todo", "done", "t1"] });
    expect(run[1]).toEqual({
      type: "run", runId, phase: "finished", exit: 0,
      report: { schema: "dots/todo@1", ok: true, data: {}, warnings: [], errors: [] },
    });
    expect(messages.at(-1)).toEqual({ type: "invalidate", keys: "all" });
    expect(s.fx.calls()).toEqual([`todo done t1 --json --no-input --color never --home ${s.fx.home} --offline`]);
    ws.close();
  });

  test("a second run while one is active is 409 busy with the active runId", async () => {
    s = await start();
    s.fx.sleep(0.4);
    const { ws, messages } = await connect(s.port);
    const first = await (await s.post("/api/run", { argv: ["todo", "done", "a"] })).json();
    const second = await s.post("/api/run", { argv: ["todo", "done", "b"] });
    expect(second.status).toBe(409);
    expect(await second.json()).toEqual({ code: "busy", runId: first.runId });
    await until(() => messages.some((m) => m.phase === "finished"), 5000);
    const third = await s.post("/api/run", { argv: ["todo", "done", "c"] });
    expect(third.status).toBe(200);
    ws.close();
  });

  test("a finished run marks cached reports stale", async () => {
    s = await start();
    await s.post("/api/query", { argv: ["doctor"] });
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["todo", "done", "t"] });
    await until(() => messages.some((m) => m.type === "invalidate"));
    expect((await (await s.post("/api/query", { argv: ["doctor"] })).json()).stale).toBe(true);
    ws.close();
  });

  test("the executor is swappable and may emit events", async () => {
    const executor: Executor = async (_argv, emit) => {
      emit({ step: 1 });
      return { exit: 3, report: { schema: "x", ok: false, data: null, warnings: [], errors: [] } };
    };
    s = await start({ executor });
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["todo", "done", "t"] });
    await until(() => messages.some((m) => m.phase === "finished"));
    expect(messages.filter((m) => m.type === "run").map((m) => m.phase)).toEqual(["started", "event", "finished"]);
    expect(messages.find((m) => m.phase === "event").event).toEqual({ step: 1 });
    expect(messages.find((m) => m.phase === "finished").exit).toBe(3);
    ws.close();
  });
});

describe("edit API", () => {
  test("a body without a valid target is 400 bad-target (the stub is gone; see edit.test.ts)", async () => {
    s = await start();
    for (const p of ["open", "read", "write"]) {
      const r = await s.post(`/api/edit/${p}`, {});
      expect(r.status).toBe(400);
      expect(await r.json()).toMatchObject({ code: "bad-target" });
    }
  });
});

describe("WebSocket", () => {
  test("a valid subprotocol token gets hello, echoed back", async () => {
    s = await start();
    const { ws, messages } = await connect(s.port);
    await until(() => messages.length > 0);
    expect(messages[0]).toEqual({ type: "hello", version: VERSION, dots: s.fx.fake });
    expect(ws.protocol).toBe(`dots.${TOKEN}`);
    ws.close();
  });

  test("a wrong or missing token is refused", async () => {
    s = await start();
    await expect(connect(s.port, "b".repeat(64))).rejects.toThrow();
    const none = new WebSocket(`ws://127.0.0.1:${s.port}/ws`);
    await new Promise<void>((res) => {
      none.onerror = () => res();
      none.onopen = () => res();
    });
    expect(none.readyState).not.toBe(WebSocket.OPEN);
    const raw = await fetch(`${s.url}/ws`);
    expect(raw.status).toBe(401);
  });

  test("broadcasts reach every client", async () => {
    s = await start();
    const a = await connect(s.port);
    const b = await connect(s.port);
    await s.post("/api/run", { argv: ["todo", "done", "t"] });
    await until(() => a.messages.some((m) => m.type === "invalidate") && b.messages.some((m) => m.type === "invalidate"));
    a.ws.close();
    b.ws.close();
  });
});
