import type { StatusAll } from "../../lib/types.gen.ts";

/**
 * The TUI's Bundles panel (crates/dots-tui/src/panels/bundles.rs) has no attention count: a bundle
 * not applying here is normal, not something to fix. So the web has none either.
 */
export const attention = (_s: StatusAll): number => 0;
