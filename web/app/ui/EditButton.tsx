import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { client as pageClient, type Client, type EditTarget } from "../lib/api.ts";

/**
 * Edit entry point (web-editor E7). The main button does the default (`[web] edit`); the small
 * toggle opens a menu with both modes. Escape or a click elsewhere closes the menu.
 */
export function EditButton(props: { target: EditTarget; kind?: string; /** Tests pass their own. */ client?: Client }) {
  const client = props.client ?? pageClient;
  const [open, setOpen] = createSignal(false);
  let root: HTMLSpanElement | undefined;
  const away = (e: MouseEvent) => {
    if (root && !root.contains(e.target as Node)) setOpen(false);
  };
  onMount(() => {
    void client.loadEditDefault();
    document.addEventListener("click", away);
  });
  onCleanup(() => document.removeEventListener("click", away));
  const pick = (mode?: "here" | "external") => {
    setOpen(false);
    void client.openEditor(props.target, mode);
  };
  return (
    <span
      class="edit-button"
      ref={root}
      onKeyDown={(e) => {
        if (e.key === "Escape" && open()) {
          e.stopPropagation();
          setOpen(false);
        }
      }}
    >
      <button type="button" class="edit-main" onClick={() => pick()}>
        {client.editDefault() === "external" ? "Open in editor" : "Edit"}
      </button>
      <button
        type="button"
        class="edit-toggle"
        aria-haspopup="menu"
        aria-expanded={open()}
        aria-label={`Edit options for ${props.target}`}
        onClick={() => setOpen(!open())}
      >
        ▾
      </button>
      <Show when={open()}>
        <div class="edit-menu" role="menu">
          <button type="button" role="menuitem" onClick={() => pick("here")}>Edit here</button>
          <button type="button" role="menuitem" onClick={() => pick("external")}>Open in editor</button>
        </div>
      </Show>
    </span>
  );
}
