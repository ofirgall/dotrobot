import { describe, expect, test } from "bun:test";
import { bundleTree, categoryOf, packageTree } from "../../app/panels/_inventory/tree.ts";
import { filterTree } from "../../app/panels/_inventory/filter.ts";

const item = (name: string, path: string | undefined, state = "ok", area = "packages") => ({
  area, name, package: name, path, state, hints: [], detail: "", provider: "brew", have: null, want: null, latest: null,
});
const data = (items: any[], extra: any = {}): any => ({ view: "all", attention: 0, items, counts: {}, ...extra });

const categorized = data(
  [
    item("ripgrep", "packages/cli/ripgrep", "outdated"),
    item("bottom", "packages/cli/bottom"),
    item("sway", "packages/desktop/linux/sway", "missing"),
    item("waybar", "packages/desktop/linux/waybar"),
    item("kitty", "packages/desktop/kitty", "pending"),
    item("solo", "packages/solo"),
    item("ghost", undefined, "orphan"),
    item("dotfile", "packages/cli/dotfile", "ok", "files"),
  ],
  {
    unselected: [{ name: "ripple", path: "packages/cli/ripple" }],
    bundles: [
      { name: "base", path: "bundles/common/base.toml", applies: true, packages: [], included_by: [], includes: [], description: null, reason: null },
      { name: "top", path: "bundles/top.toml", applies: false, packages: [], included_by: [], includes: [], description: null, reason: "x" },
    ],
  },
);

describe("categoryOf", () => {
  test("derives from paths", () => {
    expect(categoryOf("packages/cli/ripgrep", "ripgrep")).toBe("cli");
    expect(categoryOf("packages/desktop/linux/sway/files/x", "sway")).toBe("desktop/linux");
    expect(categoryOf("packages/solo", "solo")).toBe("");
    expect(categoryOf("bundles/mac/mac-desktop.toml", "mac-desktop")).toBe("mac");
    expect(categoryOf("bundles/top.toml", "top")).toBe("");
    expect(categoryOf(undefined, "x")).toBe("");
  });
});

describe("packageTree", () => {
  const t = packageTree(categorized);
  test("only package-area items count; counts are recursive; unselected are not attention", () => {
    expect(t.categorized).toBe(true);
    expect(t.all.filter((e) => e.kind === "package")).toHaveLength(7);
    const root = t.folders.get("")!;
    expect(root.subfolders.map((s) => [s.name, s.items, s.attention])).toEqual([
      ["cli", 3, 1], // ripgrep (outdated), bottom, ripple (unselected)
      ["desktop", 3, 1], // sway (missing), waybar, kitty (pending is a todo, not attention)
    ]);
    // Flat and path-less items sit beside the folders.
    expect(root.items.map((e) => e.name)).toEqual(["ghost", "solo"]);
  });
  test("nested folders", () => {
    const d = t.folders.get("desktop")!;
    expect(d.subfolders.map((s) => [s.path, s.items, s.attention])).toEqual([["desktop/linux", 2, 1]]);
    expect(d.items.map((e) => e.name)).toEqual(["kitty"]);
    expect(t.folders.get("desktop/linux")!.items.map((e) => e.name)).toEqual(["sway", "waybar"]);
  });
  test("unselected entries are marked and never attention", () => {
    const u = t.all.find((e) => e.name === "ripple")!;
    expect(u.kind).toBe("unselected");
    expect(u.attention).toBe(false);
  });
  test("a flat repo has only the root", () => {
    const f = packageTree(data([item("a", "packages/a", "outdated"), item("b", "packages/b")]));
    expect(f.categorized).toBe(false);
    expect([...f.folders.keys()]).toEqual([""]);
    expect(f.folders.get("")!.subfolders).toEqual([]);
    expect(f.folders.get("")!.items).toHaveLength(2);
  });
  test("is pure: same input, same output", () => {
    expect(packageTree(categorized)).toEqual(t);
  });
});

describe("bundleTree", () => {
  test("folders from bundle paths", () => {
    const t = bundleTree(categorized);
    const root = t.folders.get("")!;
    expect(root.subfolders.map((s) => [s.name, s.items])).toEqual([["common", 1]]);
    expect(root.items.map((e) => [e.name, e.applies])).toEqual([["top", false]]);
  });
});

describe("filterTree", () => {
  const t = packageTree(categorized);
  test("`rip` finds cli/ripgrep (and ripple) with categories", () => {
    const r = filterTree(t, "", "RIP");
    expect(r.items.map((e) => [e.name, e.category])).toEqual([["ripgrep", "cli"], ["ripple", "cli"]]);
  });
  test("a folder name matches", () => {
    const r = filterTree(t, "", "linux");
    expect(r.folders.map((f) => f.path)).toEqual(["desktop/linux"]);
  });
  test("only below the current folder", () => {
    expect(filterTree(t, "desktop", "rip").items).toEqual([]);
    expect(filterTree(t, "desktop", "sw").items.map((e) => e.name)).toEqual(["sway"]);
    expect(filterTree(t, "desktop", "desktop").folders).toEqual([]);
  });
  test("empty query matches nothing", () => {
    expect(filterTree(t, "", "  ")).toEqual({ items: [], folders: [] });
  });
});
