import { beforeEach, describe, expect, test } from "bun:test";
import { createRoot } from "solid-js";
import { ApiFailure, createClient, headlineOf } from "../app/lib/api.ts";
import type { Report } from "../app/lib/wire.ts";
import { answer, FakeSocket, fakeNetwork, report, settle } from "./app-helpers.ts";

const STATUS = ["status", "--all"];
const KEY = STATUS.join("\u0000");

beforeEach(() => {
  FakeSocket.all.length = 0;
});

function setup(respond?: Parameters<typeof fakeNetwork>[0]) {
  let n = 0;
  const net = fakeNetwork(
    respond ??
      ((c) => ({
        body: answer(c.body.argv, report("dots/x@1", { n: ++n, items: [{ name: "a", v: 1 }, { name: "b", v: 1 }] })),
      })),
  );
  const client = createClient(net.deps);
  return { net, client };
}

describe("query", () => {
  test("posts argv with the bearer token and exposes the answer", async () => {
    const { net, client } = setup();
    await createRoot(async (dispose) => {
      const q = client.query(STATUS);
      expect(q.loading).toBe(true);
      expect(q()).toBeUndefined();
      await settle();
      expect(net.calls).toHaveLength(1);
      expect(net.calls[0]!.path).toBe("/api/query");
      expect(net.calls[0]!.body).toEqual({ argv: STATUS });
      expect(net.calls[0]!.headers.authorization).toBe("Bearer tok");
      expect(q()!.key).toBe(KEY);
      expect(q()!.stale).toBe(false);
      expect(q()!.exit).toBe(0);
      expect(q.loading).toBe(false);
      expect(q.error).toBeUndefined();
      dispose();
    });
  });

  test("the same argv shares one cache entry and one fetch", async () => {
    const { net, client } = setup();
    await createRoot(async (dispose) => {
      const a = client.query(STATUS);
      const b = client.query(STATUS);
      await settle();
      expect(net.calls).toHaveLength(1);
      expect(a()).toBe(b());
      client.query(["todo"]);
      await settle();
      expect(net.calls).toHaveLength(2);
      dispose();
    });
  });

  test("a later query of a cached key answers at once without fetching", async () => {
    const { net, client } = setup();
    await createRoot(async (dispose) => {
      client.query(STATUS);
      await settle();
      dispose();
    });
    await createRoot(async (dispose) => {
      expect(client.query(STATUS)()).toBeDefined();
      await settle();
      expect(net.calls).toHaveLength(1);
      dispose();
    });
  });

  test("refresh sends refresh: true", async () => {
    const { net, client } = setup();
    await createRoot(async (dispose) => {
      const q = client.query(STATUS);
      await settle();
      await q.refresh();
      expect(net.calls).toHaveLength(2);
      expect(net.calls[1]!.body).toEqual({ argv: STATUS, refresh: true });
      dispose();
    });
  });

  test("a refetch keeps unchanged rows (reconcile) and changes only what differs", async () => {
    let v = 1;
    const { client } = setup((c) => ({
      body: answer(c.body.argv, report("dots/x@1", { items: [{ name: "a", v: 1 }, { name: "b", v }] })),
    }));
    await createRoot(async (dispose) => {
      const q = client.query(STATUS);
      await settle();
      const rows = (q()!.report.data as { items: { name: string; v: number }[] }).items;
      const [a, b] = [rows[0]!, rows[1]!];
      v = 2;
      await q.refresh();
      const after = (q()!.report.data as { items: { name: string; v: number }[] }).items;
      expect(after[0]).toBe(a); // same object: that row does not re-render
      expect(after[1]).toBe(b); // matched by name, updated in place
      expect(b.v).toBe(2);
      dispose();
    });
  });

  test("an error keeps the last answer and shows in .error", async () => {
    let fail = false;
    const { client } = setup((c) =>
      fail
        ? { status: 502, body: { code: "dots-unavailable", message: "cannot run dots" } }
        : { body: answer(c.body.argv, report("dots/x@1", {})) },
    );
    await createRoot(async (dispose) => {
      const q = client.query(STATUS);
      await settle();
      fail = true;
      await q.refresh();
      expect(q()).toBeDefined();
      expect(q.error).toBeInstanceOf(ApiFailure);
      expect(q.error!.code).toBe("dots-unavailable");
      expect(q.error!.status).toBe(502);
      dispose();
    });
  });
});

