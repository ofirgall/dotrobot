import type { StatusAll } from "../../lib/types.gen.ts";

/**
 * How many items the Sources panel needs attention for. The TUI counts sources behind > 0 plus
 * moved copies, which needs the `sources` report; the registry only gives `status --all`, which
 * has no sources data, so this is 0 here.
 */
export const attention = (_s: StatusAll): number => 0;
