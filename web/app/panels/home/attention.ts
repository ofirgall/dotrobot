import type { StatusAll } from "../../lib/types.gen.ts";

/** Home has no count of its own: its content is the other panels' attention. */
export const attention = (_s: StatusAll): number => 0;
