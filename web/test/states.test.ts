import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { needsAttention, STATES, stateInfo } from "../app/lib/states.ts";

const rust = (p: string) => readFileSync(join(import.meta.dir, "..", "..", "crates", p), "utf8");

// variant name -> word, from `State::word()` in blocks.rs
const words = new Map<string, string>(
  [...rust("dots-core/src/blocks.rs").matchAll(/State::(\w+) => "([a-z/-]+)",/g)].map((m) => [m[1]!, m[2]!]),
);
// variant name -> unicode symbol, from `state_symbol` in theme.rs
const symbols = new Map<string, string>(
  [...rust("dots-tui/src/theme.rs").matchAll(/State::(\w+) => \("([^"]+)", "\[/g)].map((m) => [m[1]!, m[2]!]),
);
// variant name -> tone, from `State::tone()` in blocks.rs
const tones = new Map<string, string>();
{
  const body = rust("dots-core/src/blocks.rs");
  const fn = body.slice(body.indexOf("pub const fn tone"), body.indexOf("/// Plan and diff markers"));
  for (const arm of fn.matchAll(/((?:State::\w+\s*\|?\s*)+)=>\s*Tone::(\w+)/g)) {
    for (const v of arm[1]!.matchAll(/State::(\w+)/g)) tones.set(v[1]!, arm[2]!.toLowerCase());
  }
}

describe("state vocabulary", () => {
  test("the Rust sources were parsed (23 states)", () => {
    expect(words.size).toBe(23);
    expect(symbols.size).toBe(23);
    expect(tones.size).toBe(23);
  });

  test("every state has a symbol and a word", () => {
    for (const [word, info] of Object.entries(STATES)) {
      expect(info.word).toBe(word as typeof info.word);
      expect(info.symbol.length).toBeGreaterThan(0);
    }
  });

  test("the words are exactly the terminal's", () => {
    expect(Object.keys(STATES).sort()).toEqual([...words.values()].sort());
  });

  test("symbols and tones match the terminal's for every state", () => {
    for (const [variant, word] of words) {
      const info = stateInfo(word);
      expect({ word, symbol: info.symbol }).toEqual({ word, symbol: symbols.get(variant)! });
      expect({ word, tone: info.tone }).toEqual({ word, tone: tones.get(variant)! as typeof info.tone });
    }
  });

  test("an unknown word reads as unknown rather than crashing", () => {
    expect(stateInfo("from-the-future")).toBe(STATES.unknown);
  });

  test("attention: warn and error states, but not pending", () => {
    expect(needsAttention("drift")).toBe(true);
    expect(needsAttention("missing")).toBe(true);
    expect(needsAttention("pending")).toBe(false);
    expect(needsAttention("ok")).toBe(false);
    expect(needsAttention("unmanaged")).toBe(false);
  });
});
