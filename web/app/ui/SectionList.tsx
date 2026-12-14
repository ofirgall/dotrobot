import { createEffect, createSignal, For, type JSX } from "solid-js";
import { stepKey } from "../lib/keys.ts";

export type Section<T> = { id: string; title: string; items: T[] };

/**
 * Sections of rows with keyboard navigation: arrow keys or j/k move, Home/End jump, Enter
 * activates. One row is active at a time (`aria-activedescendant`); clicking a row activates it.
 */
export function SectionList<T>(props: {
  label: string;
  sections: Section<T>[];
  itemKey: (item: T) => string;
  row: (item: T) => JSX.Element;
  /** Called with the active row on Enter or click. */
  onActivate?: (item: T) => void;
}) {
  const [active, setActive] = createSignal<string>();
  const items = () => props.sections.flatMap((s) => s.items);
  const keys = () => items().map(props.itemKey);
  const id = (k: string) => `row-${k}`;
  let root: HTMLDivElement | undefined;

  createEffect(() => {
    const k = active();
    if (k) root?.querySelector(`[id="${CSS.escape(id(k))}"]`)?.scrollIntoView?.({ block: "nearest" });
  });

  function onKeyDown(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const move = (delta: number) => {
      e.preventDefault();
      setActive(stepKey(keys(), active(), delta));
    };
    if (e.key === "ArrowDown" || e.key === "j") move(1);
    else if (e.key === "ArrowUp" || e.key === "k") move(-1);
    else if (e.key === "Home") move(-Infinity);
    else if (e.key === "End") move(Infinity);
    else if (e.key === "Enter") {
      const item = items().find((i) => props.itemKey(i) === active());
      if (item !== undefined) props.onActivate?.(item);
    }
  }

  return (
    <div
      ref={root}
      class="section-list"
      role="listbox"
      aria-label={props.label}
      tabindex="0"
      aria-activedescendant={active() ? id(active()!) : undefined}
      onKeyDown={onKeyDown}
    >
      <For each={props.sections}>
        {(s) => (
          <section class="section" aria-label={s.title}>
            <h3>{s.title}</h3>
            <For each={s.items}>
              {(item) => {
                const k = props.itemKey(item);
                return (
                  <div
                    id={id(k)}
                    role="option"
                    class="row"
                    classList={{ active: active() === k }}
                    aria-selected={active() === k}
                    onClick={() => {
                      setActive(k);
                      props.onActivate?.(item);
                    }}
                  >
                    {props.row(item)}
                  </div>
                );
              }}
            </For>
          </section>
        )}
      </For>
    </div>
  );
}