describe("invalidation over /ws", () => {
  function connected() {
    const s = setup();
    s.client.start();
    const ws = FakeSocket.all[0]!;
    ws.open();
    return { ...s, ws };
  }

  test("connects with the dots.<token> subprotocol and records the hello", () => {
    const { client, ws } = connected();
    expect(ws.protocols).toEqual(["dots.tok"]);
    expect(client.connection()).toBe("open");
    ws.send({ type: "hello", version: "1.2.3", dots: "/bin/dots" });
    expect(client.serverVersion()).toBe("1.2.3");
  });

  test("invalidate refetches queries in use, and only those", async () => {
    const { net, client, ws } = connected();
    const q = createRoot((dispose) => ({ q: client.query(STATUS), dispose }));
    await createRoot(async (d2) => {
      client.query(["todo"]);
      await settle();
      d2(); // todo is no longer in use
    });
    await settle();
    expect(net.calls).toHaveLength(2);

    ws.send({ type: "invalidate", keys: "all" });
    await settle();
    expect(net.calls).toHaveLength(3);
    expect(net.calls[2]!.body.argv).toEqual(STATUS);
    q.dispose();
  });

  test("invalidate by key leaves other keys alone; an unused entry refetches when next used", async () => {
    const { net, client, ws } = connected();
    const owner = createRoot((dispose) => ({ s: client.query(STATUS), t: client.query(["todo"]), dispose }));
    await settle();
    ws.send({ type: "invalidate", keys: [["todo"].join("\u0000")] });
    await settle();
    expect(net.calls.map((c) => c.body.argv[0])).toEqual(["status", "todo", "todo"]);
    owner.dispose();

    ws.send({ type: "invalidate", keys: "all" });
    await settle();
    expect(net.calls).toHaveLength(3); // nobody uses them
    createRoot((dispose) => {
      client.query(STATUS);
      dispose();
    });
    await settle();
    expect(net.calls).toHaveLength(4); // dirty, so used again means refetch
  });

  test("reconnect refetches every in-use query; the banner state follows the socket", async () => {
    const { net, client, ws } = connected();
    const owner = createRoot((dispose) => ({ q: client.query(STATUS), dispose }));
    await settle();
    expect(net.calls).toHaveLength(1);

    ws.drop();
    expect(client.connection()).toBe("closed");
    expect(owner.q()).toBeDefined(); // data stays
    expect(net.timers).toHaveLength(1);
    expect(net.timers[0]!.ms).toBe(100);
    net.fire(); // reconnect attempt 1
    const ws2 = FakeSocket.all[1]!;
    ws2.drop(); // still down
    expect(net.timers[0]!.ms).toBe(200); // backoff grows
    net.fire();
    const ws3 = FakeSocket.all[2]!;
    ws3.open();
    expect(client.connection()).toBe("open");
    await settle();
    expect(net.calls).toHaveLength(2);
    owner.dispose();
  });

  test("stop closes the socket and does not reconnect", () => {
    const { net, client, ws } = connected();
    client.stop();
    expect(ws.closed).toBe(true);
    ws.drop();
    expect(net.timers).toHaveLength(0);
  });

  test("event phase messages are ignored", async () => {
    const { client, ws } = connected();
    ws.send({ type: "run", runId: "r", phase: "event", event: { x: 1 } });
    expect(client.lastRun()).toBeUndefined();
  });
});

