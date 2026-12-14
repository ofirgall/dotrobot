// web-runs group 2: the events executor, routing, batching, the event log, attach, stop and shutdown.
// Everything runs through fake `dots` scripts (test/helpers.ts) that replay recorded NDJSON.
import { afterEach, describe, expect, test } from "bun:test";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ServerMsg } from "../app/lib/wire.ts";
import type { EventsReport } from "../app/lib/types.gen.ts";
import { type Executor, Runs } from "../server/runs.ts";
import { connect, sleep, start, type Started, until } from "./helpers.ts";

const FIX = join(import.meta.dir, "fixtures", "events");
const fixture = (name: string) => join(FIX, `${name}.ndjson`);
const lines = (name: string): any[] =>
  readFileSync(fixture(name), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));

/** What the page receives for a fixture: `output` lines lose `t_ms` inside an `output-batch`. */
const expected = (name: string) =>
  lines(name).slice(0, -1).map((e) => {
    if (e.event !== "output") return e;
    const { t_ms: _t, ...rest } = e;
    return rest;
  });

let s: Started;
afterEach(() => s.stop());

type Msgs = any[];
const runMsgs = (m: Msgs) => m.filter((x) => x.type === "run");
const finished = (m: Msgs) => m.find((x) => x.phase === "finished");
/** Events of a run with `output-batch` expanded back into `output` events. */
function flatten(m: Msgs): any[] {
  return runMsgs(m)
    .filter((x) => x.phase === "event")
    .flatMap((x) =>
      x.event.event === "output-batch" ? x.event.lines.map((l: any) => ({ event: "output", ...l })) : [x.event],
    );
}

async function runFixture(name: string, o: Parameters<Started["fx"]["events"]>[1] = {}, argv = ["apply", "--yes"]) {
  s = await start();
  s.fx.events(fixture(name), o);
  const c = await connect(s.port);
  const { runId } = await (await s.post("/api/run", { argv })).json();
  await until(() => finished(c.messages) !== undefined, 10_000);
  return { ...c, runId };
}

describe("events executor", () => {
  for (const name of [
    "apply-dry-run",
    "apply-success",
    "apply-failed",
    "apply-sudo-not-requested",
    "apply-sudo-cached",
    "apply-sudo-askpass",
    "apply-sudo-declined",
  ]) {
    test(`replays ${name}: same events in order, result becomes finished`, async () => {
      const { messages, ws } = await runFixture(name);
      const fx = lines(name);
      const result = fx.at(-1);
      expect(result.event).toBe("result");
      expect(flatten(messages)).toEqual(expected(name));
      const f = finished(messages);
      expect(f.exit).toBe(result.exit);
      expect(f.report).toEqual(result.report);
      // The result line is not forwarded as an event.
      expect(flatten(messages).some((e) => e.event === "result")).toBe(false);
      ws.close();
    });
  }

  test("the interrupted fixture finishes with the real exit code (130)", async () => {
    const { messages, ws } = await runFixture("apply-interrupted");
    expect(finished(messages).exit).toBe(130);
    ws.close();
  });

  test("a failed fixture keeps the failing exit code", async () => {
    const { messages, ws } = await runFixture("apply-failed");
    expect(finished(messages).exit).toBe(1);
    expect(finished(messages).report.errors[0].code).toBe("action-failed");
    ws.close();
  });

  test("events fixtures conform to the generated EventsReport type at the top level", () => {
    for (const e of lines("apply-success") as EventsReport[]) expect(typeof e.event).toBe("string");
  });

  test("spawns <dots> <argv> --events --color never <base>, no --json", async () => {
    const { ws } = await runFixture("apply-success", {}, ["apply", "alpha", "--yes", "--with-sudo"]);
    expect(s.fx.calls()).toEqual([`apply alpha --yes --with-sudo --events --color never --home ${s.fx.home} --offline`]);
    ws.close();
  });

  test("lines split across stdout chunks are reassembled", async () => {
    const { messages, ws } = await runFixture("apply-success", { split: true });
    expect(flatten(messages)).toEqual(expected("apply-success"));
    expect(finished(messages).exit).toBe(0);
    ws.close();
  });

  test("an unparseable line is kept as raw output", async () => {
    s = await start();
    const f = join(s.fx.dir, "raw.ndjson");
    writeFileSync(f, ['not json', '{"event":"started","t_ms":1}', '[1,2]', '{"event":"result","exit":0,"report":{"schema":"x","ok":true,"data":{},"warnings":[],"errors":[]}}', ''].join("\n"));
    s.fx.events(f);
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["apply", "--yes"] });
    await until(() => finished(messages));
    expect(flatten(messages)).toEqual([
      { event: "output", step: "raw", line: "not json" },
      { event: "started", t_ms: 1 },
      { event: "output", step: "raw", line: "[1,2]" },
    ]);
    ws.close();
  });

  test("no result line: finished with the real exit and one events-truncated error", async () => {
    s = await start();
    const f = join(s.fx.dir, "cut.ndjson");
    writeFileSync(f, lines("apply-success").slice(0, 3).map((l) => JSON.stringify(l)).join("\n") + "\n");
    s.fx.events(f, { exit: 7 });
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["apply", "--yes"] });
    await until(() => finished(messages));
    const fin = finished(messages);
    expect(fin.exit).toBe(7);
    expect(fin.report.ok).toBe(false);
    expect(fin.report.errors.map((e: any) => e.code)).toEqual(["events-truncated"]);
    expect(flatten(messages).map((e) => e.event)).toEqual(["started", "planned", "batch-started"]);
    ws.close();
  });
});

