// web-runs group 3 in the app (happy-dom): the plan dialog, the run view, sudo display, summary, reattach.
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, report, settle } from "../app-helpers.ts";
import { fixtureMessages } from "../runs-model.ts";
import type { ServerMsg } from "../../app/lib/wire.ts";
import { button, click, env, install, mount, uninstall } from "./env.tsx";

// ---- the fake server ------------------------------------------------------------------------

type Step = { name: string; sudo?: boolean };
const plan = (steps: Step[], files: string[] = []) =>
  report("dots/diff@1", {
    empty: steps.length + files.length === 0,
    steps: steps.map((s, i) => ({ action: "install", after: [], batch: i, bootstrap: false, from: null, to: "1.0", interactive: false, name: s.name, needs_root: !!s.sudo, package: s.name, provider: "brew", sudo: s.sudo ? "requires_sudo" : null })),
    files: files.map((f) => ({ kind: "link", dst: f, package: "p", detail: "", owned: true })),
    settings: [], services: [], shims: [], hooks: [], batches: [],
  });
const outdated = (names: string[]) =>
  report("dots/outdated@1", { outdated: names.length, offline: false, refreshed: true, unknown: [], packages: names.map((n) => ({ package: n, provider: "brew", installed: "1.0", latest: "2.0", state: "outdated", wanted: "latest" })) });

const net = {
  reports: new Map<string, ReturnType<typeof report>>(),
  /** When set, plan queries wait for it. */
  gate: undefined as Promise<void> | undefined,
  queries: [] as string[][],
  gets: [] as string[],
  posts: [] as { path: string; body: any }[],
  runMeta: new Map<string, unknown>(),
  runStatus: 200,
  runBody: undefined as unknown,
};
const sent: any[] = [];
const origSend = FakeSocket.prototype.send;

let n = 0;
const uid = () => `run-t${++n}`;

function fakeFetch() {
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const u = String(url);
    const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
    if (init.method === "GET") {
      net.gets.push(u);
      const id = decodeURIComponent(u.replace("/api/runs/", ""));
      if (u === "/api/runs/active") return json(null);
      if (net.runMeta.has(id)) return json(net.runMeta.get(id));
      return json({ code: "run-not-found" }, 404);
    }
    const body = JSON.parse(String(init.body));
    net.posts.push({ path: u, body });
    if (u === "/api/run") {
      if (net.runStatus !== 200) return json(net.runBody, net.runStatus);
      return json({ runId: (net.runBody as any)?.runId ?? uid() });
    }
    if (u.endsWith("/stop")) return json({ runId: "x", signal: "SIGINT" });
    const argv = body.argv as string[];
    net.queries.push(argv);
    if (net.gate && argv[0] === "plan") await net.gate;
    return json(answer(argv, net.reports.get(argv.join(" ")) ?? report(`dots/${argv[0]}@1`, {})));
  }) as unknown as typeof fetch;
}

beforeAll(async () => {
  await install();
  FakeSocket.prototype.send = function (this: FakeSocket, m: any) {
    if (typeof m === "string") sent.push(JSON.parse(m));
    else origSend.call(this, m);
  } as any;
});
afterAll(async () => {
  FakeSocket.prototype.send = origSend;
  await uninstall();
});
beforeEach(() => {
  fakeFetch();
  net.reports.clear();
  net.gate = undefined;
  net.queries = [];
  net.gets = [];
  net.posts = [];
  net.runMeta.clear();
  net.runStatus = 200;
  net.runBody = undefined;
  sent.length = 0;
});
afterEach(() => {
  document.body.innerHTML = "";
});

const ws = () => FakeSocket.all.at(-1)!;
const push = async (...msgs: ServerMsg[]) => {
  for (const m of msgs) ws().send(m);
  for (let i = 0; i < 3; i++) await settle();
};
const ev = (runId: string, event: unknown): ServerMsg => ({ type: "run", runId, phase: "event", event });
const text = (root: Element = document.body) => root.textContent!.replace(/\s+/g, " ");

