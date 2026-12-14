// Shared test harness: a fake `dots` executable, a temp repo/home and an in-process server.
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer, type RunningServer, type ServerOptions } from "../server/main.ts";

export const TOKEN = "a".repeat(64);
export const VERSION = "9.9.9";

export type Fixture = {
  dir: string;
  repo: string;
  home: string;
  staticRoot: string;
  fake: string;
  /** Every fake `dots` invocation, one argv line each. */
  calls(): string[];
  /** Make every fake invocation sleep this many seconds. */
  sleep(seconds: number): void;
  cleanup(): void;
};

export function fixture(): Fixture {
  const dir = mkdtempSync(join(tmpdir(), "dots-web-test-"));
  const repo = join(dir, "repo");
  const home = join(dir, "home");
  const staticRoot = join(dir, "static");
  for (const d of [repo, home, staticRoot, join(staticRoot, "assets")]) mkdirSync(d, { recursive: true });
  writeFileSync(join(staticRoot, "index.html"), "<!doctype html><title>dots</title>");
  writeFileSync(join(staticRoot, "assets", "app.js"), "console.log(1)");
  writeFileSync(join(dir, "secret.txt"), "secret");
  const log = join(dir, "calls.log");
  const sleepFile = join(dir, "sleep");
  const fake = join(dir, "dots");
  writeFileSync(
    fake,
    `#!/bin/sh
echo "$*" >> '${log}'
[ -f '${sleepFile}' ] && sleep "$(cat '${sleepFile}')"
case "$*" in
  "why bad"*) echo "not json"; exit 0 ;;
esac
case "$1" in
  roots) data='{"active":"r","roots":[{"id":"r","name":"repo","path":"${repo}","branch":null,"last_used":null,"active":true,"missing":false}]}' ;;
  status) data='{"packages":[]}' ;;
  *) data='{}' ;;
esac
echo "{\\"schema\\":\\"dots/$1@1\\",\\"ok\\":true,\\"data\\":$data,\\"warnings\\":[],\\"errors\\":[]}"
`,
  );
  chmodSync(fake, 0o755);
  return {
    dir,
    repo,
    home,
    staticRoot,
    fake,
    calls: () => (existsSync(log) ? readFileSync(log, "utf8").split("\n").filter(Boolean) : []),
    sleep: (s) => writeFileSync(sleepFile, String(s)),
    cleanup: () => rmSync(dir, { recursive: true, force: true }),
  };
}

export type Started = {
  fx: Fixture;
  server: RunningServer;
  port: number;
  url: string;
  /** Authenticated POST with the right Host/Origin. */
  post(path: string, body: unknown): Promise<Response>;
  get(path: string, headers?: Record<string, string>): Promise<Response>;
  stop(): Promise<void>;
};

export async function start(
  extra: Partial<ServerOptions> = {},
  setup: (fx: Fixture) => void = () => {},
): Promise<Started> {
  const fx = fixture();
  setup(fx);
  const server = await createServer({
    dots: fx.fake,
    port: 0,
    token: TOKEN,
    version: VERSION,
    base: ["--home", fx.home, "--offline"],
    staticRoot: fx.staticRoot,
    prefetch: false,
    watch: false,
    ...extra,
  });
  await server.watching;
  const url = `http://127.0.0.1:${server.port}`;
  const auth = { authorization: `Bearer ${TOKEN}` };
  return {
    fx,
    server,
    port: server.port,
    url,
    post: (path, body) =>
      fetch(url + path, {
        method: "POST",
        headers: { ...auth, "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    get: (path, headers = {}) => fetch(url + path, { headers }),
    stop: async () => {
      await server.stop();
      fx.cleanup();
    },
  };
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Connect a WebSocket and collect its messages. */
export async function connect(port: number, token = TOKEN) {
  const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`, [`dots.${token}`]);
  const messages: any[] = [];
  ws.onmessage = (e) => messages.push(JSON.parse(String(e.data)));
  await new Promise<void>((res, rej) => {
    ws.onopen = () => res();
    ws.onerror = () => rej(new Error("websocket refused"));
  });
  return { ws, messages };
}

export async function until(cond: () => boolean, ms = 3000) {
  const end = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > end) throw new Error("timed out");
    await sleep(10);
  }
}
