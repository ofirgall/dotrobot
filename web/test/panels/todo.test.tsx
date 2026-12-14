import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { attention } from "../../app/panels/todo/attention.ts";
import { buildTodo, closedTitle, doneArgv, idFromPath, nextSelection, noteProblem, todoHref } from "../../app/panels/todo/model.ts";
import { button, click, env, install, mount, report, settle, uninstall } from "./env.tsx";

const act = (id: string, pkg: string, status: string, extra: Record<string, unknown> = {}) => ({
  id, package: pkg, title: `Title of ${id}`, body: `Body of ${id}`, status, requires: [], check: false,
  interactive: false, note: null, at: null, after: "", revision: 1, ...extra,
});
const ACTIONS = [
  act("karabiner/permissions", "karabiner", "pending", { requires: ["logout"] }),
  act("karabiner/login", "karabiner", "pending"),
  act("git/signing", "git", "pending", { body: "<img src=x onerror=alert(1)> and [x](javascript:alert(1))" }),
  act("ghostty/font", "ghostty", "done", { note: "did it", at: "2026-01-01" }),
];
const todoReport = (actions = ACTIONS) => report("dots/todo@1", { actions, pending: actions.filter((a) => a.status === "pending").length });

describe("todo model", () => {
  test("groups pending by package, closed apart, requires badges", () => {
    const m = buildTodo(ACTIONS as any);
    expect(m.groups.map((g) => [g.package, g.items.map((a) => a.id)])).toEqual([
      ["karabiner", ["karabiner/permissions", "karabiner/login"]],
      ["git", ["git/signing"]],
    ]);
    expect(m.closed.map((a) => a.id)).toEqual(["ghostty/font"]);
    expect(closedTitle(m.closed.length)).toBe("1 done, skipped or closed automatically");
    expect(m.order).toEqual(["karabiner/permissions", "karabiner/login", "git/signing"]);
  });
  test("selection after done or skip", () => {
    const o = ["a", "b", "c"];
    expect(nextSelection(o, "a")).toBe("b");
    expect(nextSelection(o, "b")).toBe("c");
    expect(nextSelection(o, "c")).toBe("b");
    expect(nextSelection(["a"], "a")).toBeNull();
  });
  test("ids with slashes in addresses", () => {
    expect(todoHref("karabiner/permissions")).toBe("/todo/karabiner/permissions");
    expect(todoHref("a b/c#d")).toBe("/todo/a%20b/c%23d");
    expect(idFromPath("/todo/a%20b/c%23d")).toBe("a b/c#d");
    expect(idFromPath("/todo")).toBeUndefined();
  });
  test("argv and notes", () => {
    expect(doneArgv("x", "  ")).toEqual(["todo", "done", "x"]);
    expect(doneArgv("x", " hi ")).toEqual(["todo", "done", "x", "--note", "hi"]);
    expect(noteProblem("-x")).toBeDefined();
    expect(noteProblem("x".repeat(2001))).toBeDefined();
    expect(noteProblem("fine")).toBeUndefined();
  });
  test("attention counts pending todo items of status --all", () => {
    const s = { data: { items: [
      { area: "todos", state: "pending" }, { area: "todos", state: "done" },
      { area: "files", state: "pending" }, { area: "todos", state: "pending" },
    ] } };
    expect(attention(s as any)).toBe(2);
  });
});

