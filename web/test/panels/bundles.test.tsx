// The Bundles view, bundle page and apply dialog, on synthetic reports.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, rebindEvents, report, settle, settleMounted } from "../app-helpers.ts";

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;
let calls: string[][] = [];
let runs: string[][] = [];
let runStatus = 200;

const bundle = (name: string, path: string, applies: boolean, packages: any[] = [], extra: any = {}) => ({
  name, path, description: `${name} bundle`, applies, reason: applies ? "" : "needs the tag gui", included_by: [], includes: [], packages, ...extra,
});
const CATEGORIZED = report("dots/status@1", {
  view: "all", attention: 0, counts: {}, items: [], unselected: [],
  bundles: [
    bundle("base", "bundles/base.toml", true, [{ name: "ripgrep", applies: true, reason: "", state: "ok" }], { included_by: ["machine"], includes: ["dev"] }),
    bundle("dev", "bundles/work/dev.toml", true, [], { included_by: ["base"] }),
    bundle("mac", "bundles/desktop/mac.toml", false, [
      { name: "karabiner", applies: false, reason: "macOS only", state: "unselected" },
      { name: "fd", applies: true, reason: "", state: "outdated" },
    ], { included_by: ["base", "machine"] }),
  ],
});
const FLAT = report("dots/status@1", {
  view: "all", attention: 0, counts: {}, items: [], unselected: [],
  bundles: [bundle("a", "bundles/a.toml", true), bundle("b", "bundles/b.toml", false)],
});
const PLAN = report("dots/plan@1", {
  empty: false,
  steps: [{ action: "install", after: [], batch: 0, bootstrap: false, from: null, interactive: false, name: "ghostty", needs_root: false, package: "ghostty", provider: "brew", to: "1.0" }],
  files: [{ detail: "link", dst: "~/.config/ghostty", kind: "link", owned: true, package: "ghostty" }],
  settings: [], services: [], shims: [], hooks: [], batches: [], summary: {},
});
const EMPTY = report("dots/plan@1", { empty: true, steps: [], files: [], settings: [], services: [], shims: [], hooks: [], batches: [], summary: {} });
const GHOSTTY = report("dots/status@1", { view: "package", package: "ghostty", state: "missing", header: {}, inclusion: "machine → ghostty", conditions: [], files: [], todos: [], history: [], depends_on: [], needed_by: { bundles: [], packages: [] } });

let statusAll = CATEGORIZED;
let plan = PLAN;

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const argv = JSON.parse(String(init.body)).argv as string[];
    if (String(url).includes("/api/run")) {
      runs.push(argv);
      if (runStatus === 409) {
        return new Response(JSON.stringify({ code: "busy", runId: "r0" }), { status: 409 });
      }
      return new Response(JSON.stringify({ runId: "r1" }));
    }
    calls.push(argv);
    const r =
      argv[0] === "status" && argv[1] === "--all" ? statusAll
      : argv[0] === "status" && argv[1] === "ghostty" ? GHOSTTY
      : argv[0] === "plan" ? plan
      : argv[0] === "status" ? report("dots/status@1", {}, { ok: false, errors: [{ code: "unknown-package", message: "nope", hint: "", provenance: [] }] })
      : report(`dots/${argv[0]}@1`, argv[0] === "config" ? { action: "list", settings: [] } : {});
    return new Response(JSON.stringify(answer(argv, r)));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
});
afterAll(async () => {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
});
beforeEach(() => {
  calls = [];
  runs = [];
  runStatus = 200;
  statusAll = CATEGORIZED;
  plan = PLAN;
});

async function mount(path: string) {
  const { createMemoryHistory, MemoryRouter } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../../app/lib/token.ts");
  const { client } = await import("../../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../../app/shell/Shell.tsx");
  await rebindEvents();
  initToken();
  client.stop();
  client.start();
  FakeSocket.all.at(-1)!.open();
  const history = createMemoryHistory();
  history.set({ value: path });
  const root = document.createElement("div");
  document.body.append(root);
  const dispose = render(() => <MemoryRouter root={Shell} history={history}>{panelRoutes()}</MemoryRouter>, root);
  await settleMounted(root);
  for (let i = 0; i < 4; i++) await settle();
  return { root, dispose };
}
const section = (root: Element, title: string) => root.querySelector(`main section[aria-label="${title}"]`);
const names = (sec: Element | null) => [...(sec?.querySelectorAll(".wl-row a") ?? [])].map((a) => a.textContent);
const click = async (el: Element | null | undefined) => {
  (el as HTMLElement).click();
  for (let i = 0; i < 4; i++) await settle();
};
const button = (root: ParentNode, label: string) => [...root.querySelectorAll("button")].find((b) => b.textContent?.startsWith(label));