describe("run", () => {
  const finishedReport: Report = report("dots/todo@1", {}, { ok: false, errors: [{ message: "todo 9 not found" }] });

  test("resolves with the finished message and fills the command bar", async () => {
    const { net, client } = setup((c) => ({ body: c.path === "/api/run" ? { runId: "r1" } : {} }));
    client.start();
    const ws = FakeSocket.all[0]!;
    ws.open();
    const p = client.run(["todo", "done", "9", "a b"]);
    await settle();
    expect(net.calls[0]!.path).toBe("/api/run");
    expect(net.calls[0]!.body).toEqual({ argv: ["todo", "done", "9", "a b"] });
    expect(client.lastRun()).toMatchObject({ runId: "r1", commandLine: 'dots todo done 9 "a b"', running: true });
    ws.send({ type: "run", runId: "r1", phase: "finished", exit: 1, report: finishedReport });
    const done = await p;
    expect(done.exit).toBe(1);
    expect(done.report).toEqual(finishedReport);
    expect(client.lastRun()).toMatchObject({ running: false, exit: 1, headline: "todo 9 not found" });
  });

  test("a finished message that beats the POST answer is not lost", async () => {
    let ws: FakeSocket | undefined;
    const { client } = setup((c) => {
      ws!.send({ type: "run", runId: "r2", phase: "started", argv: ["apply"] });
      ws!.send({ type: "run", runId: "r2", phase: "finished", exit: 0, report: report("dots/apply@1", {}) });
      return { body: { runId: "r2" } };
    });
    client.start();
    ws = FakeSocket.all[0]!;
    ws.open();
    const done = await client.run(["apply"]);
    expect(done.exit).toBe(0);
    expect(client.lastRun()).toMatchObject({ commandLine: "dots apply", running: false, headline: "Done" });
  });

  test("busy rejects with code busy and says an action is running", async () => {
    const { client } = setup(() => ({ status: 409, body: { code: "busy", runId: "other" } }));
    const err = await client.run(["apply"]).catch((e) => e);
    expect(err).toBeInstanceOf(ApiFailure);
    expect(err.code).toBe("busy");
    expect(err.status).toBe(409);
    expect(err.runId).toBe("other");
    expect(client.notice()).toBe("An action is already running.");
    expect(client.lastRun()).toBeUndefined();
  });

  test("a lost connection rejects a quick run that is waiting (an events run keeps waiting: see runs-client.test.ts)", async () => {
    const { client } = setup(() => ({ body: { runId: "r3" } }));
    client.start();
    const ws = FakeSocket.all[0]!;
    ws.open();
    const p = client.run(["todo", "done", "3"]).catch((e) => e);
    await settle();
    ws.drop();
    expect((await p).code).toBe("unreachable");
    expect(client.lastRun()!.running).toBe(false);
  });

  test("headlineOf: first error, else Done or Failed", () => {
    expect(headlineOf(report("x", {}))).toBe("Done");
    expect(headlineOf(report("x", {}, { ok: false }))).toBe("Failed");
    expect(headlineOf(finishedReport)).toBe("todo 9 not found");
  });
});

describe("openEditor", () => {
  test("external posts the target and the notice names the path; here navigates", async () => {
    const { net, client } = setup(() => ({ body: { path: "/r/package.toml", created: false } }));
    await client.openEditor("ghostty:config/macos", "external");
    expect(net.calls[0]!.path).toBe("/api/edit/open");
    expect(net.calls[0]!.body).toEqual({ target: "ghostty:config/macos" });
    expect(client.notice()).toBe("Opened /r/package.toml in the editor");
    client.dismissNotice();
    expect(client.notice()).toBeUndefined();
    const to: string[] = [];
    client.setNavigate((t) => to.push(t));
    await client.openEditor("ghostty:config/macos", "here");
    expect(to).toEqual(["/edit/ghostty:config/macos"]);
    expect(net.calls.length).toBe(1);
  });

  test("a failure shows the server's message in the notice instead of rejecting", async () => {
    const { client } = setup(() => ({ status: 502, body: { code: "editor-failed", message: "The editor `code` could not be started" } }));
    await client.openEditor("machine", "external");
    expect(client.notice()).toBe("The editor `code` could not be started");
  });

  test("an unreachable server rejects with code unreachable", async () => {
    const net = fakeNetwork(() => ({ body: {} }));
    const client = createClient({
      ...net.deps,
      fetch: async () => {
        throw new TypeError("connection refused");
      },
    });
    expect((await client.run(["apply"]).catch((e) => e)).code).toBe("unreachable");
    await client.openEditor("machine", "external");
    expect(client.notice()).toContain("not reachable");
  });
});
