// `on:` (not delegated) handlers: a delegated one makes this module call delegateEvents() on import, which throws when nav.test.ts imports every panel without a DOM.
import { createSignal, lazy, Show } from "solid-js";
import { client } from "../../lib/api.ts";
// Loaded when first opened: keeps the pages' own load light.
const PlanDialog = lazy(() => import("../../runs/PlanDialog.tsx").then((m) => ({ default: m.PlanDialog })));

/** "Apply this package/bundle": opens the plan dialog; disabled with a note while an action runs. */
export function ApplyButton(props: { name: string; kind: "package" | "bundle" }) {
  const [open, setOpen] = createSignal(false);
  const busy = () => client.lastRun()?.running === true;
  return (
    <div class="apply-action">
      <button type="button" disabled={busy()} on:click={() => setOpen(true)}>Apply this {props.kind}</button>
      <Show when={busy()}><span class="muted busy-note"> An action is running</span></Show>
      <Show when={open()}>
        <PlanDialog kind="apply" targets={[props.name]} onClose={() => setOpen(false)} />
      </Show>
    </div>
  );
}
