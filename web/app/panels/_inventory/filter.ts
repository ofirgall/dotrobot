// The filter box of the Packages and Bundles views (pure).
import type { Entry, FolderSummary, Tree } from "./tree.ts";

export type FilterResult = {
  /** Matching entries anywhere below the folder, each carrying its category. */
  items: Entry[];
  /** Matching folders anywhere below the folder (by their own name). */
  folders: FolderSummary[];
};

const within = (folder: string, path: string) => folder === "" || path === folder || path.startsWith(folder + "/");

/**
 * Case-insensitive substring match on item names and folder names strictly below `folder`
 * (`""` is the top), as one flat list. An empty query matches nothing.
 */
export function filterTree(tree: Tree, folder: string, query: string): FilterResult {
  const q = query.trim().toLowerCase();
  if (!q) return { items: [], folders: [] };
  const items = tree.all
    .filter((e) => within(folder, e.category) && e.name.toLowerCase().includes(q))
    .sort((a, b) => a.name.localeCompare(b.name));
  const folders: FolderSummary[] = [];
  for (const f of tree.folders.values()) {
    for (const s of f.subfolders) {
      if (s.path !== folder && within(folder, s.path) && s.name.toLowerCase().includes(q)) folders.push(s);
    }
  }
  folders.sort((a, b) => a.path.localeCompare(b.path));
  return { items, folders };
}
