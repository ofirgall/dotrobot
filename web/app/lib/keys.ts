// Keyboard helpers shared by the shell and the list block.

/** True when the key press happens in something the user types into. */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as { tagName?: string; isContentEditable?: boolean } | null;
  if (!el?.tagName) return false;
  return el.isContentEditable === true || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
}

/** The key after `current` moved by `delta`, clamped to the ends; the first key when there is no current. */
export function stepKey(keys: readonly string[], current: string | undefined, delta: number): string | undefined {
  if (keys.length === 0) return undefined;
  const i = current === undefined ? -1 : keys.indexOf(current);
  if (i < 0) return keys[delta < 0 ? keys.length - 1 : 0];
  return keys[Math.min(keys.length - 1, Math.max(0, i + delta))];
}