// ---- plan dialog ----------------------------------------------------------------------------

async function openDialog(props: { kind: "apply" | "upgrade"; targets: string[]; startRun?: (argv: readonly string[]) => Promise<{ runId: string }> }) {
  const { createMemoryHistory, MemoryRouter, Route } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../../app/lib/token.ts");
  const { client } = await import("../../app/lib/api.ts");
  const { PlanDialog } = await import("../../app/runs/PlanDialog.tsx");
  initToken();
  client.stop();
  client.start();
  ws().open();
  const closed = { n: 0 };
  const root = document.createElement("div");
  document.body.append(root);
  const history = createMemoryHistory();
  history.set({ value: "/" });
  const dispose = render(
    () => (
      <MemoryRouter history={history}>
        <Route path="*" component={() => <PlanDialog {...props} onClose={() => closed.n++} />} />
      </MemoryRouter>
    ),
    root,
  );
  for (let i = 0; i < 6; i++) await settle();
  return { root, closed, dispose };
}

describe("PlanDialog (apply)", () => {
  test("groups the plan, marks sudo steps, checkbox unchecked by default, argv without --with-sudo", async () => {
    net.reports.set("plan a b", plan([{ name: "a" }, { name: "fd", sudo: true }], ["~/.a"]));
    const argvs: string[][] = [];
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a", "b"], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    expect(root.querySelector('[role="alertdialog"]')).not.toBeNull();
    expect(text(root)).toContain("Packages");
    expect(text(root)).toContain("Files");
    expect(root.querySelector("li.needs-sudo")!.textContent).toContain("fd");
    expect(root.querySelectorAll(".sudo-mark").length).toBe(1);
    const box = root.querySelector<HTMLInputElement>(".include-sudo input")!;
    expect(box.checked).toBe(false);
    expect(text(root)).toContain("Include steps that need sudo");
    expect(document.activeElement?.textContent).toBe("No");
    await click(button(root, "Apply"));
    expect(argvs).toEqual([["apply", "a", "b", "--yes"]]);
    dispose();
  });
  test("with the checkbox: --with-sudo; a double click starts one run", async () => {
    net.reports.set("plan a", plan([{ name: "fd", sudo: true }]));
    const argvs: string[][] = [];
    const { root, closed, dispose } = await openDialog({ kind: "apply", targets: ["a"], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    const box = root.querySelector<HTMLInputElement>(".include-sudo input")!;
    box.checked = true;
    box.dispatchEvent(new Event("change", { bubbles: true }));
    const yes = button(root, "Apply")!;
    yes.click();
    yes.click();
    for (let i = 0; i < 4; i++) await settle();
    expect(argvs).toEqual([["apply", "a", "--yes", "--with-sudo"]]);
    expect(closed.n).toBe(1);
    dispose();
  });
  test("no sudo steps: no checkbox", async () => {
    net.reports.set("plan a", plan([{ name: "a" }]));
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a"] });
    expect(root.querySelector(".include-sudo")).toBeNull();
    dispose();
  });
  test("the whole machine: plan with no targets, apply --yes", async () => {
    net.reports.set("plan", plan([{ name: "a" }]));
    const argvs: string[][] = [];
    const { root, dispose } = await openDialog({ kind: "apply", targets: [], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    expect(net.queries).toContainEqual(["plan"]);
    await click(button(root, "Apply"));
    expect(argvs).toEqual([["apply", "--yes"]]);
    dispose();
  });
  test("cancel runs nothing", async () => {
    net.reports.set("plan a", plan([{ name: "a" }]));
    const argvs: string[][] = [];
    const { root, closed, dispose } = await openDialog({ kind: "apply", targets: ["a"], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    await click(button(root, "No"));
    expect(argvs).toEqual([]);
    expect(net.posts.filter((p) => p.path === "/api/run")).toEqual([]);
    expect(closed.n).toBe(1);
    dispose();
  });
  test("empty plan: says so, only Close, no confirm", async () => {
    net.reports.set("plan a", plan([]));
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a"] });
    expect(text(root)).toContain("Everything is already applied");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Close"]);
    dispose();
  });
  test("an invalidate refetches: 'The plan changed', Confirm disabled until the refetch lands", async () => {
    net.reports.set("plan a", plan([{ name: "a" }]));
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a"] });
    expect(button(root, "Apply")!.disabled).toBe(false);
    expect(text(root)).not.toContain("The plan changed");
    let release!: () => void;
    net.gate = new Promise<void>((r) => (release = r));
    net.reports.set("plan a", plan([{ name: "a" }, { name: "b" }]));
    ws().send({ type: "invalidate", keys: [["plan", "a"].join("\u0000")] });
    for (let i = 0; i < 3; i++) await settle();
    expect(button(root, "Apply")!.disabled).toBe(true);
    release();
    for (let i = 0; i < 4; i++) await settle();
    expect(button(root, "Apply")!.disabled).toBe(false);
    expect(text(root)).toContain("The plan changed");
    expect(text(root)).toContain("b");
    dispose();
  });
  test("an invalidate with the same plan does not say it changed", async () => {
    net.reports.set("plan a", plan([{ name: "a" }]));
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a"] });
    const before = net.queries.length;
    ws().send({ type: "invalidate", keys: "all" });
    for (let i = 0; i < 4; i++) await settle();
    expect(net.queries.length).toBeGreaterThan(before);
    expect(text(root)).not.toContain("The plan changed");
    expect(button(root, "Apply")!.disabled).toBe(false);
    dispose();
  });
  test("busy: 'A run is active' with a link to the run", async () => {
    net.reports.set("plan a", plan([{ name: "a" }]));
    const { ApiFailure } = await import("../../app/lib/api.ts");
    const { root, dispose } = await openDialog({ kind: "apply", targets: ["a"], startRun: async () => { throw new ApiFailure("busy", "busy", 409, "other-run"); } });
    await click(button(root, "Apply"));
    expect(text(root)).toContain("A run is active");
    expect(root.querySelector("a")!.getAttribute("href")).toBe("/runs/other-run");
    dispose();
  });
});

describe("PlanDialog (upgrade)", () => {
  test("lists outdated packages (no preview in the CLI); --all with no names, never --yes", async () => {
    net.reports.set("outdated", outdated(["bat", "fd"]));
    const argvs: string[][] = [];
    const { root, dispose } = await openDialog({ kind: "upgrade", targets: [], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    expect(net.queries).toContainEqual(["outdated"]);
    expect(text(root)).toContain("bat");
    expect(text(root)).toContain("1.0 → 2.0");
    expect(text(root)).toContain("no preview");
    await click(button(root, "Upgrade"));
    expect(argvs).toEqual([["upgrade", "--all"]]);
    dispose();
  });
  test("named packages, with sudo", async () => {
    net.reports.set("outdated bat", outdated(["bat"]));
    const argvs: string[][] = [];
    const { root, dispose } = await openDialog({ kind: "upgrade", targets: ["bat"], startRun: async (a) => (argvs.push([...a]), { runId: "r" }) });
    const box = root.querySelector<HTMLInputElement>(".include-sudo input")!;
    box.checked = true;
    box.dispatchEvent(new Event("change", { bubbles: true }));
    await click(button(root, "Upgrade"));
    expect(argvs).toEqual([["upgrade", "bat", "--with-sudo"]]);
    dispose();
  });
  test("nothing outdated: up to date, only Close", async () => {
    net.reports.set("outdated", outdated([]));
    const { root, dispose } = await openDialog({ kind: "upgrade", targets: [], startRun: undefined });
    expect(text(root)).toContain("Everything is up to date");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Close"]);
    dispose();
  });
});

describe("opening the live view", () => {
  test("a run this tab starts (events argv) navigates to /runs/<id>; a quick one does not", async () => {
    const { client, history, dispose } = await mount("/nope");
    await client.startRun(["todo", "done", "1"]);
    for (let i = 0; i < 3; i++) await settle();
    expect(history.get()).toBe("/nope");
    const { runId } = await client.startRun(["apply", "x", "--yes"]);
    for (let i = 0; i < 4; i++) await settle();
    expect(history.get()).toBe(`/runs/${runId}`);
    dispose();
  });
});

// ---- the run view ---------------------------------------------------------------------------

async function openRun(id: string, meta = true) {
  if (meta) net.runMeta.set(id, { runId: id, argv: ["apply", "--yes"], startedAt: Date.now(), phase: "running" });
  const m = await mount(`/runs/${id}`);
  for (let i = 0; i < 6; i++) await settle();
  return m;
}
const noPassword = (root: Element) => expect(root.querySelector('input[type="password"]')).toBeNull();

describe("run view", () => {
  test("a finished success: steps, output of the selected step, summary, History link", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    expect(root.querySelector("h1")!.textContent).toBe("dots apply --yes");
    await push(...fixtureMessages("apply-success", id));
    expect(root.querySelector(".run-status")!.textContent).toContain("Done");
    expect([...root.querySelectorAll(".run-steps .step-title")].map((e) => e.textContent)).toEqual(["alpha", "beta", "gamma"]);
    expect(text(root.querySelector(".run-summary")!)).toContain("3 changed");
    expect(text(root.querySelector(".run-summary")!)).toContain("0 failed");
    expect(root.querySelector(".run-summary a")!.getAttribute("href")).toBe("/history/r-4818e808");
    expect(button(root, "Stop")).toBeUndefined();
    expect(text(root.querySelector(".run-phases")!)).toContain("3/3 packages");
    // Pick a step: its output shows.
    await click(root.querySelectorAll(".run-steps .wl-row")[1]);
    expect(text(root.querySelector(".output-pane")!)).toContain("hi-beta");
    expect(text(root.querySelector(".output-pane")!)).not.toContain("hi-alpha");
    noPassword(root);
    dispose();
  });

  test("running: Stop posts to the stop endpoint, shows Stopping… until finished; exit 130 is Interrupted", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    const msgs = fixtureMessages("apply-interrupted", id);
    await push(...msgs.slice(0, 4));
    expect(root.querySelector(".run-status")!.textContent).toContain("Running");
    expect(root.querySelector(".run-steps .step-state")!.getAttribute("data-state")).toBe("running");
    await click(button(root, "Stop"));
    expect(net.posts.at(-1)!.path).toBe(`/api/run/${id}/stop`);
    expect(root.querySelector(".run-status")!.textContent).toContain("Stopping after the current step…");
    expect(button(root, "Stopping…")!.disabled).toBe(true);
    await push(...msgs.slice(4));
    const status = root.querySelector(".run-status")!.textContent!;
    expect(status).toContain("Interrupted");
    expect(status).not.toContain("Failed");
    expect(root.querySelector(".run-summary h2")!.textContent).toBe("Interrupted");
    expect(root.querySelector(".run-summary.failed")).toBeNull();
    expect(button(root, "Stop")).toBeUndefined();
    dispose();
  });

  test("a failed run: the failed step with its error sentence and code", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    await push(...fixtureMessages("apply-failed", id));
    expect(root.querySelector(".run-status")!.textContent).toContain("Failed");
    const sum = root.querySelector(".run-summary")!;
    expect(text(sum)).toContain("1 changed");
    expect(text(sum)).toContain("1 failed");
    expect(sum.querySelector(".failed-step h3")!.textContent).toBe("bad");
    expect(sum.querySelector(".failed-step .error-sentence p")!.textContent).toContain("`bad` install via script failed");
    expect(sum.querySelector(".failed-step code")!.textContent).toBe("action-failed");
    expect(root.querySelector('.run-steps [data-state="failed"]')).not.toBeNull();
    dispose();
  });

  test("an unknown run: Run not found with a link Home", async () => {
    const { root, dispose } = await openRun("does-not-exist", false);
    expect(root.querySelector("h1")!.textContent).toBe("Run not found");
    expect(root.querySelector("main a")!.getAttribute("href")).toBe("/");
    dispose();
  });

  test("ANSI is stripped from output lines", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    await push(
      { type: "run", runId: id, phase: "started", argv: ["apply", "--yes"] },
      ev(id, { event: "batch-started", step: "batch:0", provider: "brew", packages: ["p"], sudo: false }),
      ev(id, { event: "output-batch", lines: [{ step: "batch:0", line: "\u001b[32mgreen\u001b[0m text" }] }),
    );
    expect(root.querySelector(".out-line")!.textContent).toBe("green text");
    dispose();
  });

  test("10,000 output lines: only a window of rows is in the DOM", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    const lines = Array.from({ length: 10_000 }, (_, i) => ({ step: "batch:0", line: `line ${i}` }));
    await push(
      { type: "run", runId: id, phase: "started", argv: ["apply", "--yes"] },
      ev(id, { event: "batch-started", step: "batch:0", provider: "brew", packages: ["p"], sudo: false }),
      ev(id, { event: "output-batch", lines }),
    );
    const rows = root.querySelectorAll(".output-pane .out-line");
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.length).toBeLessThan(200);
    expect(root.querySelectorAll(".run-view .wl-row").length).toBeLessThan(200);
    dispose();
  });

  test("auto-scroll pauses when the user scrolls up; Jump to latest follows again", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    await push(
      { type: "run", runId: id, phase: "started", argv: ["apply", "--yes"] },
      ev(id, { event: "batch-started", step: "batch:0", provider: "brew", packages: ["p"], sudo: false }),
      ev(id, { event: "output-batch", lines: Array.from({ length: 200 }, (_, i) => ({ step: "batch:0", line: `l${i}` })) }),
    );
    const list = root.querySelector<HTMLElement>(".output-pane .wl")!;
    expect(button(root, "Jump to latest")).toBeUndefined();
    Object.defineProperty(list, "scrollHeight", { value: 4000, configurable: true });
    Object.defineProperty(list, "clientHeight", { value: 400, configurable: true });
    list.scrollTop = 100;
    list.dispatchEvent(new Event("scroll"));
    await settle();
    expect(button(root, "Jump to latest")).toBeDefined();
    // New output while paused does not move the view.
    await push(ev(id, { event: "output-batch", lines: [{ step: "batch:0", line: "more" }] }));
    expect(list.scrollTop).toBe(100);
    await click(button(root, "Jump to latest"));
    expect(button(root, "Jump to latest")).toBeUndefined();
    expect(list.scrollTop).toBe(4000);
    dispose();
  });

  test("reload mid-run: attach on open, the replay shows every step so far, then live updates", async () => {
    const id = uid();
    const msgs = fixtureMessages("apply-success", id);
    const { root, dispose } = await openRun(id);
    expect(sent).toContainEqual({ type: "attach", runId: id });
    // The server replays what happened before the page loaded...
    await push(...msgs.slice(0, 6));
    expect([...root.querySelectorAll(".run-steps .step-title")].map((e) => e.textContent)).toEqual(["alpha", "beta", "gamma"]);
    expect(root.querySelector(".run-status")!.textContent).toContain("Running");
    expect(root.querySelector(".run-summary")).toBeNull();
    // ...then the live events keep arriving.
    await push(...msgs.slice(6));
    expect(root.querySelector(".run-status")!.textContent).toContain("Done");
    expect(root.querySelectorAll('.run-steps [data-state="ok"]').length).toBe(3);
    dispose();
  });
  test("the socket reconnecting re-sends the attach", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    sent.length = 0;
    ws().drop();
    await new Promise((r) => setTimeout(r, 400));
    FakeSocket.all.at(-1)!.open();
    await settle();
    expect(sent).toContainEqual({ type: "attach", runId: id });
    void root;
    dispose();
  });
});