describe("routing", () => {
  test("todo done still runs through the stub with --json", async () => {
    s = await start();
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["todo", "done", "x"] });
    await until(() => finished(messages));
    expect(s.fx.calls()).toEqual([`todo done x --json --no-input --color never --home ${s.fx.home} --offline`]);
    ws.close();
  });

  for (const argv of [["apply", "--yes"], ["upgrade", "--all"], ["restore", "r-abc123"], ["todo", "check"]]) {
    test(`${argv.join(" ")} goes through --events`, async () => {
      s = await start();
      s.fx.events(fixture("apply-success"));
      const { ws, messages } = await connect(s.port);
      await s.post("/api/run", { argv });
      await until(() => finished(messages));
      expect(s.fx.calls()).toEqual([`${argv.join(" ")} --events --color never --home ${s.fx.home} --offline`]);
      ws.close();
    });
  }

  test("the files panel argv (apply <pkg> --files-only --yes) still works, via events", async () => {
    s = await start();
    s.fx.events(fixture("apply-success"));
    const r = await s.post("/api/run", { argv: ["apply", "git", "--files-only", "--yes"] });
    expect(r.status).toBe(200);
    await until(() => s.fx.calls().length === 1);
    expect(s.fx.calls()[0]).toContain("--files-only --yes --events");
  });
});

describe("output batching", () => {
  test("5,000 lines within 100 ms arrive in at most 3 frames, in order", async () => {
    s = await start();
    const f = join(s.fx.dir, "big.ndjson");
    const out = ['{"event":"started","t_ms":0}'];
    for (let i = 0; i < 5000; i++) out.push(JSON.stringify({ event: "output", t_ms: i, step: "batch:0", line: `line ${i}` }));
    out.push('{"event":"result","exit":0,"report":{"schema":"x","ok":true,"data":{},"warnings":[],"errors":[]}}');
    writeFileSync(f, out.join("\n") + "\n");
    s.fx.events(f);
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["apply", "--yes"] });
    await until(() => finished(messages), 10_000);
    const batches = runMsgs(messages).filter((m) => m.phase === "event" && m.event.event === "output-batch");
    expect(batches.length).toBeGreaterThan(0);
    expect(batches.length).toBeLessThanOrEqual(3);
    const got = batches.flatMap((b) => b.event.lines.map((l: any) => l.line));
    expect(got).toEqual(Array.from({ length: 5000 }, (_, i) => `line ${i}`));
    ws.close();
  });

  test("other events flush pending output first, so order is kept", async () => {
    const { messages, ws } = await runFixture("apply-success");
    const order = flatten(messages).map((e) => e.event);
    expect(order.indexOf("batch-finished")).toBeGreaterThan(order.lastIndexOf("output") - 1);
    expect(flatten(messages)).toEqual(expected("apply-success"));
    ws.close();
  });
});

describe("allowlists (2.4)", () => {
  const run = async (argv: string[]) => {
    s = await start();
    s.fx.events(fixture("apply-success"));
    return s.post("/api/run", { argv });
  };
  test("apply and upgrade patterns are accepted", async () => {
    for (const argv of [
      ["apply", "--yes"],
      ["apply", "a", "b", "--yes", "--with-sudo"],
      ["upgrade", "--all"],
      ["upgrade", "--all", "--with-sudo"],
      ["upgrade", "a", "b"],
    ]) {
      const r = await run(argv);
      expect(r.status, argv.join(" ")).toBe(200);
      await until(() => s.fx.calls().length > 0);
      await s.stop();
    }
  });
  test("--sudo-only, unknown flags, apply without --yes, and names with --all are refused", async () => {
    for (const argv of [
      ["apply", "--yes", "--sudo-only"],
      ["apply", "--sudo-only"],
      ["upgrade", "--sudo-only"],
      ["upgrade", "--all", "--sudo-only"],
      ["apply", "--yes", "--bogus"],
      ["apply", "--dry-run", "--yes"],
      ["apply"],
      ["upgrade"],
      ["upgrade", "a", "--all"],
      ["upgrade", "--all", "--yes"],
      ["upgrade", "--all", "--bogus"],
      ["restore", "r-ab", "--yes"],
    ]) {
      const r = await run(argv);
      expect(r.status, argv.join(" ")).toBe(400);
      expect(await r.json()).toMatchObject({ code: "command-not-allowed" });
      await s.stop();
    }
  });
});

