// The state vocabulary: one symbol and one word per state, never color alone.
//
// Mirrors the terminal. Words: `State::word()` in crates/dots-core/src/blocks.rs (identical to the
// JSON values). Symbols: `state_symbol` in crates/dots-tui/src/theme.rs (the unicode column).
// Tones: `State::tone()` in blocks.rs. test/states.test.ts checks all three against those files.
import type { StatusReport } from "./types.gen.ts";

/** Every state word a report can carry (generated from the schema). */
export type StateWord = NonNullable<StatusReport["data"]["items"]>[number]["state"];

export type Tone = "ok" | "warn" | "err" | "muted" | "info";

export type StateInfo = { symbol: string; word: StateWord; tone: Tone };

const state = (symbol: string, word: StateWord, tone: Tone): StateInfo => ({ symbol, word, tone });

export const STATES: Record<StateWord, StateInfo> = {
  ok: state("✓", "ok", "ok"),
  outdated: state("↑", "outdated", "warn"),
  missing: state("✗", "missing", "err"),
  drift: state("≠", "drift", "warn"),
  orphan: state("◌", "orphan", "muted"),
  unmanaged: state("?", "unmanaged", "muted"),
  excluded: state("⊖", "excluded", "muted"),
  "n/a": state("·", "n/a", "muted"),
  "pending-restart": state("↻", "pending-restart", "warn"),
  "blocked-by-policy": state("⊗", "blocked-by-policy", "err"),
  conflict: state("↯", "conflict", "err"),
  modified: state("✎", "modified", "warn"),
  stale: state("≈", "stale", "warn"),
  dangling: state("∅", "dangling", "err"),
  "foreign-entries": state("↯", "foreign-entries", "err"),
  tampered: state("‼", "tampered", "err"),
  pending: state("○", "pending", "warn"),
  done: state("●", "done", "ok"),
  skipped: state("⊘", "skipped", "muted"),
  auto: state("↺", "auto", "muted"),
  failed: state("✗", "failed", "err"),
  running: state("…", "running", "info"),
  unknown: state("?", "unknown", "muted"),
};

/** The info of a state word; a word this app does not know yet reads as `unknown`. */
export function stateInfo(word: string): StateInfo {
  return (STATES as Record<string, StateInfo>)[word] ?? STATES.unknown;
}

/**
 * Whether a state needs the user, as `Item::needs_attention` in crates/dots-cli/src/status.rs:
 * warn and error tones, except `pending` (a todo, listed on its own).
 */
export function needsAttention(word: string): boolean {
  const t = stateInfo(word).tone;
  return (t === "warn" || t === "err") && word !== "pending";
}

/** Sort key of a state, most urgent first: `urgency` in crates/dots-tui/src/panels/mod.rs. */
export function urgency(word: string): number {
  switch (word) {
    case "failed": case "missing": case "conflict": case "tampered": case "dangling":
    case "foreign-entries": case "blocked-by-policy":
      return 0;
    case "drift": case "modified": case "stale":
      return 1;
    case "pending-restart": case "pending":
      return 2;
    case "outdated":
      return 3;
    case "ok": case "done":
      return 5;
    case "auto": case "skipped":
      return 6;
    case "n/a": case "excluded":
      return 7;
    case "unmanaged": case "orphan":
      return 8;
    default:
      return 4;
  }
}
