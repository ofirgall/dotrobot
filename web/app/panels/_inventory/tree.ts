// The category folder tree of packages and bundles, derived from repo-relative paths.
//
// Pure functions of a `status --all` report: panels wrap them in `createMemo`, so the tree is
// rebuilt only when the report changes. Paths come from the `package-categories` change:
// `packages/<cat...>/<name>/...` and `bundles/<cat...>/<name>.toml`. An item without a path
// (installed but not in the repo: orphan, unmanaged) or sitting directly in `packages/` has the
// empty category and is listed beside the top-level folders.
import { needsAttention } from "../../lib/states.ts";
import type { StatusReport } from "../../lib/types.gen.ts";

type Data = StatusReport["data"];

/** One listed package or bundle. */
export type Entry = {
  kind: "package" | "bundle" | "unselected";
  name: string;
  /** Category folder as `a/b`, empty at the top level. */
  category: string;
  state?: string;
  /** Bundles only: whether it applies on this machine. */
  applies?: boolean;
  /** Whether it needs the user; never true for `unselected`. */
  attention: boolean;
};

export type FolderSummary = {
  name: string;
  /** Full folder path as `a/b`, the value of `?folder=`. */
  path: string;
  /** Entries below it, recursively (unselected included). */
  items: number;
  /** Entries below it needing attention, recursively (unselected never counted). */
  attention: number;
};

export type Folder = {
  path: string;
  subfolders: FolderSummary[];
  /** Entries directly in this folder, sorted by name. */
  items: Entry[];
};

export type Tree = {
  /** Every entry, in report order. */
  all: Entry[];
  /** Every folder by path; the root is the empty string. */
  folders: Map<string, Folder>;
  /** Whether any entry has a category. A repo without categories shows plain lists. */
  categorized: boolean;
};

/** Category of a repo-relative path: the folders between the kind's root and the item. */
export function categoryOf(path: string | null | undefined, name: string): string {
  if (!path) return "";
  const segs = path.split("/").filter(Boolean);
  if (segs.length < 2) return "";
  segs.shift(); // `packages` or `bundles`
  const at = segs.lastIndexOf(name);
  segs.length = at >= 0 ? at : segs.length - 1;
  // A bundle file is `<name>.toml`, which never equals the name: the last segment is dropped.
  return segs.join("/");
}

const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name);

/** Entries of the packages in a report: package-area items, then the unselected ones. */
export function packageEntries(data: Data): Entry[] {
  const out: Entry[] = [];
  for (const i of data.items ?? []) {
    if (i.area !== "packages") continue;
    out.push({
      kind: "package",
      name: i.name,
      category: categoryOf(i.path, i.name),
      state: i.state,
      attention: needsAttention(i.state),
    });
  }
  for (const u of data.unselected ?? []) {
    out.push({ kind: "unselected", name: u.name, category: categoryOf(u.path, u.name), attention: false });
  }
  return out;
}

export function bundleEntries(data: Data): Entry[] {
  return (data.bundles ?? []).map((b) => ({
    kind: "bundle",
    name: b.name,
    category: categoryOf(b.path, b.name),
    applies: b.applies,
    attention: false,
  }));
}

/** Build the folder tree of entries. */
export function buildTree(all: Entry[]): Tree {
  const items = new Map<string, Entry[]>([["", []]]);
  const totals = new Map<string, { items: number; attention: number }>();
  const children = new Map<string, Set<string>>([["", new Set()]]);
  for (const e of all) {
    (items.get(e.category) ?? items.set(e.category, []).get(e.category)!).push(e);
    // Count the entry in its folder and every ancestor, and register each folder under its parent.
    const segs = e.category ? e.category.split("/") : [];
    for (let n = 1; n <= segs.length; n++) {
      const path = segs.slice(0, n).join("/");
      const parent = segs.slice(0, n - 1).join("/");
      (children.get(parent) ?? children.set(parent, new Set()).get(parent)!).add(path);
      if (!children.has(path)) children.set(path, new Set());
      const t = totals.get(path) ?? totals.set(path, { items: 0, attention: 0 }).get(path)!;
      t.items++;
      if (e.attention) t.attention++;
    }
  }
  const folders = new Map<string, Folder>();
  for (const [path, kids] of children) {
    folders.set(path, {
      path,
      subfolders: [...kids]
        .map((p) => ({ name: p.slice(p.lastIndexOf("/") + 1), path: p, ...totals.get(p)! }))
        .sort(byName),
      items: (items.get(path) ?? []).slice().sort(byName),
    });
  }
  return { all, folders, categorized: all.some((e) => e.category !== "") };
}

export const packageTree = (data: Data): Tree => buildTree(packageEntries(data));
export const bundleTree = (data: Data): Tree => buildTree(bundleEntries(data));
