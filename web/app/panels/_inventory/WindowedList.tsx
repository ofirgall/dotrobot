import { createEffect, createMemo, createSignal, For, type JSX } from "solid-js";
import { stepKey } from "../../lib/keys.ts";
import { spacerBlocks, windowRange } from "./window.ts";

// Windowed list: only the rows near the viewport are in the DOM.
//
// The CSP is `style-src 'self'`, and the app test requires that no element carries a `style`
// attribute, so spacer heights cannot be set from JS. Instead every row has a fixed height (CSS
// `--wl-row`) and the space above and below the window is built from empty blocks whose heights
// are whole powers of two of rows (classes `wl-r1`, `wl-r2`, `wl-r4`, ... in app.css): any number
// of rows is its binary decomposition, at most ~13 blocks. Exact, and no inline style.
//
// Keyboard: arrows or j/k, Home/End and Enter work over the whole list, not just the window; the
// active row is scrolled into the window before it is rendered (`aria-activedescendant`).

const ROW_PX = 28; // keep in step with `--wl-row` in app.css; a measured row wins

export function WindowedList<T>(props: {
  label: string;
  items: T[];
  itemKey: (item: T) => string;
  row: (item: T) => JSX.Element;
  onActivate?: (item: T) => void;
  /** Rows assumed visible when the viewport has no layout yet (tests, first paint). */
  viewportRows?: number;
  overscan?: number;
}) {
  const [active, setActive] = createSignal<string>();
  const [scrollTop, setScrollTop] = createSignal(0);
  const [viewportPx, setViewportPx] = createSignal(0);
  const [rowPx, setRowPx] = createSignal(ROW_PX);
  const overscan = () => props.overscan ?? 5;
  const keys = createMemo(() => props.items.map(props.itemKey));
  const id = (k: string) => `row-${k}`;
  let root: HTMLDivElement | undefined;

  const range = createMemo(() =>
    windowRange(
      props.items.length,
      scrollTop(),
      rowPx(),
      viewportPx() || (props.viewportRows ?? 20) * rowPx(),
      overscan(),
    ),
  );
  const shown = createMemo(() => props.items.slice(range().start, range().end));
  const above = () => spacerBlocks(range().start);
  const below = () => spacerBlocks(props.items.length - range().end);

  function measure() {
    if (!root) return;
    if (root.clientHeight) setViewportPx(root.clientHeight);
    const row = root.querySelector<HTMLElement>(".wl-row");
    if (row?.offsetHeight) setRowPx(row.offsetHeight);
  }
  createEffect(() => {
    shown();
    queueMicrotask(measure);
  });

  /** Make the row at `index` visible by scrolling the viewport (and the window with it). */
  function reveal(index: number) {
    if (!root) return;
    const h = viewportPx() || (props.viewportRows ?? 20) * rowPx();
    const top = index * rowPx();
    let next = scrollTop();
    if (top < next) next = top;
    else if (top + rowPx() > next + h) next = top + rowPx() - h;
    if (next !== scrollTop()) {
      root.scrollTop = next;
      setScrollTop(next);
    }
  }

  function move(delta: number) {
    // Home/End jump to the ends even before anything is active (`stepKey` starts at the first row).
    const k = Number.isFinite(delta) ? stepKey(keys(), active(), delta) : keys()[delta < 0 ? 0 : keys().length - 1];
    if (k === undefined) return;
    setActive(k);
    reveal(keys().indexOf(k));
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "ArrowDown" || e.key === "j") (e.preventDefault(), move(1));
    else if (e.key === "ArrowUp" || e.key === "k") (e.preventDefault(), move(-1));
    else if (e.key === "PageDown") (e.preventDefault(), move(Math.max(1, Math.floor((viewportPx() || 560) / rowPx()) - 1)));
    else if (e.key === "PageUp") (e.preventDefault(), move(-Math.max(1, Math.floor((viewportPx() || 560) / rowPx()) - 1)));
    else if (e.key === "Home") (e.preventDefault(), move(-Infinity));
    else if (e.key === "End") (e.preventDefault(), move(Infinity));
    else if (e.key === "Enter") {
      const item = props.items.find((i) => props.itemKey(i) === active());
      if (item !== undefined) props.onActivate?.(item);
    }
  }

  return (
    <div
      ref={root}
      class="wl"
      role="listbox"
      aria-label={props.label}
      aria-rowcount={props.items.length}
      tabindex="0"
      aria-activedescendant={active() ? id(active()!) : undefined}
      onKeyDown={onKeyDown}
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
    >
      <div class="wl-spacer" aria-hidden="true">
        <For each={above()}>{(n) => <div class={`wl-r${n}`} />}</For>
      </div>
      <For each={shown()}>
        {(item, i) => {
          const k = props.itemKey(item);
          return (
            <div
              id={id(k)}
              role="option"
              class="row wl-row"
              classList={{ active: active() === k }}
              aria-selected={active() === k}
              aria-posinset={range().start + i() + 1}
              aria-setsize={props.items.length}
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
      <div class="wl-spacer" aria-hidden="true">
        <For each={below()}>{(n) => <div class={`wl-r${n}`} />}</For>
      </div>
    </div>
  );
}
