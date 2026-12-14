import { needsAttention } from "../../lib/states.ts";
import type { StatusAll } from "../../lib/types.gen.ts";

/** File items that need attention (as `attention` in crates/dots-tui/src/panels/files.rs). */
export const attention = (s: StatusAll): number =>
  (s.data.items ?? []).filter((i) => i.area === "files" && needsAttention(i.state)).length;
