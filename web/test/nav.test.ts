import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { describe, expect, test } from "bun:test";
import { isTyping, stepKey } from "../app/lib/keys.ts";
import { PANELS } from "../app/panels/registry.ts";
import { buildNav, panelAt, panelForKey } from "../app/shell/nav.ts";
import type { StatusAll } from "../app/lib/types.gen.ts";

const status = (ok = true) => ({ ok, data: { attention: 2 }, errors: [], warnings: [] }) as unknown as StatusAll;

describe("registry", () => {
  test("lists the nine panels in order 1..9 with unique ids and paths", () => {
    expect(PANELS.map((p) => p.order)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    expect(PANELS.map((p) => p.id)).toEqual([
      "home", "bundles", "packages", "files", "todo", "history", "sources", "machine", "overrides",
    ]);
    expect(new Set(PANELS.map((p) => p.path)).size).toBe(9);
    expect(PANELS.find((p) => p.id === "packages")!.path).toBe("/packages");
  });

  test("every panel's component is a lazy import of its folder's default export", async () => {
    // Panels with delegated events (onClick) call solid's `delegateEvents` at import: it needs a window.
    GlobalRegistrator.register();
    try {
      for (const p of PANELS) {
        const mod = await p.component();
        expect(typeof mod.default).toBe("function");
      }
    } finally {
      await GlobalRegistrator.unregister();
    }
  });

  test("placeholders say so and have no attention yet", () => {
    for (const p of PANELS) expect(p.attention(status())).toBe(0);
  });
});

describe("navigation", () => {
  test("is built from the registry, in order", () => {
    const nav = buildNav(PANELS, status());
    expect(nav.map((n) => n.title)).toEqual([
      "Home", "Bundles", "Packages", "Files", "Todo", "History", "Sources", "Machine", "Overrides",
    ]);
    expect(nav.find((n) => n.id === "packages")).toMatchObject({ path: "/packages", order: 3 });
  });

  test("attention counts come from each panel's function (a new registry entry shows up)", () => {
    const extra = [
      { ...PANELS[2]!, id: "packages" as const, attention: (s: StatusAll) => (s.data as { attention: number }).attention },
      PANELS[0]!,
    ];
    const nav = buildNav(extra, status());
    expect(nav.map((n) => [n.id, n.count])).toEqual([["home", 0], ["packages", 2]]);
  });

  test("a status that is not ok only because something needs attention (exit 2) still gives counts", () => {
    const extra = [{ ...PANELS[2]!, attention: (s: StatusAll) => (s.data as { attention: number }).attention }];
    const s = status(false);
    expect(buildNav(extra, s)[0]!.count).toBe(2);
  });

  test("a status that failed to load gives no counts (and no crash)", () => {
    const boom = [{ ...PANELS[2]!, attention: () => { throw new Error("must not run"); } }];
    const broken = { ok: false, data: null, errors: [{ code: "toml", message: "bad", hint: "", provenance: [] }] } as unknown as StatusAll;
    expect(buildNav(boom, broken)[0]!.count).toBe(0);
    expect(buildNav(boom, undefined)[0]!.count).toBe(0);
  });
});

describe("addresses and keys", () => {
  test("/packages and anything under it is the Packages panel; / is Home only", () => {
    expect(panelAt(PANELS, "/packages")!.id).toBe("packages");
    expect(panelAt(PANELS, "/packages/")!.id).toBe("packages");
    expect(panelAt(PANELS, "/packages/ripgrep")!.id).toBe("packages");
    expect(panelAt(PANELS, "/packagesx")).toBeUndefined();
    expect(panelAt(PANELS, "/")!.id).toBe("home");
    expect(panelAt(PANELS, "/nope")).toBeUndefined();
  });

  test("keys 1-9 pick the panel with that order, other keys none", () => {
    expect(panelForKey(PANELS, "1")!.id).toBe("home");
    expect(panelForKey(PANELS, "9")!.id).toBe("overrides");
    expect(panelForKey(PANELS, "0")).toBeUndefined();
    expect(panelForKey(PANELS, "a")).toBeUndefined();
    expect(panelForKey(PANELS, "10")).toBeUndefined();
  });

  test("shortcuts are not for typing in inputs", () => {
    for (const tagName of ["INPUT", "TEXTAREA", "SELECT"]) expect(isTyping({ tagName } as unknown as EventTarget)).toBe(true);
    expect(isTyping({ tagName: "DIV", isContentEditable: true } as unknown as EventTarget)).toBe(true);
    expect(isTyping({ tagName: "DIV" } as unknown as EventTarget)).toBe(false);
    expect(isTyping(null)).toBe(false);
  });

  test("list keyboard stepping clamps at the ends", () => {
    const k = ["a", "b", "c"];
    expect(stepKey(k, undefined, 1)).toBe("a");
    expect(stepKey(k, undefined, -1)).toBe("c");
    expect(stepKey(k, "a", 1)).toBe("b");
    expect(stepKey(k, "c", 1)).toBe("c");
    expect(stepKey(k, "a", -1)).toBe("a");
    expect(stepKey(k, "b", Infinity)).toBe("c");
    expect(stepKey(k, "b", -Infinity)).toBe("a");
    expect(stepKey([], "a", 1)).toBeUndefined();
  });
});
