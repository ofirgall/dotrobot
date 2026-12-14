// Pure window math of WindowedList.

const MAX_BIT = 13; // wl-r8192 and below cover up to 16383 rows of spacer per side

/** The powers of two (as class suffixes) that sum to `n` rows. */
export function spacerBlocks(n: number): number[] {
  const out: number[] = [];
  for (let b = MAX_BIT; b >= 0; b--) {
    const size = 2 ** b;
    while (n >= size) {
      out.push(size);
      n -= size;
    }
  }
  return out;
}

/** The index range `[start, end)` to render for a scroll position. */
export function windowRange(total: number, scrollTop: number, rowPx: number, viewportPx: number, overscan: number) {
  const first = Math.floor(scrollTop / rowPx);
  const visible = Math.ceil(viewportPx / rowPx);
  return { start: Math.max(0, first - overscan), end: Math.min(total, first + visible + overscan) };
}

