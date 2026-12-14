// The Todo panel as data: the `todo` report in, groups and selection rules out (no DOM).
import type { TodoReport } from "../../lib/types.gen.ts";

export type TodoAction = NonNullable<TodoReport["data"]["actions"]>[number];

export type TodoGroup = { package: string; items: TodoAction[] };

export type TodoModel = {
  /** Pending actions grouped by package, in the order the report lists them. */
  groups: TodoGroup[];
  /** Done, skipped and automatically closed actions. */
  closed: TodoAction[];
  /** The ids of the pending actions in display order. */
  order: string[];
  pending: number;
};

export function buildTodo(actions: readonly TodoAction[]): TodoModel {
  const pending = actions.filter((a) => a.status === "pending");
  const groups: TodoGroup[] = [];
  for (const a of pending) {
    let g = groups.find((x) => x.package === a.package);
    if (!g) groups.push((g = { package: a.package, items: [] }));
    g.items.push(a);
  }
  const order = groups.flatMap((g) => g.items.map((a) => a.id));
  return { groups, closed: actions.filter((a) => a.status !== "pending"), order, pending: pending.length };
}

export const closedTitle = (n: number) => `${n} done, skipped or closed automatically`;

/** "needs logout", "needs reboot", ... */
export const badges = (a: TodoAction) => a.requires.map((r) => `needs ${r}`);

/**
 * After `id` is done or skipped: the next open action in display order, or the one before it when
 * it was the last; null when no other open action is left.
 */
export function nextSelection(order: readonly string[], id: string): string | null {
  const i = order.indexOf(id);
  if (i < 0) return order[0] ?? null;
  return order[i + 1] ?? order[i - 1] ?? null;
}

/** `/todo/karabiner/permissions`: ids may contain `/`, so each segment is encoded on its own. */
export const todoHref = (id: string) => `/todo/${id.split("/").map(encodeURIComponent).join("/")}`;

/** The action id in a location pathname (`/todo/<id>`), or undefined on the list. */
export function idFromPath(pathname: string): string | undefined {
  const m = /^\/todo\/(.+)$/.exec(pathname.replace(/\/+$/, ""));
  if (!m) return undefined;
  try {
    return m[1]!.split("/").map(decodeURIComponent).join("/");
  } catch {
    return undefined;
  }
}

export const NOTE_MAX = 2000;

/** Why a note cannot be sent, or undefined. The server refuses a note that reads as a flag. */
export function noteProblem(note: string): string | undefined {
  const n = note.trim();
  if (n.startsWith("-")) return "A note cannot start with \"-\".";
  if (n.length > NOTE_MAX) return `A note can be at most ${NOTE_MAX} characters.`;
  return undefined;
}

export function doneArgv(id: string, note: string): string[] {
  const n = note.trim();
  return n === "" ? ["todo", "done", id] : ["todo", "done", id, "--note", n];
}
