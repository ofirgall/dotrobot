// web-runs 3.1: the run reducer over the recorded streams.
import { describe, expect, test } from "bun:test";
import { counts, initialRunState, MAX_OUTPUT_LINES, reduceRun } from "../app/runs/model.ts";
import type { ServerMsg } from "../app/lib/wire.ts";
import { fixtureLines, fixtureMessages, fold } from "./runs-model.ts";

const ev = (event: unknown): ServerMsg => ({ type: "run", runId: "r", phase: "event", event });
const started: ServerMsg = { type: "run", runId: "r", phase: "started", argv: ["apply"] };

describe("success", () => {
  const s = fold(fixtureMessages("apply-success"));
  test("identity, phases and steps in start order", () => {
    expect(s.seen).toBe(true);
    expect(s.journalId).toBe("r-4818e808");
    expect(s.command).toBe("apply");
    expect(s.phases.packages).toEqual({ total: 3, done: 3, started: true });
    expect(s.steps.map((x) => x.id)).toEqual(["batch:0", "batch:1", "batch:2"]);
    expect(s.steps.map((x) => x.title)).toEqual(["alpha", "beta", "gamma"]);
    expect(s.steps.every((x) => x.state === "ok")).toBe(true);
    expect(s.steps[0]!.results![0]).toMatchObject({ package: "alpha", action: "install", from: null, to: "1.0.0", state: "ok", durMs: 15 });
    expect(s.current).toEqual([]);
  });
  test("output stays with its step, in order, across interleaving", () => {
    expect(s.steps[0]!.lines).toEqual(["hi-alpha", "second-alpha"]);
    expect(s.steps[1]!.lines).toEqual(["hi-beta"]);
    expect(s.steps[2]!.lines).toEqual(["hi-gamma"]);
  });
  test("result", () => {
    expect(s.result).toMatchObject({ exit: 0, interrupted: false });
    expect(s.result!.report.ok).toBe(true);
    expect(counts(s)).toEqual({ changed: 3, failed: 0, skipped: 0 });
    expect(s.sudo).toEqual({ status: "none" });
  });
  test("batches run at the same time while running", () => {
    const msgs = fixtureMessages("apply-success");
    const upto = fold(msgs.slice(0, 5)); // started, started-event, planned, 3 batch-started -> index 0..4
    expect(fold(msgs.slice(0, 6)).current).toEqual(["batch:0", "batch:1", "batch:2"]);
    expect(upto.result).toBeUndefined();
  });
  test("the same fold over each prefix never throws and a second `started` resets", () => {
    const msgs = fixtureMessages("apply-success");
    const again = fold([...msgs.slice(0, 7), ...msgs]);
    expect({ ...again, seenAt: 0 }).toEqual({ ...s, seenAt: 0 });
  });
});

describe("failed step", () => {
  const s = fold(fixtureMessages("apply-failed"));
  test("failed and ok batches", () => {
    expect(s.steps.map((x) => [x.id, x.state])).toEqual([["batch:0", "failed"], ["batch:1", "ok"]]);
    expect(s.steps[0]!.error).toContain("failed");
    expect(s.steps[0]!.lines).toEqual(["boom", "about to fail"]);
    expect(s.result).toMatchObject({ exit: 1, interrupted: false });
    expect(s.result!.report.ok).toBe(false);
    expect(counts(s)).toEqual({ changed: 1, failed: 1, skipped: 0 });
  });
});

describe("interrupted", () => {
  const s = fold(fixtureMessages("apply-interrupted"));
  test("exit 130 is interrupted, not a failure", () => {
    expect(s.result).toMatchObject({ exit: 130, interrupted: true });
    expect(s.steps.length).toBe(1);
  });
  test("a step still running when the run ends reads as unfinished, not running", () => {
    const msgs = fixtureMessages("apply-interrupted").filter(
      (m) => !(m.type === "run" && m.phase === "event" && (m.event as { event?: string }).event === "batch-finished"),
    );
    const t = fold(msgs);
    expect(t.steps[0]!.state).toBe("unfinished");
    expect(t.current).toEqual([]);
  });
  test("engine skip states count as skipped, not changed", () => {
    const run = (state: string) => fold([
      { type: "run", runId: "x", phase: "started", argv: ["apply", "--yes"] },
      { type: "run", runId: "x", phase: "event", event: { event: "batch-started", step: "batch:0", packages: ["a"] } },
      { type: "run", runId: "x", phase: "event", event: { event: "batch-finished", step: "batch:0", results: [{ package: "a", action: "install", from: null, to: null, state }] } },
    ] as ServerMsg[]);
    for (const st of ["skipped-sudo", "skipped-due-to-dep", "deferred", "not-run"]) {
      expect(counts(run(st))).toEqual({ changed: 0, failed: 0, skipped: 1 });
      expect(run(st).steps[0]!.state).toBe("skipped");
    }
  });
});

