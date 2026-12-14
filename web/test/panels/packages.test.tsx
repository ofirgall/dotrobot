// The Packages view and package page in the app, on synthetic reports.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, rebindEvents, report, settle, settleMounted } from "../app-helpers.ts";

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;
let calls: string[][] = [];

const item = (name: string, path: string | undefined, state = "ok") => ({
  area: "packages", name, package: name, path, state, detail: "", have: null, want: null, latest: null, provider: null, hints: [],
});
const CATEGORIZED = report("dots/status@1", {
  view: "all", attention: 1, counts: {},
  items: [
    item("bottom", "packages/cli/bottom", "outdated"),
    item("ripgrep", "packages/cli/ripgrep"),
    item("fd", "packages/cli/fd"),
    item("ghostty", "packages/desktop/linux/ghostty", "ok"),
    item("solo", "packages/solo"),
  ],
  unselected: [{ name: "acpi", path: "packages/desktop/linux/acpi" }],
  bundles: [],
});
const FLAT = report("dots/status@1", {
  view: "all", attention: 0, counts: {},
  items: [item("alpha", "packages/alpha"), item("beta", "packages/beta", "missing")],
  unselected: [],
});
const FLAT_ONLY_OK = report("dots/status@1", { view: "all", attention: 0, counts: {}, items: [item("alpha", "packages/alpha")], unselected: [] });

const RIPGREP = report("dots/status@1", {
  view: "package", package: "ripgrep", state: "outdated", description: "Fast grep", detail: "", header: {},
  inclusion: "machine → base → ripgrep",
  conditions: [{ applies: true, expr: "tag:work", text: "only when work is true (this machine: yes)", from: "package" }],
  provider: {
    chosen: { id: "brew" }, ranking: "priority list for `macos`",
    candidates: [
      { id: "brew", installed: "15.1.0", outcome: "chosen" },
      { id: "apt", installed: null, outcome: "skipped", reason: "not available on this machine" },
    ],
  },
  versions: { installed: "15.1.0", latest: "16.0.0", locked: "15.1.0", wanted: "latest" },
  depends_on: [{ name: "pcre2", constraint: ">=10", state: "ok" }],
  needed_by: { bundles: [{ name: "cli" }], packages: [{ name: "fzf-tab", constraint: null }] },
  files: [{ ...item("x", undefined), area: "files", name: "~/.ripgreprc", state: "ok", detail: "linked" }],
  todos: [{ ...item("x", undefined), area: "todos", name: "ripgrep/restart", state: "pending", detail: "restart the shell" }],
  history: [{ op: "link", ts: "2026-12-13T20:05:12Z", to: "~/.ripgreprc", exit: 0 }],
});
const CONFIG = report("dots/config@1", {
  action: "list",
  settings: [
    { package: "ripgrep", key: "theme", id: "ripgrep.theme", value: "dark", scope: "machine", secret: false, redacted: false },
    { package: "ripgrep", key: "token", id: "ripgrep.token", value: "hunter2", scope: "repo", secret: true, redacted: true },
    { package: "other", key: "nope", id: "other.nope", value: "no", scope: "repo", secret: false, redacted: false },
  ],
});
const NOPE = report("dots/status@1", {}, {
  ok: false,
  errors: [{ code: "unknown-package", message: "unknown package `nope`", hint: "Run `dots status --all`.", provenance: [] }],
});
const FLAT_PKG = report("dots/status@1", { view: "package", package: "alpha", state: "ok", header: {}, inclusion: "machine → alpha", conditions: [], files: [], todos: [], history: [], depends_on: [], needed_by: { bundles: [], packages: [] } });

