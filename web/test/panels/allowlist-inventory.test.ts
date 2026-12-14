import { describe, expect, test } from "bun:test";
import { allowed, QUERY_ALLOWLIST, RUN_ALLOWLIST } from "../../server/dots.ts";

const q = (argv: unknown) => allowed(QUERY_ALLOWLIST, argv);
const r = (argv: unknown) => allowed(RUN_ALLOWLIST, argv);

describe("inventory queries", () => {
  test("allowed", () => {
    for (const argv of [
      ["status", "ghostty"],
      ["show", "ghostty", "--effective"],
      ["why", "ghostty"],
      ["plan", "ghostty"],
      ["plan", "a", "b"],
      ["config", "list"],
    ]) expect(q(argv)).toBe(true);
  });
});

describe("apply <name>... --yes", () => {
  test("allowed", () => {
    for (const argv of [
      ["apply", "ghostty", "--yes"],
      ["apply", "--yes", "ghostty"],
      ["apply", "a", "b.c", "x+y", "--yes"],
    ]) expect(r(argv)).toBe(true);
  });
  test("refused", () => {
    for (const argv of [
      ["apply", "-x"],
      ["apply", "ghostty"],
      // `apply --yes` (the whole machine) is allowed by web-runs' header Apply.
      ["apply", "-x", "--yes"],
      ["apply", "ghostty", "--yes", "--force"],
      ["apply", "../etc", "--yes"],
      ["apply", "a/b", "--yes"],
      ["apply", "a b", "--yes"],
      ["apply", "ghostty", "--yes", "--home"],
    ]) expect(r(argv)).toBe(false);
  });
  test("is not a query", () => {
    expect(q(["apply", "ghostty", "--yes"])).toBe(false);
  });
});