describe("sudo display", () => {
  const sudoRun = async (fixture: string, upto?: (m: ServerMsg) => boolean) => {
    const id = uid();
    const m = await openRun(id);
    let msgs = fixtureMessages(fixture, id);
    if (upto) msgs = msgs.slice(0, msgs.findIndex(upto) + 1);
    await push(...msgs);
    return { ...m, sudo: () => text(m.root.querySelector(".run-sudo") ?? m.root) };
  };
  const state = (s: string) => (m: ServerMsg) => m.type === "run" && m.phase === "event" && (m.event as any).state === s;

  test("none: no sudo section", async () => {
    const { root, dispose } = await sudoRun("apply-success");
    expect(root.querySelector(".run-sudo")).toBeNull();
    dispose();
  });
  test("authorized, cached", async () => {
    const { root, sudo, dispose } = await sudoRun("apply-sudo-cached");
    expect(sudo()).toContain("sudo already authorized");
    noPassword(root);
    dispose();
  });
  test("prompting (askpass): answer the dialog on this machine", async () => {
    const { root, sudo, dispose } = await sudoRun("apply-sudo-askpass", state("prompting"));
    expect(sudo()).toContain("Answer the password dialog on this machine");
    expect(root.querySelector(".run-status")!.textContent).toContain("Running");
    noPassword(root);
    dispose();
  });
  test("authorized, askpass: granted", async () => {
    const { root, sudo, dispose } = await sudoRun("apply-sudo-askpass");
    expect(sudo()).toContain("sudo access granted");
    noPassword(root);
    dispose();
  });
  test("prompting (terminal)", async () => {
    const id = uid();
    const { root, dispose } = await openRun(id);
    await push({ type: "run", runId: id, phase: "started", argv: ["apply", "--yes"] }, ev(id, { event: "sudo", state: "prompting", method: "terminal" }));
    expect(text(root.querySelector(".run-sudo")!)).toContain("terminal");
    noPassword(root);
    dispose();
  });
  test("denied (early), then skipped (declined): both shown, with the hint and a Copy button", async () => {
    const written: string[] = [];
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t: string) => void written.push(t) }, configurable: true });
    const early = await sudoRun("apply-sudo-declined", state("denied"));
    expect(early.sudo()).toContain("The password dialog was cancelled or refused");
    expect(early.root.querySelector(".sudo-skipped")).toBeNull();
    early.dispose();
    const { root, dispose } = await sudoRun("apply-sudo-declined");
    const sec = root.querySelector(".run-sudo")!;
    expect(text(sec)).toContain("The password dialog was cancelled or refused");
    expect(text(sec)).toContain("skipped because the password dialog was cancelled or refused");
    expect(sec.querySelector(".skipped-steps")!.textContent).toContain("fd");
    expect(sec.querySelector("code")!.textContent).toBe("dots apply --sudo-only");
    await click(button(sec, "Copy"));
    expect(written).toEqual(["dots apply --sudo-only"]);
    expect(button(sec, "Copied")).toBeDefined();
    noPassword(root);
    dispose();
  });
  test("skipped, not requested", async () => {
    const { root, sudo, dispose } = await sudoRun("apply-sudo-not-requested");
    expect(sudo()).toContain("this run did not ask for sudo");
    expect(sudo()).toContain("fd");
    expect(root.querySelector("code.hint-command")!.textContent).toBe("dots apply --sudo-only");
    noPassword(root);
    dispose();
  });
  test("skipped, no prompt available and dependency not applied", async () => {
    for (const [reason, phrase] of [["no-prompt-available", "no way to ask for the password"], ["dependency-not-applied", "not applied yet"]] as const) {
      const id = uid();
      const { root, dispose } = await openRun(id);
      await push(
        { type: "run", runId: id, phase: "started", argv: ["apply", "--yes"] },
        ev(id, { event: "sudo", state: "skipped", method: null, reason, steps: [{ name: "fd", what: "package", provider: "apt" }], hint: "dots apply --sudo-only" }),
      );
      expect(text(root.querySelector(".run-sudo")!)).toContain(phrase);
      noPassword(root);
      dispose();
    }
  });
});
