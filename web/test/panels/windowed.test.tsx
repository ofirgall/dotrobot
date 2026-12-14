import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { rebindEvents, settle } from "../app-helpers.ts";
import { spacerBlocks, windowRange } from "../../app/panels/_inventory/window.ts";

describe("window math", () => {
  test("spacer blocks sum to the rows", () => {
    for (const n of [0, 1, 3, 100, 249, 5000, 16383]) {
      expect(spacerBlocks(n).reduce((a, b) => a + b, 0)).toBe(n);
    }
    expect(spacerBlocks(0)).toEqual([]);
    expect(spacerBlocks(6)).toEqual([4, 2]);
  });
  test("range clamps", () => {
    expect(windowRange(250, 0, 28, 560, 5)).toEqual({ start: 0, end: 25 });
    expect(windowRange(250, 28 * 100, 28, 560, 5)).toEqual({ start: 95, end: 125 });
    expect(windowRange(10, 0, 28, 560, 5)).toEqual({ start: 0, end: 10 });
  });
});

describe("WindowedList", () => {
  beforeAll(() => GlobalRegistrator.register({ url: "http://127.0.0.1:1234/" }));
  afterAll(() => GlobalRegistrator.unregister());

  async function mount(n: number, onActivate?: (i: number) => void) {
    await rebindEvents();
    const { render } = await import("solid-js/web");
    const { WindowedList } = await import("../../app/panels/_inventory/WindowedList.tsx");
    const items = Array.from({ length: n }, (_, i) => i);
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(
      () => <WindowedList label="t" items={items} itemKey={(i) => `k${i}`} row={(i) => <span>row {i}</span>} onActivate={onActivate} />,
      root,
    );
    await settle();
    const list = root.querySelector<HTMLElement>(".wl")!;
    const press = async (key: string) => {
      list.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
      await settle();
    };
    return { root, list, press, dispose };
  }
  const rows = (root: HTMLElement) => root.querySelectorAll('[role="option"]');
  const heightRows = (root: HTMLElement) =>
    [...root.querySelectorAll(".wl-spacer > div")].reduce((a, d) => a + Number(/wl-r(\d+)/.exec(d.className)![1]), 0);

  test("250 rows mount only the visible ones, with spacers for the rest", async () => {
    const { root, dispose } = await mount(250);
    const n = rows(root).length;
    expect(n).toBeGreaterThan(0);
    expect(n).toBeLessThan(40);
    expect(n + heightRows(root)).toBe(250);
    expect(root.querySelectorAll("[style]")).toHaveLength(0);
    dispose();
  });

  test("keys move across the whole list, End reaches the last row, Enter activates it", async () => {
    let got: number | undefined;
    const { root, list, press, dispose } = await mount(250, (i) => (got = i));
    await press("End");
    expect(list.getAttribute("aria-activedescendant")).toBe("row-k249");
    expect(root.querySelector("#row-k249")).not.toBeNull();
    expect(rows(root).length).toBeLessThan(40);
    await press("Enter");
    expect(got).toBe(249);
    await press("Home");
    expect(root.querySelector("#row-k0")).not.toBeNull();
    for (let i = 0; i < 30; i++) await press("j");
    expect(list.getAttribute("aria-activedescendant")).toBe("row-k30");
    expect(root.querySelector("#row-k30")).not.toBeNull();
    await press("k");
    expect(list.getAttribute("aria-activedescendant")).toBe("row-k29");
    dispose();
  });

  test("a short list renders everything", async () => {
    const { root, dispose } = await mount(5);
    expect(rows(root)).toHaveLength(5);
    dispose();
  });
});
