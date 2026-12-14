// web-runs 4.x in the app (happy-dom): header Apply/Upgrade, the active-run chip, the busy message, the tab title.
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, report, settle } from "../app-helpers.ts";
import type { ServerMsg } from "../../app/lib/wire.ts";
import { button, click, install, mount, uninstall } from "./env.tsx";

const net = {
  active: null as unknown,
  queries: [] as string[][],
  posts: [] as string[][],
  runStatus: 200,
  runBody: { runId: "run-h1" } as unknown,
};
const EMPTY: Record<string, unknown> = {
  status: { view: "all", attention: 0, items: [], counts: {} },
  todo: { actions: [] },
  log: { runs: [], entries: [] },
  doctor: { checks: [], summary: { errors: 0, passed: 0, warnings: 0 } },
};
const plan = report("dots/diff@1", {
  empty: false,
  steps: [{ action: "install", after: [], batch: 0, bootstrap: false, from: null, to: "1.0", interactive: false, name: "a", needs_root: false, package: "a", provider: "brew", sudo: null }],
  files: [], settings: [], services: [], shims: [], hooks: [], batches: [],
});
const outdated = report("dots/outdated@1", { outdated: 1, offline: false, refreshed: true, unknown: [], packages: [{ package: "a", provider: "brew", installed: "1.0", latest: "2.0", state: "outdated", wanted: "latest" }] });

beforeAll(async () => {
  await install();
});
afterAll(uninstall);
beforeEach(() => {
  net.active = null;
  net.queries = [];
  net.posts = [];
  net.runStatus = 200;
  net.runBody = { runId: "run-h1" };
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
    if (url === "/api/runs/active") return json(net.active);
    if (url === "/api/health") return json({ version: "t", dots: "d", editDefault: "here" });
    const body = JSON.parse(String(init.body));
    if (url === "/api/run") {
      net.posts.push(body.argv);
      return json(net.runBody, net.runStatus);
    }
    net.queries.push(body.argv);
    const argv = body.argv as string[];
    const r = argv[0] === "plan" ? plan : argv[0] === "outdated" ? outdated : report(`dots/${argv[0]}@1`, EMPTY[argv[0]!] ?? {});
    return json(answer(argv, r));
  }) as unknown as typeof fetch;
});
afterEach(async () => {
  // The client is a singleton: end a run a test left running.
  const { client } = await import("../../app/lib/api.ts");
  const last = client.lastRun();
  if (last?.running) ws().send(finished(last.runId, 0));
  document.body.innerHTML = "";
  document.title = "dots";
});

const ws = () => FakeSocket.all.at(-1)!;
const push = async (...msgs: ServerMsg[]) => {
  for (const m of msgs) ws().send(m);
  for (let i = 0; i < 3; i++) await settle();
};
const started = (runId: string, argv = ["apply", "--yes"]): ServerMsg => ({ type: "run", runId, phase: "started", argv });
const ev = (runId: string, event: unknown): ServerMsg => ({ type: "run", runId, phase: "event", event });
const finished = (runId: string, exit: number): ServerMsg => ({ type: "run", runId, phase: "finished", exit, report: report("dots/apply@1", {}, { ok: exit === 0 }) });

describe("header buttons", () => {
  test("Apply opens the plan for [plan]; Upgrade lists [outdated]; confirm starts the run", async () => {
    const { root, dispose } = await mount("/");
    await click(button(root, "Apply"));
    expect(net.queries.some((q) => q.join(" ") === "plan")).toBe(true);
    expect(root.querySelector('[role="alertdialog"]')!.textContent).toContain("Apply everything");
    await click(button(root, "No"));
    await click(button(root, "Upgrade"));
    expect(net.queries.some((q) => q.join(" ") === "outdated")).toBe(true);
    for (let i = 0; i < 4; i++) await settle();
    await click([...root.querySelectorAll<HTMLButtonElement>(".dialog-actions button")].find((b) => b.textContent === "Upgrade"));
    expect(net.posts).toEqual([["upgrade", "--all"]]);
    dispose();
  });
});

describe("active-run chip", () => {
  test("from GET /api/runs/active: command line, link, disabled buttons", async () => {
    net.active = { runId: "r-a", argv: ["apply", "--yes"], startedAt: 1 };
    const { root, dispose } = await mount("/");
    for (let i = 0; i < 4; i++) await settle();
    const chip = root.querySelector<HTMLAnchorElement>("a.run-chip")!;
    expect(chip.textContent).toContain("dots apply --yes");
    expect(chip.getAttribute("href")).toBe("/runs/r-a");
    expect(button(root, "Apply")!.disabled).toBe(true);
    expect(button(root, "Upgrade")!.disabled).toBe(true);
    dispose();
  });

  test("from run messages: appears on started, goes on finished; the title follows", async () => {
    const { root, dispose } = await mount("/");
    expect(root.querySelector("a.run-chip")).toBeNull();
    await push(started("r-m"), ev("r-m", { event: "plan", packages: ["a", "b"], sudo: 0 }));
    expect(root.querySelector("a.run-chip")!.getAttribute("href")).toBe("/runs/r-m");
    expect(document.title).toMatch(/^▶ \d+\/\d+ apply — dots$/);
    await push(finished("r-m", 0));
    expect(root.querySelector("a.run-chip")).toBeNull();
    expect(document.title).toBe("✓ apply — dots");
    expect(button(root, "Apply")!.disabled).toBe(false);
    await push(started("r-m2")); await push(finished("r-m2", 1));
    expect(document.title).toBe("✗ apply — dots");
    await push(started("r-m3")); await push(finished("r-m3", 130));
    expect(document.title).toBe("■ apply — dots");
    // navigating away restores the title
    const { client } = await import("../../app/lib/api.ts");
    root.querySelector<HTMLAnchorElement>("nav a[href='/packages']")!.click();
    for (let i = 0; i < 4; i++) await settle();
    expect(document.title).toBe("dots");
    void client;
    dispose();
  });

  test("a refused second action says a run is active and links to it", async () => {
    const { root, dispose } = await mount("/");
    net.runStatus = 409;
    net.runBody = { code: "busy", runId: "r-busy" };
    await click(button(root, "Apply"));
    for (let i = 0; i < 4; i++) await settle();
    await click([...root.querySelectorAll<HTMLButtonElement>(".dialog-actions button")].find((b) => b.textContent === "Apply"));
    const dlg = root.querySelector('[role="dialog"]')!;
    expect(dlg.textContent).toContain("A run is active");
    expect(dlg.querySelector("a")!.getAttribute("href")).toBe("/runs/r-busy");
    dispose();
  });
});
