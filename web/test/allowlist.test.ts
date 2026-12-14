import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { allowed, Dots, QUERY_ALLOWLIST, RUN_ALLOWLIST } from "../server/dots.ts";
import { start, type Started } from "./helpers.ts";

describe("allowlist patterns", () => {
  const q = (argv: unknown) => allowed(QUERY_ALLOWLIST, argv);
  test("read commands pass", () => {
    for (const argv of [
      ["status", "--all"],
      ["status", "ripgrep"],
      ["todo"],
      ["todo", "show", "t1"],
      ["log", "--since", "7d", "ripgrep"],
      ["facts"],
      ["roots"],
      ["outdated", "a", "b"],
      ["sources"],
      ["doctor"],
      ["lint"],
      ["show", "ripgrep", "--effective"],
      ["why", "ripgrep"],
      ["which", "rg"],
      ["diff", "a..b"],
      ["plan", "--check"],
      ["override", "list"],
      ["override", "diff", "ghostty:config"],
      ["config", "list"],
    ]) {
      expect(q(argv)).toBe(true);
    }
  });
  test("mutating and unknown commands are refused", () => {
    for (const argv of [
      ["remove", "x"],
      ["apply"],
      ["config", "set", "a.b", "c"],
      ["override", "edit", "x"],
      ["todo", "done", "x"],
      ["upgrade", "--all"],
      ["status", "--all", "--bogus"],
      ["why"],
      ["why", "a", "b"],
      ["facts", "extra"],
      [],
    ]) {
      expect(q(argv)).toBe(false);
    }
  });
  test("global flags and option-looking values are refused", () => {
    for (const argv of [
      ["status", "--json"],
      ["status", "--home", "/tmp/x"],
      ["status", "--machine-config", "x"],
      ["status", "--offline"],
      ["status", "--refresh"],
      ["why", "--home"],
      ["log", "--since", "--home"],
      ["log", "--since"],
      ["status", "-v"],
    ]) {
      expect(q(argv)).toBe(false);
    }
  });
  test("non-array or non-string argv is refused", () => {
    expect(q("status")).toBe(false);
    expect(q(["status", 1])).toBe(false);
    expect(q(["why", "a\0b"])).toBe(false);
  });
  test("the run allowlist stays narrow (todo done plus the web-activity-panels block)", () => {
    expect(allowed(RUN_ALLOWLIST, ["todo", "done", "t1"])).toBe(true);
    for (const argv of [["apply"], ["status"], ["todo", "done"], ["remove", "x"]]) {
      expect(allowed(RUN_ALLOWLIST, argv)).toBe(false);
    }
  });
});

describe("child command line", () => {
  test("base flags and output flags are appended, no shell", () => {
    const d = new Dots("/bin/dots", ["--home", "/h", "--offline"]);
    expect(d.command(["status", "--all"])).toEqual([
      "/bin/dots", "status", "--all", "--json", "--no-input", "--color", "never", "--home", "/h", "--offline",
    ]);
  });
});

describe("through the API", () => {
  let s: Started;
  beforeAll(async () => (s = await start()));
  afterAll(() => s.stop());

  test("allowed argv runs with base flags appended", async () => {
    const r = await s.post("/api/query", { argv: ["status", "--all"] });
    expect(r.status).toBe(200);
    expect(s.fx.calls()).toEqual([`status --all --json --no-input --color never --home ${s.fx.home} --offline`]);
  });
  test("`remove x` is 400 command-not-allowed and nothing runs", async () => {
    const before = s.fx.calls().length;
    const r = await s.post("/api/query", { argv: ["remove", "x"] });
    expect(r.status).toBe(400);
    expect(await r.json()).toEqual({ code: "command-not-allowed" });
    expect(s.fx.calls().length).toBe(before);
  });
  test("run API refuses what is not in the run allowlist", async () => {
    const r = await s.post("/api/run", { argv: ["remove", "x"] });
    expect(r.status).toBe(400);
    expect(await r.json()).toEqual({ code: "command-not-allowed" });
  });
  test("a malformed body is 400 bad-request", async () => {
    expect(((await s.post("/api/query", { argv: "status" })) as Response).status).toBe(400);
    const r = await fetch(s.url + "/api/query", {
      method: "POST",
      headers: { authorization: `Bearer ${"a".repeat(64)}` },
      body: "{",
    });
    expect(r.status).toBe(400);
  });
});