let statusAll = CATEGORIZED;

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (_url: string, init: RequestInit) => {
    const argv = JSON.parse(String(init.body)).argv as string[];
    calls.push(argv);
    const r =
      argv[0] === "status" && argv[1] === "--all" ? statusAll
      : argv[0] === "status" && argv[1] === "ripgrep" ? RIPGREP
      : argv[0] === "status" && argv[1] === "alpha" ? FLAT_PKG
      : argv[0] === "status" ? NOPE
      : argv[0] === "config" ? CONFIG
      : report(`dots/${argv[0]}@1`, {});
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
  statusAll = CATEGORIZED;
});

async function mount(path: string) {
  const { createMemoryHistory, MemoryRouter } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../../app/lib/token.ts");
  const { client } = await import("../../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../../app/shell/Shell.tsx");
  await rebindEvents();
  initToken();
  // The client is a module singleton shared by every test file in the process: restart it.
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
  return { root, history, dispose };
}
const text = (root: Element, sel: string) => root.querySelector(sel)?.textContent ?? "";
const section = (root: Element, title: string) => root.querySelector(`main section[aria-label="${title}"]`);
const rowNames = (sec: Element | null) => [...(sec?.querySelectorAll(".wl-row a") ?? [])].map((a) => a.textContent);
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("Packages view", () => {
  test("top level: attention across folders first, with category; folders with counts; unused dimmed and not counted", async () => {
    const { root, dispose } = await mount("/packages");
    // Needs attention is the first section on the page.
    const first = root.querySelector("main .inv-section")!;
    expect(first.getAttribute("aria-label")).toBe("Needs attention");
    expect(first.textContent).toContain("bottom");
    expect(first.querySelector(".category")!.textContent).toBe("cli");
    const folders = section(root, "Folders")!.textContent!;
    expect(folders).toContain("cli");
    expect(folders).toContain("3 packages");
    expect(folders).toContain("1 need attention");
    expect(folders).toContain("desktop");
    // The uncategorized package sits beside the folders.
    expect(rowNames(section(root, "Up to date"))).toEqual(["solo"]);
    const unused = section(root, "Not used on this machine")!;
    expect(unused.classList.contains("dimmed")).toBe(true);
    expect(rowNames(unused)).toEqual(["acpi"]);
    // Folder counts include the unselected package; attention never does.
    expect(section(root, "Folders")!.textContent).toContain("2 packages");
    // The states are symbol + word.
    expect(first.querySelector(".state-word")!.textContent).toBe("outdated");
    dispose();
  });

  test("the nav count is the packages needing attention, not the unused ones", async () => {
    const { attention } = await import("../../app/panels/packages/attention.ts");
    expect(attention(CATEGORIZED as never)).toBe(1);
    expect(attention(FLAT as never)).toBe(1);
    expect(attention(FLAT_ONLY_OK as never)).toBe(0);
  });

  test("a repo without categories shows plain lists", async () => {
    statusAll = FLAT;
    const { root, dispose } = await mount("/packages");
    expect(section(root, "Folders")).toBeNull();
    expect(rowNames(section(root, "Needs attention"))).toEqual(["beta"]);
    expect(root.querySelector("main .category")).toBeNull();
    dispose();
  });

  test("/packages?folder=desktop/linux loads directly with a breadcrumb", async () => {
    const { root, dispose } = await mount("/packages?folder=desktop/linux");
    const crumbs = [...root.querySelectorAll("main .crumbs a")].map((a) => [a.textContent, a.getAttribute("href")]);
    expect(crumbs).toEqual([["Packages", "/packages"], ["desktop", "/packages?folder=desktop"], ["linux", "/packages?folder=desktop%2Flinux"]]);
    expect(rowNames(section(root, "Up to date"))).toEqual(["ghostty"]);
    expect(rowNames(section(root, "Not used on this machine"))).toEqual(["acpi"]);
    expect(root.querySelector("main")!.textContent).not.toContain("bottom");
    dispose();
  });

  test("a folder with subfolders lists them", async () => {
    const { root, dispose } = await mount("/packages?folder=desktop");
    const f = section(root, "Folders")!;
    expect(f.textContent).toContain("linux");
    expect(f.querySelector("a")!.getAttribute("href")).toBe("/packages?folder=desktop%2Flinux");
    dispose();
  });

  test("/packages?q=rip loads directly: ripgrep with category cli", async () => {
    const { root, dispose } = await mount("/packages?q=rip");
    const m = section(root, "Matches")!;
    expect(rowNames(m)).toEqual(["ripgrep"]);
    expect(m.querySelector(".category")!.textContent).toBe("cli");
    expect((root.querySelector("input.filter-box") as HTMLInputElement).value).toBe("rip");
    dispose();
  });

  test("the filter also matches folder names, and typing updates the address with replace", async () => {
    const { root, history, dispose } = await mount("/packages");
    const input = root.querySelector("input.filter-box") as HTMLInputElement;
    input.value = "linux";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    expect(String(history.get())).toContain("q=linux");
    expect(root.querySelector("main .folder-rows")!.textContent).toContain("linux");
    input.value = "";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    expect(String(history.get())).not.toContain("q=");
    dispose();
  });

  test("a row opens its page with Enter and by link", async () => {
    const { root, history, dispose } = await mount("/packages");
    const list = section(root, "Needs attention")!.querySelector(".wl") as HTMLElement;
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await settle();
    expect(String(history.get())).toBe("/packages/bottom");
    expect(root.querySelector("main h1")!.textContent).toBe("bottom");
    dispose();
  });

  test("a long section mounts only the visible rows", async () => {
    statusAll = report("dots/status@1", {
      view: "all", attention: 0, counts: {}, unselected: [],
      items: Array.from({ length: 250 }, (_, i) => item(`pkg${String(i).padStart(3, "0")}`, `packages/pkg${i}`)),
    });
    const { root, dispose } = await mount("/packages");
    const n = root.querySelectorAll('section[aria-label="Up to date"] .wl-row').length;
    expect(n).toBeGreaterThan(0);
    expect(n).toBeLessThan(60);
    dispose();
  });
});

