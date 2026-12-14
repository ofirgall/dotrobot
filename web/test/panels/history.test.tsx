import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { attention, lastRunFailures } from "../../app/panels/history/attention.ts";
import { summaries } from "../../app/panels/history/model.ts";
import { button, click, env, install, mount, report, uninstall } from "./env.tsx";

const entry = (run: string, i: number, exit: number | null, extra: Record<string, unknown> = {}) => ({
  kind: "journal", run, ts: `2026-12-14T10:0${i}:00Z`, machine: "m", op: "install", pkg: `pkg${i}`, provider: "brew",
  from: i === 0 ? "1.0" : null, to: "2.0", exit, rev: null, root: null, author: null, commit: null, subject: null, ...extra,
});
const RUN = "r-1a2b3c4d";
const ENTRIES = [0, 1, 2, 3, 4].map((i) => entry(RUN, i, i === 1 || i === 3 ? 1 : 0)).concat([entry("r-0000aaaa", 0, 0)]);
const LOG = {
  host: null, package: null, since: null, entries: ENTRIES,
  runs: [
    { run: RUN, ts: "2026-12-14T10:00:00Z", command: "apply", changes: 5, failures: 2, machine: "m", rev: null },
    { run: "r-0000aaaa", ts: "2026-12-13T10:00:00Z", command: null, changes: 1, failures: 0, machine: "m", rev: null },
  ],
};
const log = report("dots/log@1", LOG);
const statusAll = report("dots/status@1", { view: "all", attention: 0, items: [], counts: {} });

describe("history model", () => {
  test("failures of the newest run", () => {
    expect(lastRunFailures(LOG as any)).toBe(2);
    expect(lastRunFailures({ ...LOG, entries: [] } as any)).toBe(0);
    expect(attention({} as any)).toBe(0); // no owner, no server: does not throw
  });
  test("summaries are derived from entries when runs is absent", () => {
    const s = summaries({ ...LOG, runs: [] } as any);
    expect(s.map((r) => [r.id, r.changes, r.failures])).toEqual([[RUN, 5, 2], ["r-0000aaaa", 1, 0]]);
  });
});

describe("history panel", () => {
  beforeAll(install);
  afterAll(uninstall);
  beforeEach(() => {
    env.reset();
    env.reports.set("status --all", statusAll);
    env.reports.set("log", log);
  });

  test("list rows show counts; the nav badge counts the newest run's failures", async () => {
    const { root, dispose } = await mount("/history");
    expect(root.querySelector("h1")!.textContent).toBe("History");
    const rows = [...root.querySelectorAll('[role="option"]')];
    expect(rows).toHaveLength(2);
    expect(rows[0]!.textContent).toContain("apply");
    expect(rows[0]!.textContent).toContain("5 changes");
    expect(rows[0]!.textContent).toContain("2 failed");
    expect(rows[1]!.textContent).not.toContain("failed");
    const nav = [...root.querySelectorAll("nav a")].find((a) => a.textContent!.includes("History"))!;
    expect(nav.querySelector(".badge")!.textContent).toBe("2");
    dispose();
  });

  test("run page lists failed changes first", async () => {
    const { root, dispose } = await mount(`/history/${RUN}`);
    const d = root.querySelector(".details")!;
    const items = [...d.querySelectorAll("li.change")];
    expect(items).toHaveLength(5);
    expect(items.slice(0, 2).map((i) => i.textContent)).toEqual([expect.stringContaining("failed"), expect.stringContaining("failed")]);
    expect(items.slice(0, 2).map((i) => i.textContent).join()).toContain("pkg1");
    expect(items[2]!.textContent).not.toContain("failed");
    expect(items[2]!.textContent).toContain("1.0 → 2.0");
    dispose();
  });

  test("undo asks (No default), cancel runs nothing, confirm sends restore <run>", async () => {
    const { root, dispose } = await mount(`/history/${RUN}`);
    await click(button(root, "Undo this run"));
    const dlg = root.querySelector('[role="alertdialog"]')!;
    expect(dlg.textContent).toContain(`Undo run ${RUN}? It made 5 changes`);
    expect(document.activeElement!.textContent).toBe("No");
    await click(button(dlg, "No"));
    expect(root.querySelector('[role="alertdialog"]')).toBeNull();
    expect(env.runs).toEqual([]);
    await click(button(root, "Undo this run"));
    await click(button(root.querySelector('[role="alertdialog"]')!, "Undo"));
    expect(env.runs).toEqual([["restore", RUN]]);
    dispose();
  });

  test("undo is disabled for ids the run API would refuse", async () => {
    env.reports.set("log", report("dots/log@1", { ...LOG, entries: [entry("weird id", 0, 0)], runs: [{ run: "weird id", ts: "2026-12-14T10:00:00Z", command: "apply", changes: 1, failures: 0, machine: "m", rev: null }] }));
    const { root, dispose } = await mount("/history/weird%20id");
    expect(button(root, "Undo this run")!.disabled).toBe(true);
    dispose();
  });
});
