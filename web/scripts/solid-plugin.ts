// Bun plugin that compiles Solid JSX (and strips TypeScript) with Babel.
//
// `bun-plugin-solid` 1.0.0 is not used: it hands `.tsx` files to the
// TypeScript preset without enabling JSX, so any `.tsx` with JSX fails to
// parse, and it has no default export for `bunfig.toml`.
import { transformAsync } from "@babel/core";
// @ts-expect-error - no types
import typescript from "@babel/preset-typescript";
// @ts-expect-error - no types
import solid from "babel-preset-solid";

export const solidPlugin: Bun.BunPlugin = {
  name: "solid",
  setup(build) {
    build.onLoad({ filter: /\.[jt]sx$/ }, async ({ path }) => {
      const result = await transformAsync(await Bun.file(path).text(), {
        filename: path,
        presets: [solid, [typescript, { isTSX: true, allExtensions: true }]],
        sourceMaps: "inline",
      });
      return { contents: result?.code ?? "", loader: "js" };
    });
  },
};

export default solidPlugin;
