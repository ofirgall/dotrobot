import { createSignal } from "solid-js";

const [now, setNow] = createSignal(Date.now());
let ticking = false;

/** The current time, refreshed every 30 s so "3 min ago" keeps counting. */
export function useNow() {
  if (!ticking) {
    ticking = true;
    setInterval(() => setNow(Date.now()), 30_000);
  }
  return now;
}
