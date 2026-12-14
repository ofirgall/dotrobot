import type { StatusAll } from "../../lib/types.gen.ts";

/**
 * Pending todos: `status --all` items with area "todos" and state "pending" (todo_items in
 * crates/dots-cli/src/status.rs). The manual actions among them are exactly `todo.pending` (the
 * TUI's count); the rest are settings reminders (`todo.settings`), which the panel lists too.
 */
export const attention = (s: StatusAll): number =>
  (s.data.items ?? []).filter((i) => i.area === "todos" && i.state === "pending").length;
