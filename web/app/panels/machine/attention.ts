import type { StatusAll } from "../../lib/types.gen.ts";

/**
 * How many items the Machine panel needs attention for. None: skipped bundles and packages are
 * expected (they do not apply here), and the TUI's machine panel has no attention either.
 */
export const attention = (_s: StatusAll): number => 0;
