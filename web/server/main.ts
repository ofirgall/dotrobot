// Minimal server: serves the built app. Routes, security and the API come with
// the server-core work (tasks group 4).
import { existsSync } from "node:fs";
import { join, normalize } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  args: Bun.argv.slice(2),
  options: { port: { type: "string" } },
  strict: false,
});

// In dist/ the app sits next to server.js; under `bun --hot server/main.ts` it
// is the build output one level up.
const here = import.meta.dir;
const root = existsSync(join(here, "index.html")) ? here : join(here, "..", "dist");

const server = Bun.serve({
  hostname: "127.0.0.1",
  port: Number(values.port ?? 0),
  async fetch(req) {
    const { pathname } = new URL(req.url);
    const path = normalize(join(root, pathname === "/" ? "index.html" : pathname));
    if (path.startsWith(root + "/")) {
      const file = Bun.file(path);
      if (await file.exists()) return new Response(file);
    }
    return new Response("not found", { status: 404 });
  },
});

console.error(`dots web: http://127.0.0.1:${server.port}`);