describe("event log, attach and run endpoints", () => {
  test("a client attaching mid-run gets every earlier message in order, then live ones", async () => {
    s = await start();
    s.fx.events(fixture("apply-success"), { delay: 0.15 });
    const first = await connect(s.port);
    const { runId } = await (await s.post("/api/run", { argv: ["apply", "--yes"] })).json();
    await until(() => flatten(first.messages).length >= 4);
    const late = await connect(s.port);
    await until(() => late.messages.length > 0); // hello
    const before = runMsgs(first.messages).length;
    late.ws.send(JSON.stringify({ type: "attach", runId }));
    await until(() => finished(late.messages) !== undefined, 10_000);
    await until(() => finished(first.messages) !== undefined);
    const a = runMsgs(first.messages);
    const b = runMsgs(late.messages);
    expect(b[0].phase).toBe("started");
    // The late client has exactly the same run messages as the one that was there all along.
    expect(b).toEqual(a);
    expect(before).toBeLessThan(a.length);
    first.ws.close();
    late.ws.close();
  });

  test("attaching to a finished run replays it whole; an unknown run id sends nothing", async () => {
    const { runId, ws, messages } = await runFixture("apply-success");
    const c = await connect(s.port);
    c.ws.send(JSON.stringify({ type: "attach", runId: "nope" }));
    c.ws.send(JSON.stringify({ type: "attach", runId }));
    c.ws.send("not json");
    await until(() => finished(c.messages) !== undefined);
    expect(runMsgs(c.messages)).toEqual(runMsgs(messages));
    expect(runMsgs(c.messages).every((m) => m.runId === runId)).toBe(true);
    ws.close();
    c.ws.close();
  });

  test("GET /api/runs/active and /api/runs/<id>", async () => {
    s = await start();
    expect(await (await s.get("/api/runs/active", { authorization: `Bearer ${"a".repeat(64)}` })).json()).toBeNull();
    s.fx.events(fixture("apply-success"), { delay: 0.2 });
    const auth = { authorization: `Bearer ${"a".repeat(64)}` };
    const { runId } = await (await s.post("/api/run", { argv: ["apply", "--yes"] })).json();
    const act = await (await s.get("/api/runs/active", auth)).json();
    expect(act).toMatchObject({ runId, argv: ["apply", "--yes"] });
    expect(typeof act.startedAt).toBe("number");
    expect(await (await s.get(`/api/runs/${runId}`, auth)).json()).toMatchObject({ runId, phase: "running" });
    for (let i = 0; i < 100; i++) {
      const sum = await (await s.get(`/api/runs/${runId}`, auth)).json();
      if (sum.phase === "finished") {
        expect(sum.exit).toBe(0);
        break;
      }
      await sleep(100);
    }
    expect(await (await s.get("/api/runs/active", auth)).json()).toBeNull();
    const missing = await s.get("/api/runs/nope", auth);
    expect(missing.status).toBe(404);
    expect(await missing.json()).toMatchObject({ code: "run-not-found" });
    // Token-protected, like the rest of /api.
    expect((await s.get(`/api/runs/${runId}`)).status).toBe(401);
    expect((await s.get("/api/runs/active")).status).toBe(401);
    expect((await s.post("/api/runs/active", {})).status).toBe(405);
  });
});

