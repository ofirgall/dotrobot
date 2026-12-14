// Age of data, as the age stamp shows it.

/** Data older than this is shown as stale even when the server did not say so. */
export const STALE_AFTER_MS = 10 * 60 * 1000;

const UNITS: [number, string][] = [
  [24 * 60 * 60 * 1000, "day"],
  [60 * 60 * 1000, "hour"],
  [60 * 1000, "min"],
];

/** "just now", "3 min ago", "2 hours ago". */
export function ago(fetchedAt: number, now: number): string {
  const d = Math.max(0, now - fetchedAt);
  if (d < 60 * 1000) return "just now";
  for (const [size, unit] of UNITS) {
    if (d >= size) {
      const n = Math.floor(d / size);
      return `${n} ${unit}${unit !== "min" && n !== 1 ? "s" : ""} ago`;
    }
  }
  return "just now";
}

export type Age = { text: string; stale: boolean };

/** The age of an answer: its text, and whether to style it as stale (server said so, or too old). */
export function ageOf(a: { fetchedAt: number; stale: boolean }, now: number): Age {
  return { text: ago(a.fetchedAt, now), stale: a.stale || now - a.fetchedAt > STALE_AFTER_MS };
}
