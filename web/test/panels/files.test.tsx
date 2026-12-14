import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { attention } from "../../app/panels/files/attention.ts";
import { adoptable, buildFiles, diffLines, fileSource } from "../../app/panels/files/model.ts";
import { button, click, env, install, mount, report, settle, uninstall } from "./env.tsx";

const file = (name: string, state: string, pkg = "claude", extra: Record<string, unknown> = {}) => ({
  area: "files", name, package: pkg, state, detail: "", have: null, want: null, latest: null, provider: "copy", hints: [], ...extra,
});
const DIFF = { kind: "text", lines: [{ tag: " ", text: "{" }, { tag: "-", text: '  "a": 1' }, { tag: "+", text: '  "a": 2' }, { tag: "~", text: "a.b" }] };
const ITEMS = [
  file("~/.aaa", "ok", "zed"),
  file("~/.claude/settings.json", "modified", "claude", { detail: "differs from dots" }),
  file("~/.gone", "missing", "zed"),
  file("~/.zzz", "ok", "zed"),
  { ...file("ripgrep", "outdated", "ripgrep"), area: "packages" },
];
const status = report("dots/status@1", { view: "all", attention: 2, items: ITEMS, counts: {} });
const deep = report("dots/status@1", { view: "package", files: [file("~/.claude/settings.json", "modified", "claude", { diff: DIFF })] });
const show = report("dots/show@1", { address: "claude", effective: true, value: { files: [{ dst: "~/.claude/settings.json", src: "files/settings.json" }] } });

describe("files model", () => {
  test("attention first by urgency then name; sections", () => {
    const m = buildFiles(ITEMS as any);
    expect(m.sections.map((s) => [s.title, s.items.map((i) => i.name)])).toEqual([
      ["Needs attention", ["~/.gone", "~/.claude/settings.json"]],
      ["Up to date", ["~/.aaa", "~/.zzz"]],
    ]);
    expect(m.attention).toBe(2);
  });
  test("attention counts file items that need attention", () => {
    expect(attention({ data: { items: ITEMS } } as any)).toBe(2);
  });
  test("diff lines keep their symbols; source and adopt paths", () => {
    expect(diffLines(DIFF as any).map((l) => l.kind)).toEqual(["context", "del", "add", "changed"]);
    expect(diffLines(null)).toEqual([]);
    expect(fileSource(show as any, "~/.claude/settings.json")).toBe("files/settings.json");
    expect(fileSource(show as any, "~/nope")).toBeUndefined();
    expect(adoptable("~/.a") && adoptable("/etc/a") && !adoptable("rel")).toBe(true);
  });
});

describe("files panel", () => {
  beforeAll(install);
  afterAll(uninstall);
  beforeEach(() => {
    env.reset();
    env.reports.set("status --all", status);
    env.reports.set("status claude", deep);
    env.reports.set("show claude --effective", show);
  });
  const sel = "/files?path=" + encodeURIComponent("~/.claude/settings.json");

  test("modified file is in the first section and its details show the difference", async () => {
    const { root, dispose } = await mount(sel);
    const first = root.querySelector(".section-list section")!;
    expect(first.getAttribute("aria-label")).toBe("Needs attention");
    expect(first.textContent).toContain("~/.claude/settings.json");
    expect(first.textContent).toContain("copy");
    const d = root.querySelector(".details")!;
    expect(d.querySelector("a")!.getAttribute("href")).toBe("/packages/claude");
    const syms = [...d.querySelectorAll(".diff .diff-sym")].map((x) => x.textContent);
    expect(syms).toEqual([" ", "-", "+", "~"]);
    expect(d.textContent).toContain('"a": 2');
    dispose();
  });

  test("cancel (the default) runs nothing", async () => {
    const { root, dispose } = await mount(sel);
    await click(button(root, "Adopt this file"));
    const dlg = root.querySelector('[role="alertdialog"]')!;
    expect(dlg.querySelector(".diff")).not.toBeNull();
    expect(document.activeElement!.textContent).toBe("No");
    await click(button(dlg, "No"));
    expect(root.querySelector('[role="alertdialog"]')).toBeNull();
    expect(env.runs).toEqual([]);
    dispose();
  });

  test("confirmed adopt and put back send the exact argv", async () => {
    const { root, dispose } = await mount(sel);
    await click(button(root, "Adopt this file"));
    await click(button(root.querySelector('[role="alertdialog"]')!, "Adopt"));
    expect(env.runs).toEqual([["adopt", "~/.claude/settings.json"]]);
    await click(button(root, "Put dots' version back"));
    await click(button(root.querySelector('[role="alertdialog"]')!, "Put back"));
    expect(env.runs.at(-1)).toEqual(["apply", "claude", "--files-only", "--yes"]);
    expect(root.querySelector(".command-bar")!.textContent).toContain("dots apply claude --files-only --yes");
    dispose();
  });

  test("Edit opens <pkg>:<src>; 501 says editing is not available yet", async () => {
    const { root, dispose } = await mount(sel);
    await click(button(root, "Edit"));
    expect(env.edits).toEqual([{ target: "claude:files/settings.json", mode: "here" }] as any);
    expect(root.querySelector(".command-bar")!.textContent).toContain("Editing is not available yet");
    dispose();
  });

  test("selecting a file of another package queries that package and closes any dialog", async () => {
    const other = file("~/.other", "modified", "other");
    env.reports.set("status --all", report("dots/status@1", { view: "all", attention: 2, items: [...ITEMS, other], counts: {} }));
    env.reports.set("status other", report("dots/status@1", { view: "package", files: [{ ...other, diff: { kind: "text", lines: [{ tag: "+", text: "only-in-b" }] } }] }));
    const { root, history, dispose } = await mount(sel);
    await click(button(root, "Adopt this file"));
    expect(root.querySelector('[role="alertdialog"]')).not.toBeNull();
    history.set({ value: "/files?path=" + encodeURIComponent("~/.other") });
    for (let i = 0; i < 4; i++) await settle();
    expect(root.querySelector('[role="alertdialog"]')).toBeNull();
    expect(env.queries.some((q) => q.join(" ") === "status other")).toBe(true);
    expect(root.querySelector(".details")!.textContent).toContain("only-in-b");
    expect(root.querySelector(".details")!.textContent).not.toContain('"a": 2');
    dispose();
  });

  test("Edit is disabled when the source is unknown", async () => {
    env.reports.set("show claude --effective", report("dots/show@1", { address: "claude", effective: true, value: { files: [] } }));
    const { root, dispose } = await mount(sel);
    expect(button(root, "Edit")!.disabled).toBe(true);
    dispose();
  });
});
