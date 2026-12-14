// What the Packages view lists, as sections (pure). Built on the shared folder tree.
import { urgency } from "../../lib/states.ts";
import type { Entry, Folder, Tree } from "../_inventory/tree.ts";

export type Section = { id: string; title: string; items: Entry[]; dimmed?: boolean };

export const entryKey = (e: Entry) => `${e.kind}:${e.name}`;

export function stateTitle(word: string): string {
  return word === "ok" ? "Up to date" : word;
}

/**
 * Sections for a set of entries: "Needs attention" first, then one section per state (most urgent
 * first), then "Not used on this machine". `attention` and `unused` may come from a wider scope
 * than `rest` (the top level lists attention and unused packages from every folder).
 */
export function sectionsOf(attention: Entry[], rest: Entry[], unused: Entry[]): Section[] {
  const byName = (a: Entry, b: Entry) => a.name.localeCompare(b.name);
  const out: Section[] = [];
  if (attention.length) out.push({ id: "attention", title: "Needs attention", items: attention.slice().sort(byName) });
  const states = new Map<string, Entry[]>();
  for (const e of rest) {
    const w = e.state ?? "unknown";
    (states.get(w) ?? states.set(w, []).get(w)!).push(e);
  }
  for (const w of [...states.keys()].sort((a, b) => urgency(a) - urgency(b) || a.localeCompare(b))) {
    out.push({ id: `state-${w}`, title: stateTitle(w), items: states.get(w)!.slice().sort(byName) });
  }
  if (unused.length) out.push({ id: "unused", title: "Not used on this machine", items: unused.slice().sort(byName), dimmed: true });
  return out;
}

const listed = (e: Entry) => e.kind === "package" && !e.attention;

/** The top level: attention and unused packages from every folder, plus the packages beside the folders. */
export function topSections(tree: Tree): Section[] {
  const root = tree.folders.get("") ?? { items: [] as Entry[] };
  return sectionsOf(
    tree.all.filter((e) => e.attention),
    root.items.filter(listed),
    tree.all.filter((e) => e.kind === "unselected"),
  );
}

/** One folder: its own items. */
export function folderSections(folder: Folder): Section[] {
  return sectionsOf(
    folder.items.filter((e) => e.attention),
    folder.items.filter(listed),
    folder.items.filter((e) => e.kind === "unselected"),
  );
}
