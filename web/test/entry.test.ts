// Runs the real entry (server/main.ts) as a subprocess: arguments, token fd, record, signals.
import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fixture, sleep } from "./helpers.ts";

const main = join(import.meta.dir, "..", "server", "main.ts");
const TOKEN = "c".repeat(64);

async function readUntil(stream: ReadableStream<Uint8Array>, re: RegExp): Promise<string> {
  const reader = stream.getReader();
  let text = "";
  const dec = new TextDecoder();
  while (!re.test(text)) {
    const { value, done } = await reader.read();
    if (done) break;
    text += dec.decode(value);
  }
  reader.releaseLock();
  return text;
}

describe("entry point", () => {
  test("starts on port 0 with the token on fd 3, writes a 0600 record, stops on SIGINT", async () => {
    const fx = fixture();
    const tokenFile = join(fx.dir, "token");
    writeFileSync(tokenFile, TOKEN);
    const record = join(fx.dir, "state", "web", "scope.json");
    const proc = Bun.spawn(
      [
        "bun", main, "--dots", fx.fake, "--port", "0", "--record", record, "--version", "1.2.3",
        "--token-fd", "3", "--", "--home", fx.home, "--offline",
      ],
      { stdin: "ignore", stdout: "ignore", stderr: "pipe", stdio: ["ignore", "ignore", "pipe", Bun.file(tokenFile)] } as any,
    );
    const err = await readUntil(proc.stderr!, /dots web: http:\/\/127\.0\.0\.1:\d+\/#t=\w+\n/);
    const m = /dots web: http:\/\/127\.0\.0\.1:(\d+)\/#t=([0-9a-f]+)/.exec(err)!;
    expect(m).not.toBeNull();
    const [port, token] = [Number(m[1]), m[2]];
    expect(token).toBe(TOKEN);

    expect(JSON.parse(readFileSync(record, "utf8"))).toEqual({ pid: proc.pid, port, token: TOKEN, version: "1.2.3" });
    expect(statSync(record).mode & 0o777).toBe(0o600);

    const health = await fetch(`http://127.0.0.1:${port}/api/health`, { headers: { authorization: `Bearer ${TOKEN}` } });
    expect(await health.json()).toEqual({ version: "1.2.3", dots: fx.fake, editDefault: "here" });
    expect((await fetch(`http://127.0.0.1:${port}/api/health`)).status).toBe(401);

    proc.kill("SIGINT");
    expect(await proc.exited).toBe(0);
    expect(existsSync(record)).toBe(false);
    fx.cleanup();
  });

  test("the token can come from an environment variable; SIGTERM also exits 0", async () => {
    const fx = fixture();
    const record = join(fx.dir, "rec.json");
    const proc = Bun.spawn(
      ["bun", main, "--dots", fx.fake, "--record", record, "--version", "1", "--token-env", "DOTS_WEB_TOKEN"],
      { stdin: "ignore", stdout: "ignore", stderr: "pipe", env: { ...process.env, DOTS_WEB_TOKEN: TOKEN } },
    );
    await readUntil(proc.stderr!, /#t=\w+\n/);
    expect(JSON.parse(readFileSync(record, "utf8")).token).toBe(TOKEN);
    proc.kill("SIGTERM");
    expect(await proc.exited).toBe(0);
    expect(existsSync(record)).toBe(false);
    fx.cleanup();
  });

  test("stopping leaves a record that a newer server has written in its place", async () => {
    const fx = fixture();
    const record = join(fx.dir, "rec.json");
    const proc = Bun.spawn(
      ["bun", main, "--dots", fx.fake, "--record", record, "--version", "1", "--token-env", "DOTS_WEB_TOKEN"],
      { stdin: "ignore", stdout: "ignore", stderr: "pipe", env: { ...process.env, DOTS_WEB_TOKEN: TOKEN } },
    );
    await readUntil(proc.stderr!, /#t=\w+\n/);
    const newer = JSON.stringify({ pid: 1, port: 1, token: TOKEN, version: "1" });
    writeFileSync(record, newer);
    proc.kill("SIGINT");
    expect(await proc.exited).toBe(0);
    expect(readFileSync(record, "utf8")).toBe(newer);
    fx.cleanup();
  });

  test("without a token source a random one is used and printed (dev loop)", async () => {
    const fx = fixture();
    const proc = Bun.spawn(["bun", main, "--dots", fx.fake], { stdin: "ignore", stdout: "ignore", stderr: "pipe" });
    const err = await readUntil(proc.stderr!, /#t=\w+\n/);
    expect(err).toMatch(/#t=[0-9a-f]{64}\n/);
    proc.kill("SIGINT");
    await proc.exited;
    fx.cleanup();
  });

  test("a port in use exits 1 with port-in-use on stderr", async () => {
    const fx = fixture();
    const blocker = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("x") });
    const proc = Bun.spawn(
      ["bun", main, "--dots", fx.fake, "--port", String(blocker.port), "--token-env", "T"],
      { stdin: "ignore", stdout: "ignore", stderr: "pipe", env: { ...process.env, T: TOKEN } },
    );
    const err = await new Response(proc.stderr).text();
    expect(await proc.exited).toBe(1);
    expect(err).toContain("error[port-in-use]");
    await blocker.stop(true);
    fx.cleanup();
  });

  test("missing token source argument value is a usage error", async () => {
    const proc = Bun.spawn(["bun", main, "--port"], { stdin: "ignore", stdout: "ignore", stderr: "pipe" });
    const err = await new Response(proc.stderr).text();
    expect(await proc.exited).toBe(1);
    expect(err).toContain("error[usage-error]");
    await sleep(0);
  });
});

describe("token source", () => {
  test("an empty token on fd 3 is refused", async () => {
    const fx = fixture();
    const empty = join(fx.dir, "empty");
    writeFileSync(empty, "");
    const proc = Bun.spawn(["bun", main, "--dots", fx.fake, "--token-fd", "3"], {
      stdin: "ignore", stdout: "ignore", stderr: "pipe", stdio: ["ignore", "ignore", "pipe", Bun.file(empty)],
    } as any);
    const err = await new Response(proc.stderr).text();
    expect(await proc.exited).toBe(1);
    expect(err).toContain("error[usage-error]");
    fx.cleanup();
  });
});
