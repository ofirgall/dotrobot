import { needsAttention } from "../../lib/states.ts";
import type { StatusAll } from "../../lib/types.gen.ts";

/** Package items needing attention, across every folder. Unselected packages have no item and are never counted. */
export const attention = (s: StatusAll): number =>
  (s.data.items ?? []).filter((i) => i.area === "packages" && needsAttention(i.state)).length;
