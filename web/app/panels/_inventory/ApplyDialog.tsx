import { createSignal, For, onMount, Show, type JSX } from "solid-js";
import { ApiFailure, query, run as realRun, type Finished } from "../../lib/api.ts";
import { failed, type ReportError } from "../../lib/report.ts";
import type { PlanReport } from "../../lib/types.gen.ts";
import { ConfirmDialog } from "../../ui/ConfirmDialog.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";

type Row = { cells: string[] };
type Group = { title: string; rows: Row[] };

/** The plan's changes grouped as the TUI plan view does: Packages, Files, Settings, Services, Shims, Hooks. */
export function planGroups(d: PlanReport["data"]): Group[] {
  const ver = (s: { from: string | null; to: string | null }) =>
    s.from && s.to ? `${s.from} → ${s.to}` : s.to ? s.to : s.from ? `${s.from} → latest` : "";
  const groups: Group[] = [
    { title: "Packages", rows: (d.steps ?? []).map((s) => ({ cells: [s.action, s.package, s.provider, ver(s), s.note ?? ""] })) },
    { title: "Files", rows: (d.files ?? []).map((f) => ({ cells: [f.kind, f.dst, f.package, f.detail] })) },
    { title: "Settings", rows: (d.settings ?? []).map((s) => ({ cells: [s.action, s.label, s.package, s.detail] })) },
    { title: "Services", rows: (d.services ?? []).map((s) => ({ cells: [s.action, s.name, s.package, s.detail] })) },
    { title: "Shims", rows: (d.shims ?? []).map((s) => ({ cells: [s.action, s.name, s.package] })) },
    { title: "Hooks that run", rows: (d.hooks ?? []).map((h) => ({ cells: [h.event.replace(/_/g, " "), h.package, h.command] })) },
  ];
  return groups.filter((g) => g.rows.length > 0);
}

/** A dialog with one Close button, for loading, errors and "Nothing to apply". Escape closes it. */
function Notice(props: { title: string; children: JSX.Element; onClose: () => void }) {
  let close: HTMLButtonElement | undefined;
  onMount(() => close?.focus());
  return (
    <div class="backdrop">
      <div class="dialog" role="dialog" aria-modal="true" aria-label={props.title} onKeyDown={(e) => e.key === "Escape" && props.onClose()}>
        <h2>{props.title}</h2>
        <div class="dialog-body">{props.children}</div>
        <div class="dialog-actions">
          <button type="button" class="default" ref={close} onClick={props.onClose}>Close</button>
        </div>
      </div>
    </div>
  );
}

/**
 * Shows the fresh plan for `name`, then on confirm runs `apply <name> --yes` exactly once.
 * Render it only while open. `run` is injectable for tests.
 */
export function ApplyDialog(props: {
  name: string;
  onClose: () => void;
  run?: (argv: readonly string[]) => Promise<Finished>;
}) {
  const plan = query<PlanReport>(["plan", props.name]);
  const [fresh, setFresh] = createSignal(false);
  const [running, setRunning] = createSignal(false);
  const [failure, setFailure] = createSignal<ApiFailure>();
  let started = false;
  // Read the plan now, not from the server cache.
  void plan.refresh().finally(() => setFresh(true));

  const errors = () => (plan() && failed(plan()!.report) ? (plan()!.report.errors as ReportError[]) : []);
  const data = () => plan()?.report.data;
  const groups = () => (data() ? planGroups(data()!) : []);
  const empty = () => !!data() && (data()!.empty || groups().length === 0);

  async function confirm() {
    if (started) return;
    started = true;
    setRunning(true);
    try {
      await (props.run ?? realRun)(["apply", props.name, "--yes"]);
      props.onClose();
    } catch (e) {
      setFailure(e instanceof ApiFailure ? e : new ApiFailure("unreachable", String((e as Error)?.message ?? e)));
      setRunning(false);
      started = false;
    }
  }

  const title = `Apply ${props.name}`;
  return (
    <>
      <Show when={failure()}>
        {(f) => (
          <Notice title={title} onClose={() => setFailure(undefined)}>
            <Show
              when={f().code === "busy"}
              fallback={<ErrorSentence message={f().message} code={f().code} />}
            >
              <p>An action is running. Try again when it has finished.</p>
            </Show>
          </Notice>
        )}
      </Show>
      <Show when={!failure()}>
        <Show
          when={fresh() && (plan() || plan.error)}
          fallback={<Notice title={title} onClose={props.onClose}><p class="muted">Loading the plan…</p></Notice>}
        >
          <Show when={!(plan.error && !plan())} fallback={
            <Notice title={title} onClose={props.onClose}>
              <ErrorSentence message={plan.error!.message} code={plan.error!.code} />
            </Notice>
          }>
            <Show when={errors().length === 0} fallback={
              <Notice title={title} onClose={props.onClose}>
                <For each={errors()}>{(e) => <ErrorSentence message={e.message} code={e.code} hint={e.hint} provenance={e.provenance} />}</For>
              </Notice>
            }>
              <Show when={!empty()} fallback={<Notice title={title} onClose={props.onClose}><p>Nothing to apply</p></Notice>}>
                <ConfirmDialog
                  title={`${title}?`}
                  yesLabel={running() ? "Applying…" : "Apply"}
                  noLabel="No"
                  onYes={() => void confirm()}
                  onNo={props.onClose}
                >
                  <For each={groups()}>
                    {(g) => (
                      <section class="plan-group" aria-label={g.title}>
                        <h3>{g.title} <span class="count">{g.rows.length}</span></h3>
                        <ul class="rows">
                          <For each={g.rows}>
                            {(r) => <li class="row"><For each={r.cells.filter(Boolean)}>{(c, i) => <span classList={{ muted: i() > 1 }}>{c}</span>}</For></li>}
                          </For>
                        </ul>
                      </section>
                    )}
                  </For>
                </ConfirmDialog>
              </Show>
            </Show>
          </Show>
        </Show>
      </Show>
    </>
  );
}