describe("prefetch", () => {
  const rowOf = (root: Element, name: string) =>
    [...root.querySelectorAll(".pkg-row")].find((r) => r.querySelector("a")!.textContent === name)!;
  const statusCalls = (name: string) => calls.filter((c) => c[0] === "status" && c[1] === name).length;

  test("a 150 ms hover fetches status <pkg> once", async () => {
    const { root, dispose } = await mount("/packages");
    expect(statusCalls("ripgrep")).toBe(0);
    const row = rowOf(root, "solo");
    row.dispatchEvent(new MouseEvent("mouseenter"));
    await wait(100);
    expect(statusCalls("solo")).toBe(0);
    await wait(120);
    expect(statusCalls("solo")).toBe(1);
    row.dispatchEvent(new MouseEvent("mouseleave"));
    row.dispatchEvent(new MouseEvent("mouseenter"));
    await wait(200);
    expect(statusCalls("solo")).toBe(1);
    dispose();
  });

  test("a fast mouse-over fetches nothing; focus works like hover and blur cancels", async () => {
    const { root, dispose } = await mount("/packages");
    const row = rowOf(root, "bottom");
    row.dispatchEvent(new MouseEvent("mouseenter"));
    await wait(40);
    row.dispatchEvent(new MouseEvent("mouseleave"));
    await wait(250);
    expect(statusCalls("bottom")).toBe(0);
    const a = row.querySelector("a")!;
    a.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    await wait(40);
    a.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    await wait(250);
    expect(statusCalls("bottom")).toBe(0);
    a.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    await wait(250);
    expect(statusCalls("bottom")).toBe(1);
    dispose();
  });
});

