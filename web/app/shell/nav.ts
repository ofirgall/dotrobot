// Navigation as data: built from the registry, so a panel appears in the nav, the routes and the
// 1-9 shortcuts by being registered once.
import { failed } from "../lib/report.ts";
import type { StatusAll } from "../lib/types.gen.ts";
import type { PanelDef } from "../panels/registry.ts";

export type NavItem = { id: PanelDef["id"]; title: string; path: string; order: number; count: number };

/**
 * Nav entries in order. `count` is the panel's attention count (0 when status could not be read).
 * `ok: false` alone is not a failure: `status` exits 2 with all its data whenever something needs attention.
 */
export function buildNav(panels: readonly PanelDef[], status: StatusAll | undefined): NavItem[] {
  return [...panels]
    .sort((a, b) => a.order - b.order)
    .map((p) => ({
      id: p.id,
      title: p.title,
      path: p.path,
      order: p.order,
      count: status && !failed(status) ? p.attention(status) : 0,
    }));
}

/** The panel an address belongs to: its path, or anything under `path/`. */
export function panelAt(panels: readonly PanelDef[], pathname: string): PanelDef | undefined {
  const p = pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  return panels.find((d) => (d.path === "/" ? p === "/" : p === d.path || p.startsWith(`${d.path}/`)));
}

/** The panel behind a 1-9 key. */
export function panelForKey(panels: readonly PanelDef[], key: string): PanelDef | undefined {
  return /^[1-9]$/.test(key) ? panels.find((p) => p.order === Number(key)) : undefined;
}