describe("todo panel", () => {
  beforeAll(install);
  afterAll(uninstall);
  beforeEach(() => {
    env.reset();
    env.reports.set("todo", todoReport());
  });
  const path = (h: { get(): unknown }) => String(h.get());

  test("closed actions are folded until opened", async () => {
    const { root, dispose } = await mount("/todo");
    expect(root.textContent).toContain("Title of karabiner/permissions");
    expect(root.textContent).toContain("needs logout");
    expect(root.textContent).not.toContain("Title of ghostty/font");
    const toggle = button(root, "1 done, skipped or closed automatically")!;
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await click(toggle);
    expect(root.textContent).toContain("Title of ghostty/font");
    dispose();
  });

  test("deep link with a slash in the id selects it and shows its details", async () => {
    const { root, dispose } = await mount("/todo/karabiner/permissions");
    expect(root.querySelector(".details h2")!.textContent).toBe("Title of karabiner/permissions");
    expect(root.querySelector('[role="option"][aria-selected="true"]')!.textContent).toContain("Title of karabiner/permissions");
    expect(root.querySelector(".details a")!.getAttribute("href")).toBe("/packages/karabiner");
    dispose();
  });

  test("a link to a closed action opens the closed section", async () => {
    const { root, dispose } = await mount("/todo/ghostty/font");
    expect(root.querySelector(".details h2")!.textContent).toBe("Title of ghostty/font");
    expect(button(root, "closed automatically")!.getAttribute("aria-expanded")).toBe("true");
    dispose();
  });

  test("done sends the exact argv and selects the next open action", async () => {
    const { root, history, dispose } = await mount("/todo/karabiner/permissions");
    await click(button(root, "Mark done"));
    expect(env.runs).toEqual([["todo", "done", "karabiner/permissions"]]);
    expect(path(history)).toBe("/todo/karabiner/login");
    dispose();
  });

  test("done with a note; a note starting with - is refused inline", async () => {
    const { root, dispose } = await mount("/todo/karabiner/permissions");
    const ta = root.querySelector("textarea")!;
    ta.value = "-bad";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    expect(root.querySelector(".inline-error")!.textContent).toContain("cannot start");
    expect(button(root, "Mark done")!.disabled).toBe(true);
    ta.value = "by hand";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    await click(button(root, "Mark done"));
    expect(env.runs).toEqual([["todo", "done", "karabiner/permissions", "--note", "by hand"]]);
    dispose();
  });

  test("a note typed for one action is not sent with another", async () => {
    const { root, history, dispose } = await mount("/todo/karabiner/permissions");
    const ta = root.querySelector("textarea")!;
    ta.value = "for A";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    history.set({ value: "/todo/karabiner/login" });
    for (let i = 0; i < 4; i++) await settle();
    expect(root.querySelector(".details h2")!.textContent).toBe("Title of karabiner/login");
    expect(root.querySelector("textarea")!.value).toBe("");
    await click(button(root, "Mark done"));
    expect(env.runs).toEqual([["todo", "done", "karabiner/login"]]);
    dispose();
  });

  test("done on the last action selects the previous one; skip and check argv", async () => {
    const { root, history, dispose } = await mount("/todo/git/signing");
    await click(button(root, "Skip"));
    expect(env.runs.at(-1)).toEqual(["todo", "skip", "git/signing"]);
    expect(path(history)).toBe("/todo/karabiner/login");
    await click(button(root, "Run self-checks"));
    expect(env.runs.at(-1)).toEqual(["todo", "check"]);
    // `todo check` streams events: this tab opens its live view.
    expect(path(history)).toMatch(/^\/runs\/run\d+$/);
    dispose();
  });

  test("with no other open action done goes to the list", async () => {
    env.reports.set("todo", todoReport([act("a/x", "a", "pending")] as any));
    const { root, history, dispose } = await mount("/todo/a/x");
    await click(button(root, "Mark done"));
    expect(path(history)).toBe("/todo");
    dispose();
  });

  test("a failing run stays put", async () => {
    env.exit = 1;
    const { root, history, dispose } = await mount("/todo/karabiner/permissions");
    await click(button(root, "Mark done"));
    expect(path(history)).toBe("/todo/karabiner/permissions");
    dispose();
  });

  test("reopen sends its argv and stays on the action", async () => {
    const { root, history, dispose } = await mount("/todo/ghostty/font");
    expect(button(root, "Mark done")).toBeUndefined();
    await click(button(root, "Reopen"));
    expect(env.runs).toEqual([["todo", "reopen", "ghostty/font"]]);
    expect(path(history)).toBe("/todo/ghostty/font");
    dispose();
  });

  test("Edit calls the editor entry point; 501 says it is not available yet", async () => {
    const { root, dispose } = await mount("/todo/karabiner/login");
    await click(button(root, "Edit"));
    expect(env.edits).toEqual([{ target: "karabiner/login", mode: "here" }] as any);
    expect(root.querySelector(".command-bar")!.textContent).toContain("Editing is not available yet");
    dispose();
  });

  test("hostile markdown renders no script, image or handler", async () => {
    const { root, dispose } = await mount("/todo/git/signing");
    const body = root.querySelector(".body")!;
    expect(body.innerHTML).not.toMatch(/onerror|javascript:|<img|<script/i);
    expect(body.querySelector("img,script")).toBeNull();
    dispose();
  });
});
