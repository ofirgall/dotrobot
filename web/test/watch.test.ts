import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Dots } from "../server/dots.ts";
import { ignoredInRepo, resolveDirs, startWatch } from "../server/watch.ts";
import { connect, sleep, start, type Started, until } from "./helpers.ts";

let s: Started;
afterEach(() => s.stop());

const invalidates = (m: any[]) => m.filter((x) => x.type === "invalidate");
/** The file-change invalidations, not the per-key ones a stale hit's refetch sends. */
const invalidatesAll = (m: any[]) => invalidates(m).filter((x) => x.keys === "all");

describe("invalidation", () => {
  test("a burst of repo edits gives exactly one invalidate within 1s", async () => {
    s = await start({ watch: true });
    const { messages, ws } = await connect(s.port);
    const t0 = Date.now();
    for (let i = 0; i < 5; i++) {
      writeFileSync(join(s.fx.repo, "package.toml"), `v${i}`);
      await sleep(20);
    }
    await until(() => invalidates(messages).length > 0, 1000);
    expect(Date.now() - t0).toBeLessThan(1000);
    expect(invalidates(messages)[0]).toEqual({ type: "invalidate", keys: "all" });
    await sleep(500);
    expect(invalidates(messages)).toHaveLength(1);
    ws.close();
  });

  test("state files and machine.toml invalidate; other state files do not", async () => {
    s = await start({ watch: true }, (fx) => {
      mkdirSync(join(fx.home, ".local", "state", "dots"), { recursive: true });
      mkdirSync(join(fx.home, ".config", "dots"), { recursive: true });
    });
    const { messages, ws } = await connect(s.port);
    writeFileSync(join(s.fx.home, ".local", "state", "dots", "run.lock"), "x");
    await sleep(400);
    expect(invalidates(messages)).toHaveLength(0);
    writeFileSync(join(s.fx.home, ".local", "state", "dots", "state.json"), "{}");
    await until(() => invalidates(messages).length === 1, 1000);
    writeFileSync(join(s.fx.home, ".config", "dots", "machine.toml"), "x");
    await until(() => invalidates(messages).length === 2, 1000);
    ws.close();
  });

  test("changes stale the cache but not `outdated`, unless dots.lock changed", async () => {
    s = await start({ watch: true });
    await s.post("/api/query", { argv: ["lint"] });
    await s.post("/api/query", { argv: ["outdated"] });
    const { messages, ws } = await connect(s.port);
    writeFileSync(join(s.fx.repo, "package.toml"), "x");
    await until(() => invalidatesAll(messages).length === 1, 1000);
    expect((await (await s.post("/api/query", { argv: ["lint"] })).json()).stale).toBe(true);
    expect((await (await s.post("/api/query", { argv: ["outdated"] })).json()).stale).toBe(false);
    writeFileSync(join(s.fx.repo, "dots.lock"), "x");
    await until(() => invalidatesAll(messages).length === 2, 1000);
    expect((await (await s.post("/api/query", { argv: ["outdated"] })).json()).stale).toBe(true);
    ws.close();
  });

  test("ignored paths do not invalidate", async () => {
    s = await start({ watch: true }, (fx) => {
      mkdirSync(join(fx.repo, "target"));
      mkdirSync(join(fx.repo, ".git", "objects"), { recursive: true });
    });
    const { messages, ws } = await connect(s.port);
    writeFileSync(join(s.fx.repo, "target", "x"), "x");
    writeFileSync(join(s.fx.repo, ".git", "objects", "x"), "x");
    await sleep(500);
    expect(invalidates(messages)).toHaveLength(0);
    ws.close();
  });
});

describe("helpers", () => {
  test("ignoredInRepo", () => {
    expect(ignoredInRepo("target/debug/x")).toBe(true);
    expect(ignoredInRepo(".git/objects/ab/cd")).toBe(true);
    expect(ignoredInRepo(".git/index.lock")).toBe(true);
    expect(ignoredInRepo(".git/HEAD")).toBe(false);
    expect(ignoredInRepo("packages/rg/package.toml")).toBe(false);
  });
  test("resolveDirs follows --home, --machine-config and the environment", () => {
    expect(resolveDirs(["--home", "/h"], {})).toEqual({
      config: "/h/.config/dots", state: "/h/.local/state/dots", machine: "/h/.config/dots/machine.toml",
    });
    expect(resolveDirs(["--machine-config", "/m.toml"], { HOME: "/u" })).toEqual({
      config: "/u/.config/dots", state: "/u/.local/state/dots", machine: "/m.toml",
    });
    expect(resolveDirs([], { XDG_STATE_HOME: "/x", DOTS_CONFIG_DIR: "/c" })).toMatchObject({
      config: "/c", state: "/x/dots",
    });
  });
});

describe("polling fallback", () => {
  test("a watcher error switches to polling, which still invalidates", async () => {
    s = await start();
    const state = join(s.fx.home, ".local", "state", "dots");
    mkdirSync(state, { recursive: true });
    const logs: string[] = [];
    let fail: (e: Error) => void = () => {};
    const fakeWatch = (() => ({
      on(_: string, cb: (e: Error) => void) { fail = cb; },
      close() {},
    })) as any;
    let changes = 0;
    const w = await startWatch({
      dots: new Dots(s.fx.fake, ["--home", s.fx.home]),
      onChange: () => changes++,
      watchFn: fakeWatch,
      pollMs: 50,
      debounceMs: 20,
      log: (l) => logs.push(l),
    });
    fail(new Error("ENOSPC"));
    expect(logs.join()).toContain("polling");
    await sleep(120);
    writeFileSync(join(state, "state.json"), "{}");
    await until(() => changes === 1, 1000);
    w.close();
  });
});