describe("package page", () => {
  test("shows every section, with links", async () => {
    const { root, dispose } = await mount("/packages/ripgrep");
    const main = root.querySelector("main")!;
    expect(text(main, "h1")).toBe("ripgrep");
    for (const t of ["Why it is here", "Conditions", "Provider", "Versions", "Configuration", "Depends on", "Needed by", "Files", "Todos", "Recent history"]) {
      expect(section(root, t)).not.toBeNull();
    }
    expect(section(root, "Why it is here")!.textContent).toContain("machine → base → ripgrep");
    expect(section(root, "Conditions")!.textContent).toContain("only when work is true (this machine: yes)");
    expect(section(root, "Conditions")!.textContent).toContain("✓ applies");
    expect(section(root, "Provider")!.textContent).toContain("not available on this machine");
    expect(section(root, "Provider")!.textContent).toContain("brew");
    expect(section(root, "Versions")!.textContent).toContain("16.0.0");
    // Directory line for a categorized package.
    expect(text(main, ".directory")).toContain("packages/cli/ripgrep");
    // Settings with scope, secrets hidden, other packages' settings absent.
    const cfg = section(root, "Configuration")!.textContent!;
    expect(cfg).toContain("theme");
    expect(cfg).toContain("dark");
    expect(cfg).toContain("set at machine");
    expect(cfg).not.toContain("hunter2");
    expect(cfg).not.toContain("nope");
    // History.
    expect(section(root, "Recent history")!.textContent).toContain("link");
    dispose();
  });

  test("every name is a link to the right address", async () => {
    const { root, dispose } = await mount("/packages/ripgrep");
    const href = (sec: string, label: string) =>
      [...section(root, sec)!.querySelectorAll("a")].find((a) => a.textContent === label)?.getAttribute("href");
    expect(href("Depends on", "pcre2")).toBe("/packages/pcre2");
    expect(href("Needed by", "cli")).toBe("/bundles/cli");
    expect(href("Needed by", "fzf-tab")).toBe("/packages/fzf-tab");
    expect(href("Files", "~/.ripgreprc")).toBe(`/files?path=${encodeURIComponent("~/.ripgreprc")}`);
    expect(href("Todos", "ripgrep/restart")).toBe("/todo/ripgrep/restart");
    // Needed by lists packages and bundles separately.
    expect(root.querySelector(".needed-by-bundles")!.textContent).toBe("cli");
    expect(root.querySelector(".needed-by-packages")!.textContent).toContain("fzf-tab");
    dispose();
  });

  test("following needed-by opens the bundle address", async () => {
    const { root, history, dispose } = await mount("/packages/ripgrep");
    (root.querySelector(".needed-by-bundles a") as HTMLElement).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    await wait(50);
    expect(String(history.get())).toBe("/bundles/cli");
    dispose();
  });

  test("following a link to another package shows that package", async () => {
    const { root, history, dispose } = await mount("/packages/ripgrep");
    expect(section(root, "Provider")).not.toBeNull();
    const link = [...section(root, "Depends on")!.querySelectorAll("a")].find((a) => a.textContent === "pcre2")!;
    link.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    await wait(100);
    expect(String(history.get())).toBe("/packages/pcre2");
    expect(text(root, "main h1")).toBe("pcre2");
    expect(calls.some((c) => c[0] === "status" && c[1] === "pcre2")).toBe(true);
    // ripgrep's sections are gone: the unknown-package report of pcre2 is shown instead.
    expect(section(root, "Provider")).toBeNull();
    expect(root.querySelector("main .error-sentence")).not.toBeNull();
    dispose();
  });

  test("a flat package has no directory line", async () => {
    statusAll = FLAT;
    const { root, dispose } = await mount("/packages/alpha");
    expect(text(root, "main h1")).toBe("alpha");
    expect(root.querySelector(".directory")).toBeNull();
    dispose();
  });

  test("an unknown package shows the CLI's message and code", async () => {
    const { root, dispose } = await mount("/packages/nope");
    const err = root.querySelector("main .error-sentence")!;
    expect(err.textContent).toContain("unknown package `nope`");
    expect(err.textContent).toContain("unknown-package");
    expect(section(root, "Conditions")).toBeNull();
    dispose();
  });
});
