// Builds dist/: index.html + assets (the app) and server.js (the server, with
// every dependency bundled, so nothing is installed at run time).
import solidPlugin from "./solid-plugin.ts";
import { rm } from "node:fs/promises";
import { join } from "node:path";

const web = join(import.meta.dir, "..");
const dist = join(web, "dist");

async function bundle(config: Bun.BuildConfig) {
  const result = await Bun.build(config);
  if (!result.success) {
    for (const log of result.logs) console.error(String(log));
    process.exit(1);
  }
}

await rm(dist, { recursive: true, force: true });

await bundle({
  entrypoints: [join(web, "app", "index.html")],
  outdir: dist,
  plugins: [solidPlugin],
  minify: true,
  splitting: true,
  // Absolute asset URLs: a deep link such as /packages/ripgrep must not load ./chunk-*.js from /packages/.
  publicPath: "/",
});

await bundle({
  entrypoints: [join(web, "server", "main.ts")],
  outdir: dist,
  naming: "server.js",
  target: "bun",
  minify: true,
});