describe("Runs log limits", () => {
  const fakeExec = (n: number, steps = ["batch:0"]): Executor => async (_a, emit) => {
    for (let i = 0; i < n; i++) emit({ event: "output-batch", lines: steps.map((step) => ({ step, line: `l${i}` })) });
    return { exit: 0, report: { schema: "x", ok: true, data: null, warnings: [], errors: [] } };
  };
  const make = (exec: Executor, opts = {}) => {
    const sent: ServerMsg[] = [];
    const runs = new Runs(exec, (m) => sent.push(m), () => {}, opts);
    return { runs, sent };
  };

  test("output per step is capped, oldest dropped, with a truncated marker in the replay", async () => {
    const { runs } = make(fakeExec(30, ["a", "b"]), { stepCap: 10 });
    const r = runs.start(["apply"]) as { runId: string };
    await sleep(20);
    const got: ServerMsg[] = [];
    expect(runs.replay(r.runId, (m) => got.push(m))).toBe(true);
    const evs = got.filter((m) => m.type === "run" && m.phase === "event").map((m: any) => m.event);
    const markers = evs.filter((e) => e.event === "output-truncated");
    expect(markers).toEqual([
      { event: "output-truncated", step: "a", dropped: 20 },
      { event: "output-truncated", step: "b", dropped: 20 },
    ]);
    const kept = evs.filter((e) => e.event === "output-batch").flatMap((e) => e.lines);
    expect(kept.filter((l) => l.step === "a").map((l) => l.line)).toEqual(Array.from({ length: 10 }, (_, i) => `l${i + 20}`));
    expect(got[0]).toMatchObject({ phase: "started" });
    expect(got.at(-1)).toMatchObject({ phase: "finished" });
    // Markers come before the retained lines of their step.
    expect(evs.indexOf(markers[0])).toBeLessThan(evs.findIndex((e) => e.event === "output-batch"));
  });

  test("only the last 10 runs are kept", async () => {
    const { runs } = make(fakeExec(0), { keep: 10 });
    const ids: string[] = [];
    for (let i = 0; i < 13; i++) {
      ids.push((runs.start(["apply"]) as { runId: string }).runId);
      await sleep(5);
    }
    expect(ids.slice(0, 3).map((id) => runs.summary(id))).toEqual([null, null, null]);
    expect(ids.slice(3).every((id) => runs.summary(id)?.phase === "finished")).toBe(true);
    expect(runs.replay(ids[0]!, () => {})).toBe(false);
  });

  test("stop: SIGINT first, no-ops until termAfterMs, then a second SIGINT, then SIGTERM", async () => {
    const sigs: string[] = [];
    let release!: () => void;
    const exec: Executor = (_a, _e, ctl) => {
      ctl!.setKill((sig) => sigs.push(sig));
      return new Promise((res) => (release = () => res({ exit: 130, report: { schema: "x", ok: false, data: null, warnings: [], errors: [] } })));
    };
    const { runs } = make(exec, { termAfterMs: 60 });
    const { runId } = runs.start(["apply"]) as { runId: string };
    expect(runs.stop(runId)).toEqual({ signal: "SIGINT" });
    expect(runs.stop(runId)).toEqual({ signal: null });
    await sleep(80);
    expect(runs.stop(runId)).toEqual({ signal: "SIGINT" });
    expect(runs.stop(runId)).toEqual({ signal: null });
    await sleep(80);
    expect(runs.stop(runId)).toEqual({ signal: "SIGTERM" });
    expect(sigs).toEqual(["SIGINT", "SIGINT", "SIGTERM"]);
    release();
    await sleep(10);
    expect(runs.stop(runId)).toBe("finished");
    expect(runs.stop("nope")).toBe("unknown");
  });

  test("a stub run cannot be stopped", async () => {
    const { runs } = make(async () => {
      await sleep(50);
      return { exit: 0, report: { schema: "x", ok: true, data: null, warnings: [], errors: [] } };
    });
    const { runId } = runs.start(["todo", "done", "x"]) as { runId: string };
    expect(runs.stop(runId)).toBe("not-stoppable");
  });
});

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

describe("stop and shutdown", () => {
  test("POST /api/run/<id>/stop: a fake dots trapping SIGINT exits 130 and finished has exit 130", async () => {
    s = await start();
    s.fx.events(fixture("apply-success"), { delay: 0.3 });
    const { ws, messages } = await connect(s.port);
    const { runId } = await (await s.post("/api/run", { argv: ["apply", "--yes"] })).json();
    await until(() => flatten(messages).length >= 2);
    const r = await s.post(`/api/run/${runId}/stop`, {});
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual({ runId, signal: "SIGINT" });
    await until(() => finished(messages) !== undefined, 10_000);
    expect(finished(messages).exit).toBe(130);
    expect(finished(messages).report.errors[0].code).toBe("interrupted");
    // Steps that happened before the stop were delivered; the rest never ran.
    expect(flatten(messages).length).toBeLessThan(lines("apply-success").length - 1);
    const again = await s.post(`/api/run/${runId}/stop`, {});
    expect(again.status).toBe(409);
    expect(await again.json()).toMatchObject({ code: "run-finished" });
    expect((await s.post("/api/run/nope/stop", {})).status).toBe(404);
    ws.close();
  });

  test("stopping the server kills the run's process group and leaves no child", async () => {
    s = await start({ runs: { killAfterMs: 500 } });
    s.fx.events(fixture("apply-success"), { delay: 0.5, child: true });
    const { ws, messages } = await connect(s.port);
    await s.post("/api/run", { argv: ["apply", "--yes"] });
    await until(() => flatten(messages).length >= 1);
    await until(() => s.fx.pids().child !== undefined);
    const { fake, child } = s.fx.pids();
    expect(alive(fake!) && alive(child!)).toBe(true);
    await s.server.stop();
    await until(() => !alive(fake!) && !alive(child!), 3000);
    ws.close();
    // `afterEach` stops (again) and cleans up.
    await s.server.stop().catch(() => {});
  });
});
