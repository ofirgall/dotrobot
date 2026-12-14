// web-runs 5.1: the run flow against the REAL `dots` binary, with harmless script packages.
// Skipped unless ../target/debug/dots exists (`cargo build -p dots-cli`). Nothing here touches the
// real home, a package manager or sudo: script packages in a temp repo, HOME and --home in temp
// dirs, DOTS_PROVIDERS=script, and the fake sudo of dots-testkit.
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer, type RunningServer } from "../server/main.ts";
import { connect, TOKEN, until } from "./helpers.ts";

const repoRoot = resolve(import.meta.dir, "../..");
const bin = join(repoRoot, "target/debug/dots");
const fakeSudo = join(repoRoot, "crates/dots-testkit/fixtures/fake-sudo-none");

const ENV_KEYS = ["HOME", "PATH", "DOTS_PROVIDERS", "DOTS_TEST_SUDO"] as const;

describe.skipIf(!existsSync(bin))("runs end to end against the real dots", () => {
  let dir: string;
  let server: RunningServer;
  const saved: Record<string, string | undefined> = {};

  const addPackages = (specs: [name: string, install: string][]) => {
    for (const [name, install] of specs) {
      mkdirSync(join(dir, "repo/packages", name), { recursive: true });
      writeFileSync(
        join(dir, "repo/packages", name, "package.toml"),
        `schema = 1\nname = "${name}"\n[providers.script]\ncheck = "test -f $HOME/${name}.installed"\nversion = "echo 1.0.0"\ninstall = "${install}"\n`,
      );
    }
    writeFileSync(
      join(dir, "repo/bundles/all.toml"),
      `schema = 1\npackages = [${specs.map(([n]) => `"${n}"`).join(", ")}]\n`,
    );
  };

  beforeAll(async () => {
    dir = mkdtempSync(join(tmpdir(), "dots-web-e2e-"));
    for (const d of ["repo/bundles", "home", "sentinel", "static"]) mkdirSync(join(dir, d), { recursive: true });
    writeFileSync(join(dir, "static/index.html"), "<!doctype html><title>dots</title>");
    writeFileSync(join(dir, "repo/dots.toml"), 'schema = 1\nname = "t"\n');
    writeFileSync(join(dir, "machine.toml"), `schema = 1\nroot = "${join(dir, "repo")}"\nbundles = ["all"]\n`);
    addPackages([
      ["alpha", "echo hi-alpha; touch $HOME/alpha.installed"],
      ["beta", "echo mid-beta; sleep 1.5; touch $HOME/beta.installed"],
      ["gamma", "echo hi-gamma; touch $HOME/gamma.installed"],
    ]);
    // The server's children inherit this environment: keep it minimal and harmless.
    for (const k of ENV_KEYS) saved[k] = process.env[k];
    process.env.HOME = join(dir, "sentinel");
    process.env.PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
    process.env.DOTS_PROVIDERS = "script";
    process.env.DOTS_TEST_SUDO = fakeSudo;
    server = await createServer({
      dots: bin,
      port: 0,
      token: TOKEN,
      version: "e2e",
      base: ["--home", join(dir, "home"), "--machine-config", join(dir, "machine.toml")],
      staticRoot: join(dir, "static"),
      prefetch: false,
      watch: false,
    });
  });

  afterAll(async () => {
    await server?.stop();
    for (const k of ENV_KEYS) {
      if (saved[k] === undefined) delete process.env[k];
      else process.env[k] = saved[k];
    }
    rmSync(dir, { recursive: true, force: true });
  });

  const post = (path: string, body: unknown) =>
    fetch(`http://127.0.0.1:${server.port}${path}`, {
      method: "POST",
      headers: { authorization: `Bearer ${TOKEN}`, "content-type": "application/json" },
      body: JSON.stringify(body),
    });
  const runMsgs = (messages: any[], runId: string) => messages.filter((m) => m.type === "run" && m.runId === runId);

  test("apply streams events, a second client attaches mid-run and sees the same stream", async () => {
    const one = await connect(server.port);
    const res = await post("/api/run", { argv: ["apply", "--yes"] });
    expect(res.status).toBe(200);
    const { runId } = await res.json();

    // beta sleeps 1.5 s: once the batches have started, the run is mid-flight.
    await until(() => runMsgs(one.messages, runId).some((m) => m.event?.event === "batch-started"), 15000);
    const two = await connect(server.port);
    two.ws.send(JSON.stringify({ type: "attach", runId }));
    const prefix = runMsgs(one.messages, runId).length;
    await until(() => runMsgs(one.messages, runId).some((m) => m.phase === "finished"), 30000);
    await until(() => runMsgs(two.messages, runId).some((m) => m.phase === "finished"), 30000);

    const a = runMsgs(one.messages, runId);
    const b = runMsgs(two.messages, runId);
    expect(a[0]).toMatchObject({ phase: "started", argv: ["apply", "--yes"] });
    expect(a.at(-1)).toMatchObject({ phase: "finished", exit: 0 });
    expect(a.length).toBeGreaterThan(prefix); // it really was mid-run
    expect(b).toEqual(a); // replay + live equals what the first client saw
    expect(b.slice(0, prefix)).toEqual(a.slice(0, prefix));
    // started carries the journal run id (the History link)
    const ev = a.filter((m) => m.phase === "event").map((m) => m.event);
    expect(ev.find((e) => e.event === "started")?.run_id).toMatch(/^r-/);
    expect(ev.some((e) => e.event === "output-batch" && e.lines.some((l: any) => l.line === "mid-beta"))).toBe(true);
    expect(existsSync(join(dir, "home/beta.installed"))).toBe(true);
    one.ws.close();
    two.ws.close();
  }, 60000);

  test("Stop on a slow run ends it with exit 130", async () => {
    addPackages([["stall", "touch $HOME/stall.started; sleep 3; touch $HOME/stall.installed"]]);
    const c = await connect(server.port);
    const { runId } = await (await post("/api/run", { argv: ["apply", "--yes"] })).json();
    await until(() => existsSync(join(dir, "home/stall.started")), 15000);
    // A second action while it runs is refused.
    const busy = await post("/api/run", { argv: ["apply", "--yes"] });
    expect(busy.status).toBe(409);
    expect(await busy.json()).toEqual({ code: "busy", runId });
    expect((await post(`/api/run/${runId}/stop`, {})).status).toBe(200);
    await until(() => runMsgs(c.messages, runId).some((m) => m.phase === "finished"), 20000);
    const fin = runMsgs(c.messages, runId).at(-1);
    expect(fin).toMatchObject({ phase: "finished", exit: 130 });
    // dots lets the running step finish on the first SIGINT, then ends the run (exit 130).
    c.ws.close();
  }, 60000);
});
