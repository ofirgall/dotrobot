import { query } from "../../lib/api.ts";
import type { LogReport, StatusAll } from "../../lib/types.gen.ts";
import { failed } from "../../lib/report.ts";
import { lastRunFailures } from "./model.ts";

export { lastRunFailures };

/**
 * Failed steps of the newest run. `status` does not carry the log, so this reads its own
 * `log` query. That is safe: the Shell calls `attention` inside its reactive `createMemo`, so the
 * query is owned (and cleaned up) there and the nav refetches when the server invalidates.
 * 0 while loading or when the report failed.
 */
export const attention = (_s: StatusAll): number => {
  const log = query<LogReport>(["log"])();
  return log && !failed(log.report) ? lastRunFailures(log.report.data) : 0;
};
