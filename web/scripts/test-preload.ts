// `bun test` resolves solid-js to its server build, where signals and effects do not react.
// Point the three entry points at the browser builds, as the bundler does, so tests of
// reactive code see real reactivity.
import { mock } from "bun:test";
import { join } from "node:path";

const root = join(import.meta.dir, "..", "node_modules", "solid-js");
const browser: Record<string, string> = {
  "solid-js": join(root, "dist", "solid.js"),
  "solid-js/store": join(root, "store", "dist", "store.js"),
  "solid-js/web": join(root, "web", "dist", "web.js"),
};

for (const [name, path] of Object.entries(browser)) mock.module(name, () => import(path));
