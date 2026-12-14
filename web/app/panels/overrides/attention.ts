import { query } from "../../lib/api.ts";
import type { LintReport, OverrideReport, StatusAll } from "../../lib/types.gen.ts";
import { failed } from "../../lib/report.ts";
import { overridesNeedingAttention } from "./model.ts";

export { overridesNeedingAttention };

/**
 * Overrides lint calls stale or redundant. `status` carries neither `override list` nor `lint`,
 * so this reads their queries itself. That is safe: the Shell calls `attention` inside its
 * reactive `createMemo`, so the queries are owned (and cleaned up) there and the nav refetches
 * when the server invalidates. 0 while the list is loading or failed. `lint` exits non-zero
 * (ok=false) when it finds errors such as stale-override, so its findings are used whenever its
 * data is present, not only when it is ok.
 */
export const attention = (_s: StatusAll): number => {
  const list = query<OverrideReport>(["override", "list"])();
  const lint = query<LintReport>(["lint"])();
  if (!list || failed(list.report)) return 0;
  return overridesNeedingAttention(list.report.data, lint?.report.data ? lint.report : undefined);
};