describe("Bundles view", () => {
  test("categorized: sections, folders, rows with description, count and applies", async () => {
    const { root, dispose } = await mount("/bundles");
    expect(names(section(root, "Applies here"))).toEqual(["base"]);
    expect(section(root, "Not on this machine")).toBeNull(); // mac is in a folder
    const folders = [...root.querySelectorAll(".folder-rows a")].map((a) => a.getAttribute("href"));
    expect(folders).toEqual(["/bundles?folder=desktop", "/bundles?folder=work"]);
    const row = section(root, "Applies here")!.querySelector(".wl-row")!;
    expect(row.textContent).toContain("base bundle");
    expect(row.textContent).toContain("1 package");
    expect(row.textContent).toContain("applies");
    expect(row.querySelector("a")!.getAttribute("href")).toBe("/bundles/base");
    dispose();
  });
  test("folder by address and filter by address (matches folder names too)", async () => {
    let m = await mount("/bundles?folder=desktop");
    expect(names(section(m.root, "Not on this machine"))).toEqual(["mac"]);
    expect(m.root.textContent).toContain("does not apply");
    m.dispose();
    m = await mount("/bundles?q=work");
    expect(m.root.querySelector(".folder-rows a")!.getAttribute("href")).toBe("/bundles?folder=work");
    m.dispose();
    m = await mount("/bundles?q=de");
    expect(names(section(m.root, "Matches")).sort()).toEqual(["dev"]);
    expect(section(m.root, "Matches")!.textContent).toContain("work");
    m.dispose();
  });
  test("flat: plain lists, two sections", async () => {
    statusAll = FLAT;
    const { root, dispose } = await mount("/bundles");
    expect(root.querySelector(".folder-rows")).toBeNull();
    expect(names(section(root, "Applies here"))).toEqual(["a"]);
    expect(names(section(root, "Not on this machine"))).toEqual(["b"]);
    dispose();
  });
  test("attention is always 0 (the TUI has none)", async () => {
    const { attention } = await import("../../app/panels/bundles/attention.ts");
    expect(attention(CATEGORIZED.data as any)).toBe(0);
  });
});

describe("Bundle page", () => {
  test("included by (machine plain), includes, provides with state and reason", async () => {
    const { root, dispose } = await mount("/bundles/mac");
    const inc = section(root, "Included by")!;
    expect([...inc.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(["/bundles/base"]);
    expect(inc.textContent).toContain("machine");
    expect(root.textContent).toContain("needs the tag gui");
    const prov = section(root, "Provides")!;
    expect([...prov.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(["/packages/karabiner", "/packages/fd"]);
    const first = prov.querySelector("li")!;
    expect(first.querySelector(".state")).not.toBeNull();
    expect(first.textContent).toContain("macOS only");
    expect(prov.querySelectorAll("li")[1]!.textContent).not.toContain("macOS only");
    dispose();
    const m = await mount("/bundles/base");
    expect([...section(m.root, "Includes")!.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(["/bundles/dev"]);
    m.dispose();
  });
  test("unknown bundle", async () => {
    const { root, dispose } = await mount("/bundles/nope");
    expect(root.textContent).toContain("no such bundle");
    dispose();
  });
});

describe("Apply from a page", () => {
  test("confirm runs apply once with exact argv; No is the default focus", async () => {
    const { root, dispose } = await mount("/packages/ghostty");
    await click(button(root, "Apply this package"));
    const dlg = document.querySelector('[role="alertdialog"]')!;
    expect(dlg.textContent).toContain("Packages");
    expect(dlg.textContent).toContain("ghostty");
    expect(dlg.textContent).toContain("Files");
    expect(calls.filter((c) => c[0] === "plan").length).toBeGreaterThanOrEqual(1);
    expect(document.activeElement?.textContent).toBe("No");
    const yes = button(dlg, "Apply")!;
    yes.click();
    yes.click();
    for (let i = 0; i < 4; i++) await settle();
    expect(runs).toEqual([["apply", "ghostty", "--yes"]]);
    FakeSocket.all.at(-1)!.send({ type: "run", runId: "r1", phase: "started", argv: ["apply", "ghostty", "--yes"] });
    FakeSocket.all.at(-1)!.send({ type: "run", runId: "r1", phase: "finished", exit: 0, report: report("dots/apply@1", {}) });
    for (let i = 0; i < 4; i++) await settle();
    expect(document.querySelector(".dialog")).toBeNull();
    dispose();
  });
  test("cancel runs nothing", async () => {
    const { root, dispose } = await mount("/packages/ghostty");
    await click(button(root, "Apply this package"));
    await click(button(document.body, "No"));
    expect(runs).toEqual([]);
    expect(document.querySelector(".dialog")).toBeNull();
    dispose();
  });
  test("empty plan: Nothing to apply, only Close, never runs", async () => {
    plan = EMPTY;
    const { root, dispose } = await mount("/bundles/base");
    await click(button(root, "Apply this bundle"));
    const dlg = document.querySelector(".dialog")!;
    expect(dlg.textContent).toContain("Nothing to apply");
    expect([...dlg.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Close"]);
    await click(button(dlg, "Close"));
    expect(runs).toEqual([]);
    dispose();
  });
  test("busy rejection is shown", async () => {
    runStatus = 409;
    const { root, dispose } = await mount("/packages/ghostty");
    await click(button(root, "Apply this package"));
    await click(button(document.querySelector('[role="alertdialog"]')!, "Apply"));
    expect(document.querySelector(".dialog")!.textContent).toContain("An action is running");
    dispose();
  });
  test("button disabled with a busy note while a run is active", async () => {
    const { root, dispose } = await mount("/bundles/base");
    const btn = button(root, "Apply this bundle") as HTMLButtonElement;
    expect(btn.disabled).toBe(false);
    FakeSocket.all.at(-1)!.send({ type: "run", runId: "x", phase: "started", argv: ["sync"] });
    await settle();
    expect(btn.disabled).toBe(true);
    expect(root.textContent).toContain("An action is running");
    dispose();
  });
});
