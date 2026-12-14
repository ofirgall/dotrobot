import { describe, expect, test } from "bun:test";
import { allowed, QUERY_ALLOWLIST, RUN_ALLOWLIST } from "../../server/dots.ts";

const q = (argv: unknown) => allowed(QUERY_ALLOWLIST, argv);
const r = (argv: unknown) => allowed(RUN_ALLOWLIST, argv);

describe("web-activity-panels allowlist", () => {
  test("queries already allowed", () => {
    for (const argv of [
      ["lint"],
      ["override", "list"],
      ["override", "diff", "ghostty:config"],
      ["show", "ghostty:config", "--effective"],
      ["todo", "show", "t1"],
      ["log"],
      ["status", "ripgrep"],
      ["status", "--all"],
    ]) expect(q(argv)).toBe(true);
  });

  test("runs allowed", () => {
    for (const argv of [
      ["todo", "done", "a"],
      ["todo", "done", "a", "--note", "did it by hand"],
      ["todo", "done", "a", "--note", "x".repeat(2000)],
      ["todo", "skip", "a"],
      ["todo", "reopen", "a"],
      ["todo", "check"],
      ["adopt", "/etc/x"],
      ["adopt", "~/.zshrc"],
      ["apply", "ripgrep", "--files-only", "--yes"],
      ["apply", "ripgrep", "--yes", "--files-only"],
      ["restore", "r-0a1b2c3d"],
    ]) expect(r(argv)).toBe(true);
  });

  test("runs refused", () => {
    for (const argv of [
      ["adopt", "--layer", "x", "~/.a"],
      ["adopt", "~/.a", "--as-patch"],
      ["adopt", "~/.a", "--machine"],
      ["adopt", "rel/x"],
      ["adopt", "../x"],
      ["adopt", "/a/../b"],
      ["adopt", "~/../b"],
      ["adopt", "~/.a", "~/.b"],
      ["restore", "../x"],
      ["restore", "r-xyz"],
      ["restore", "r-ABCDEF"],
      ["restore"],
      ["todo", "done", "a", "--note", "x".repeat(2001)],
      ["todo", "done", "a", "--note", "-starts-with-dash"],
      ["apply", "x"],
      // `apply x --yes` (whole package) is allowed by web-inventory-panels; see allowlist-inventory.test.ts.
      ["apply", "x", "--files-only"],
      ["apply", "--files-only", "--yes"],
      ["apply", "x", "y", "--files-only", "--yes"],
      ["todo", "check", "extra"],
      ["todo", "skip"],
      ["todo", "reopen"],
    ]) expect(r(argv)).toBe(false);
  });
});
