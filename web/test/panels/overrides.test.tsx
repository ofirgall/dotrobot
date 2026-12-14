import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { overridesNeedingAttention } from "../../app/panels/overrides/attention.ts";
import { buildOverrides, changesOf, diffLines, lineOf, valueText } from "../../app/panels/overrides/model.ts";
import { button, click, env, install, mount, report, uninstall } from "./env.tsx";

const prov = (file: string, line = 3) => [{ source: "override", file, line, col: null }];
const diag = (code: string, file: string, message: string) => ({ code, message, hint: "remove it", provenance: prov(file) });
const LIST = {
  action: "list",
  scopes: [
    { scope: "repo", location: "overrides", overrides: [
      { target: "pkg:ghostty", file: "overrides/ghostty.toml", keys: ["font-size"] },
      { target: "pkg:zed", file: "overrides/zed.toml", keys: ["theme"] },
      { target: "pkg:bat", file: "overrides/bat.toml", keys: ["style"] },
    ] },
    { scope: "machine", location: "~/.config/dots", overrides: [{ target: "pkg:ghostty", file: "m/ghostty.toml", keys: ["x"] }] },
  ],
};
const lintReport = report("dots/lint@1", { bundles: 0, packages: 3, errors: 1, warnings: 1 }, {
  ok: false,
  errors: [diag("stale-override", "overrides/ghostty.toml", "font-size no longer exists in ghostty") as any],
  warnings: [diag("redundant-override", "overrides/zed.toml", "theme equals the base value") as any],
});
const DIFF = { action: "diff", address: "pkg:ghostty", changes: [
  { path: "font-size", change: "changed", before: 12, after: 14, source: "override (overrides/ghostty.toml)" },
  { path: "x", change: "added", before: null, after: "y", source: "override (m/ghostty.toml)" },
] };
const SHOW = { address: "pkg:ghostty", effective: true, text: [], value: { "font-size": 14 }, provenance: [
  { path: "font-size", scope: "repo", source: "override", file: "overrides/ghostty.toml", line: 7 },
] };

describe("overrides model", () => {
  test("stale and redundant marks matched by file, with reasons", () => {
    const m = buildOverrides(LIST as any, lintReport as any);
    const all = m.sections.flatMap((s) => s.items);
    expect(all.map((i) => [i.scope, i.target, i.mark])).toEqual([
      ["repo", "pkg:ghostty", "stale"], ["repo", "pkg:zed", "redundant"], ["repo", "pkg:bat", "ok"], ["machine", "pkg:ghostty", "ok"],
    ]);
    expect(all[0]!.findings[0]).toMatchObject({ message: "font-size no longer exists in ghostty", at: "overrides/ghostty.toml:3" });
    expect(m.stale).toBe(1);
  });
  test("attention counts stale and redundant; lint missing counts none", () => {
    expect(overridesNeedingAttention(LIST as any, lintReport as any)).toBe(2);
    expect(overridesNeedingAttention(LIST as any, undefined)).toBe(0);
    expect(overridesNeedingAttention(undefined, undefined)).toBe(0);
  });
  test("changes, lines, values", () => {
    const cs = changesOf(DIFF as any, "overrides/ghostty.toml");
    expect(cs.map((c) => c.path)).toEqual(["font-size"]);
    expect(diffLines(changesOf(DIFF as any, "m/ghostty.toml")).map((l) => [l.kind, l.text])).toEqual([["add", 'x = "y"']]);
    expect(diffLines(cs).map((l) => [l.kind, l.text])).toEqual([["del", "font-size = 12"], ["add", "font-size = 14"]]);
    expect(lineOf({ data: SHOW } as any, "overrides/ghostty.toml", "font-size")).toBe(7);
    expect(valueText(null)).toBe("(unset)");
    expect(valueText({ a: 1 })).toBe('{\n  "a": 1\n}');
  });
});

describe("overrides panel", () => {
  beforeAll(install);
  afterAll(uninstall);
  beforeEach(() => {
    env.reset();
    env.reports.set("status --all", report("dots/status@1", { view: "all", attention: 0, items: [], counts: {} }));
    env.reports.set("override list", report("dots/override@1", LIST));
    env.reports.set("lint", lintReport);
    env.reports.set("override diff pkg:ghostty", report("dots/override@1", DIFF));
    env.reports.set("show pkg:ghostty --effective", report("dots/show@1", SHOW));
  });
  const sel = "/overrides?address=pkg%3Aghostty&scope=repo";

  test("list marks with symbol and word, reasons, scope sections, and the nav badge", async () => {
    const { root, dispose } = await mount("/overrides");
    expect(root.querySelector("h1")!.textContent).toBe("Overrides");
    const secs = [...root.querySelectorAll(".section-list section")];
    expect(secs).toHaveLength(2);
    const rows = [...root.querySelectorAll('[role="option"]')].map((r) => r.textContent!);
    expect(rows[0]).toContain("stale");
    expect(rows[0]).toContain("font-size no longer exists");
    expect(rows[1]).toContain("≡");
    expect(rows[1]).toContain("redundant");
    expect(rows[2]).toContain("ok");
    const nav = [...root.querySelectorAll("nav a")].find((a) => a.textContent!.includes("Overrides"))!;
    expect(nav.querySelector(".badge")!.textContent).toBe("2");
    dispose();
  });

  test("details show before and after with file and line, and the lint reason", async () => {
    const { root, dispose } = await mount(sel);
    const d = root.querySelector(".details")!;
    expect(d.textContent).toContain("overrides/ghostty.toml");
    expect(d.textContent).toContain("font-size no longer exists in ghostty");
    expect(d.textContent).toContain("overrides/ghostty.toml:3");
    expect(d.querySelector("pre.before")!.textContent).toBe("12");
    expect(d.querySelector("pre.after")!.textContent).toBe("14");
    expect(d.textContent).toContain("set in overrides/ghostty.toml:7");
    dispose();
  });

  test("Diff shows the canned changes in the diff viewer", async () => {
    const { root, dispose } = await mount(sel);
    expect(root.querySelector(".diff")).toBeNull();
    await click(button(root, "Diff"));
    const syms = [...root.querySelectorAll(".diff .diff-sym")].map((x) => x.textContent);
    expect(syms).toEqual(["-", "+"]);
    expect(root.querySelector(".diff")!.textContent).toContain("font-size = 14");
    dispose();
  });

  test("Edit opens the address; 501 says editing is not available yet", async () => {
    const { root, dispose } = await mount(sel);
    await click(button(root, "Edit"));
    expect(env.edits).toEqual([{ target: "pkg:ghostty", mode: "here" }] as any);
    expect(root.querySelector(".command-bar")!.textContent).toContain("Editing is not available yet");
    dispose();
  });
});
