import { afterEach, describe, expect, test } from "bun:test";
import { sleep, start, TOKEN, type Started, until } from "./helpers.ts";

let s: Started;
afterEach(() => s.stop());

describe("query API and cache", () => {
  test("response has the D6 shape", async () => {
    s = await start();
    const before = Date.now();
    const r = await s.post("/api/query", { argv: ["status", "--all"] });
    const body = await r.json();
    expect(Object.keys(body).sort()).toEqual(["exit", "fetchedAt", "key", "report", "stale"]);
    expect(body.key).toBe("status\u0000--all");
    expect(body.report).toEqual({
      schema: "dots/status@1", ok: true, data: { packages: [] }, warnings: [], errors: [],
    });
    expect(body.exit).toBe(0);
    expect(body.stale).toBe(false);
    expect(body.fetchedAt).toBeGreaterThanOrEqual(before);
  });

  test("two concurrent identical queries share one spawn; a later one is a hit", async () => {
    s = await start();
    s.fx.sleep(0.3);
    const [a, b] = await Promise.all([
      s.post("/api/query", { argv: ["todo"] }),
      s.post("/api/query", { argv: ["todo"] }),
    ]);
    expect((await a.json()).fetchedAt).toBe((await b.json()).fetchedAt);
    await s.post("/api/query", { argv: ["todo"] });
    expect(s.fx.calls().filter((c) => c.startsWith("todo"))).toHaveLength(1);
  });

  test("at most 4 children run; the fifth waits for a slot", async () => {
    s = await start();
    s.fx.sleep(0.6);
    const names = ["a", "b", "c", "d", "e"];
    const all = names.map((n) => s.post("/api/query", { argv: ["why", n] }));
    await until(() => s.fx.calls().length >= 4);
    await sleep(250);
    expect(s.fx.calls()).toHaveLength(4);
    const results = await Promise.all(all);
    expect(results.every((r) => r.status === 200)).toBe(true);
    expect(s.fx.calls()).toHaveLength(5);
  });

  test("refresh reruns and adds --refresh only where accepted", async () => {
    s = await start();
    await s.post("/api/query", { argv: ["status", "--all"] });
    await s.post("/api/query", { argv: ["status", "--all"], refresh: true });
    await s.post("/api/query", { argv: ["todo"] });
    await s.post("/api/query", { argv: ["todo"], refresh: true });
    const calls = s.fx.calls();
    expect(calls).toHaveLength(4);
    expect(calls[0]).not.toContain("--refresh");
    expect(calls[1]).toContain("status --all --refresh --json");
    expect(calls[3]).not.toContain("--refresh");
  });

  test("a stale entry is returned with stale:true and refetched in the background", async () => {
    s = await start();
    const first = await (await s.post("/api/query", { argv: ["lint"] })).json();
    // A finished run marks the whole cache stale.
    await s.post("/api/run", { argv: ["todo", "done", "t"] });
    await sleep(300);
    const second = await (await s.post("/api/query", { argv: ["lint"] })).json();
    expect(second.stale).toBe(true);
    expect(second.fetchedAt).toBe(first.fetchedAt);
    await sleep(300);
    const third = await (await s.post("/api/query", { argv: ["lint"] })).json();
    expect(third.stale).toBe(false);
    expect(third.fetchedAt).toBeGreaterThan(first.fetchedAt);
    expect(s.fx.calls().filter((c) => c.startsWith("lint"))).toHaveLength(2);
  });

  test("a stale hit's background refetch sends exactly one invalidate for its key", async () => {
    s = await start();
    await s.post("/api/query", { argv: ["lint"] });
    const msgs: any[] = [];
    const ws = new WebSocket(`ws://127.0.0.1:${s.port}/ws`, [`dots.${TOKEN}`]);
    ws.onmessage = (e) => msgs.push(JSON.parse(String(e.data)));
    await until(() => msgs.some((m) => m.type === "hello"));
    s.fx.sleep(0.2); // keep the refetch running while a second hit joins it
    await s.post("/api/run", { argv: ["todo", "done", "t"] }); // marks the cache stale: invalidate "all"
    await until(() => msgs.some((m) => m.keys === "all"));
    const before = msgs.length;
    const [a, b] = await Promise.all([
      s.post("/api/query", { argv: ["lint"] }),
      s.post("/api/query", { argv: ["lint"] }),
    ]);
    expect((await a.json()).stale).toBe(true);
    expect((await b.json()).stale).toBe(true);
    await until(() => msgs.length > before);
    await sleep(300);
    expect(msgs.slice(before)).toEqual([{ type: "invalidate", keys: ["lint"] }]);
    // An ordinary first fetch and a refresh the client awaits send none.
    await s.post("/api/query", { argv: ["facts"] });
    await s.post("/api/query", { argv: ["lint"], refresh: true });
    await sleep(200);
    expect(msgs.slice(before)).toHaveLength(1);
    ws.close();
  });

  test("a report that is not JSON is 502 report-invalid and is not cached", async () => {
    s = await start();
    for (let i = 0; i < 2; i++) {
      const r = await s.post("/api/query", { argv: ["why", "bad"] });
      expect(r.status).toBe(502);
      expect(await r.json()).toMatchObject({ code: "report-invalid" });
    }
    expect(s.fx.calls()).toHaveLength(2);
  });

  test("startup prefetch fetches status --all, todo, log and doctor", async () => {
    s = await start({ prefetch: true });
    await until(() => s.fx.calls().length >= 4);
    await sleep(300); // let the last child finish and fill the cache
    const cmds = s.fx.calls();
    expect(cmds.some((c) => c.startsWith("status --all "))).toBe(true);
    for (const c of ["todo ", "log ", "doctor "]) expect(cmds.some((x) => x.startsWith(c))).toBe(true);
    const before = s.fx.calls().length;
    const r = await (await s.post("/api/query", { argv: ["status", "--all"] })).json();
    expect(r.stale).toBe(false);
    expect(s.fx.calls().length).toBe(before);
  });
});
