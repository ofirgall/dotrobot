// Prefetch `status <pkg>` when a row stays hovered or focused for 150 ms.
import { createRoot, onCleanup } from "solid-js";
import { query } from "../../lib/api.ts";

export const PREFETCH_MS = 150;

/** Issue the query without keeping a subscription: the fetch starts, the short-lived owner is disposed. */
export function prefetchStatus(name: string) {
  createRoot((dispose) => {
    query(["status", name]);
    dispose();
  });
}

/** Handlers for a row: `start` on enter/focus, `cancel` on leave/blur. Fires once per dwell. */
export function dwellPrefetch(name: () => string) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const cancel = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  };
  const start = () => {
    if (timer !== undefined) return;
    timer = setTimeout(() => {
      timer = undefined;
      prefetchStatus(name());
    }, PREFETCH_MS);
  };
  onCleanup(cancel);
  return { start, cancel };
}
