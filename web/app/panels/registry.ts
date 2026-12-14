// The panel registry (design D5): every view is listed here once; the navigation, the routes and
// the 1-9 shortcuts are built from it. A panel's change replaces its own folder
// (`panels/<id>/index.tsx` and `attention.ts`) and never edits this file.
import type { Component } from "solid-js";
import type { StatusAll } from "../lib/types.gen.ts";
import { attention as bundles } from "./bundles/attention.ts";
import { attention as files } from "./files/attention.ts";
import { attention as history } from "./history/attention.ts";
import { attention as home } from "./home/attention.ts";
import { attention as machine } from "./machine/attention.ts";
import { attention as overrides } from "./overrides/attention.ts";
import { attention as packages } from "./packages/attention.ts";
import { attention as sources } from "./sources/attention.ts";
import { attention as todo } from "./todo/attention.ts";

export type PanelDef = {
  id: "home" | "bundles" | "packages" | "files" | "todo"
    | "history" | "sources" | "machine" | "overrides";
  title: string;
  path: string;                       // "/packages"; sub-routes under path + "/*"
  order: number;                      // nav order, 1..9 (also the 1-9 keyboard shortcuts)
  attention: (s: StatusAll) => number; // computed from the shared `status --all` query
  component: () => Promise<{ default: Component }>; // lazy import of panels/<id>/index.tsx
};

export const PANELS: PanelDef[] = [
  { id: "home", title: "Home", path: "/", order: 1, attention: home, component: () => import("./home/index.tsx") },
  { id: "bundles", title: "Bundles", path: "/bundles", order: 2, attention: bundles, component: () => import("./bundles/index.tsx") },
  { id: "packages", title: "Packages", path: "/packages", order: 3, attention: packages, component: () => import("./packages/index.tsx") },
  { id: "files", title: "Files", path: "/files", order: 4, attention: files, component: () => import("./files/index.tsx") },
  { id: "todo", title: "Todo", path: "/todo", order: 5, attention: todo, component: () => import("./todo/index.tsx") },
  { id: "history", title: "History", path: "/history", order: 6, attention: history, component: () => import("./history/index.tsx") },
  { id: "sources", title: "Sources", path: "/sources", order: 7, attention: sources, component: () => import("./sources/index.tsx") },
  { id: "machine", title: "Machine", path: "/machine", order: 8, attention: machine, component: () => import("./machine/index.tsx") },
  { id: "overrides", title: "Overrides", path: "/overrides", order: 9, attention: overrides, component: () => import("./overrides/index.tsx") },
];
