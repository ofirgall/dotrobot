import { A } from "@solidjs/router";
import { For, Show } from "solid-js";
import type { FolderSummary } from "./tree.ts";

/** Folder rows of an inventory list: name, item count and, when not zero, the attention count. */
export function FolderRows(props: { folders: FolderSummary[]; href: (path: string) => string; noun: [string, string] }) {
  return (
    <ul class="rows folder-rows">
      <For each={props.folders}>
        {(f) => (
          <li class="row">
            <A href={props.href(f.path)}>{f.name}</A>
            <span class="muted">{f.items} {f.items === 1 ? props.noun[0] : props.noun[1]}</span>
            <Show when={f.attention > 0}>
              <span class="folder-attention tone-warn">{f.attention} need attention</span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}