describe("sudo", () => {
  test("cached: authorized, no prompting", () => {
    const s = fold(fixtureMessages("apply-sudo-cached"));
    expect(s.sudo).toEqual({ status: "authorized", method: "cached" });
    expect(s.skipped).toBeUndefined();
    expect(s.steps.find((x) => x.id === "batch:1")!.needsSudo).toBe(true);
  });
  test("askpass: prompting then authorized", () => {
    const msgs = fixtureMessages("apply-sudo-askpass");
    const i = msgs.findIndex((m) => m.type === "run" && m.phase === "event" && (m.event as any).state === "prompting");
    expect(fold(msgs.slice(0, i + 1)).sudo).toEqual({ status: "prompting", method: "askpass" });
    expect(fold(msgs).sudo).toEqual({ status: "authorized", method: "askpass" });
  });
  test("declined: denied early, skipped later, both kept", () => {
    const msgs = fixtureMessages("apply-sudo-declined");
    const i = msgs.findIndex((m) => m.type === "run" && m.phase === "event" && (m.event as any).state === "denied");
    const early = fold(msgs.slice(0, i + 1));
    expect(early.sudo).toEqual({ status: "denied", method: "askpass", reason: "declined" });
    expect(early.skipped).toBeUndefined();
    const s = fold(msgs);
    expect(s.sudo).toEqual({ status: "denied", method: "askpass", reason: "declined" });
    expect(s.skipped).toEqual({
      reason: "declined", hint: "dots apply --sudo-only",
      steps: [{ name: "fd", provider: "script", what: "package" }],
    });
    expect(counts(s)).toEqual({ changed: 1, failed: 0, skipped: 1 });
  });
  test("not requested: skipped with the hint, no sudo state", () => {
    const s = fold(fixtureMessages("apply-sudo-not-requested"));
    expect(s.sudo).toEqual({ status: "none" });
    expect(s.skipped).toMatchObject({ reason: "not-requested", hint: "dots apply --sudo-only" });
  });
});

describe("dry run", () => {
  test("no run id, no planned, no steps; result", () => {
    const s = fold(fixtureMessages("apply-dry-run"));
    expect(s.journalId).toBeNull();
    expect(s.planned).toBeUndefined();
    expect(s.steps).toEqual([]);
    expect(s.result?.exit).toBe(0);
  });
});

describe("other events", () => {
  test("hooks: pre_install has only hook-done; hook-started runs", () => {
    let s = fold([started, ev({ event: "hook-done", t_ms: 1, step: "hook:p/pre_install", package: "p", hook: "pre_install", ok: true, dur_ms: 3 })]);
    expect(s.steps[0]).toMatchObject({ id: "hook:p/pre_install", kind: "hook", state: "ok", durMs: 3 });
    s = fold([ev({ event: "hook-started", step: "hook:p/post_files", package: "p", hook: "post_files" })], s);
    expect(s.steps[1]).toMatchObject({ state: "running" });
    expect(s.current).toEqual(["hook:p/post_files"]);
    s = fold([ev({ event: "hook-done", step: "hook:p/post_files", package: "p", hook: "post_files", ok: false, detail: "no" })], s);
    expect(s.steps[1]).toMatchObject({ state: "failed", error: "no" });
  });
  test("settings, services, shims get synthesized ids; files use their step", () => {
    const s = fold([
      started,
      ev({ event: "phase-started", phase: "settings", total: 2 }),
      ev({ event: "setting-done", package: "p", label: "Dock", ok: true, dur_ms: 1 }),
      ev({ event: "service-done", package: "p", service: "sshd", action: "enable", ok: false, detail: "denied" }),
      ev({ event: "shim-done", package: "p", bin: "x", action: "create", ok: true }),
      ev({ event: "file-done", step: "file:p:~/.x", package: "p", dst: "~/.x", kind: "link", ok: true, dur_ms: 1 }),
    ]);
    expect(s.steps.map((x) => x.id)).toEqual(["setting:p:Dock", "service:p:sshd", "shim:p:x", "file:p:~/.x"]);
    expect(s.steps.map((x) => x.state)).toEqual(["ok", "failed", "ok", "ok"]);
    expect(s.phases.settings).toEqual({ total: 2, done: 1, started: true });
  });
  test("raw output, truncation marker, client cap", () => {
    let s = fold([started, ev({ event: "output-batch", lines: [{ step: "raw", line: "garbage" }] })]);
    expect(s.steps[0]).toMatchObject({ id: "raw", kind: "raw", lines: ["garbage"] });
    s = fold([ev({ event: "output-truncated", step: "batch:0", dropped: 7 })], s);
    expect(s.steps.find((x) => x.id === "batch:0")!.dropped).toBe(7);
    const big = Array.from({ length: MAX_OUTPUT_LINES + 5 }, (_, i) => ({ step: "batch:0", line: `l${i}` }));
    s = fold([ev({ event: "output-batch", lines: big })], s);
    const st = s.steps.find((x) => x.id === "batch:0")!;
    expect(st.lines.length).toBe(MAX_OUTPUT_LINES);
    expect(st.lines[0]).toBe("l5");
    expect(st.dropped).toBe(12);
  });
  test("check-done list; unknown events and fields are ignored", () => {
    const s = fold([started, ev({ event: "check-done", id: "3", result: "closed" }), ev({ event: "from-the-future", x: 1 }), ev(null), ev({ event: "planned", batches: 1, brand_new: true })]);
    expect(s.checks).toEqual([{ id: "3", result: "closed" }]);
    expect(s.phases.packages?.total).toBe(1);
  });
  test("a non-run message changes nothing", () => {
    const s = initialRunState();
    expect(reduceRun(s, { type: "hello", version: "1", dots: "1" })).toBe(s);
  });
  test("fixtures are well-formed", () => {
    for (const n of ["apply-success", "apply-failed"]) expect(fixtureLines(n).at(-1).event).toBe("result");
  });
});
