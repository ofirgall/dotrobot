import type { StatusAll } from "../../lib/types.gen.ts";

/** How many items the Sources panel needs attention for; the panel's change replaces this. */
export const attention = (_s: StatusAll): number => 0;
