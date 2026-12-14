// The plan dialog (design R5): shows what a run would do, asks, then starts the run. The client
// opens `/runs/<id>` itself when the run starts (`onOwnRunStarted`, see Shell.tsx).
import { A } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onMount, Show, type JSX } from "solid-js";
import { ApiFailure, query, startRun as realStart } from "../lib/api.ts";
import { failed, type ReportError } from "../lib/report.ts";
import type { OutdatedReport, PlanReport } from "../lib/types.gen.ts";
import { planGroups } from "../panels/_inventory/ApplyDialog.tsx";
import { ErrorSentence } from "../ui/ErrorSentence.tsx";

export type PlanKind = "apply" | "upgrade";

/** The argv the confirm button starts. `upgrade` never takes `--yes` (it does not ask). */
export function planArgv(kind: PlanKind, targets: readonly string[], withSudo: boolean): string[] {
  const sudo = withSudo ? ["--with-sudo"] : [];
  return kind === "apply"
    ? ["apply", ...targets, "--yes", ...sudo]
    : ["upgrade", ...(targets.length ? targets : ["--all"]), ...sudo];
}

type Row = { cells: string[]; sudo: boolean };
type Group = { title: string; rows: Row[] };

/** The apply plan's groups with each package step marked when a plain `apply` would skip it. */
function applyGroups(d: PlanReport["data"]): Group[] {
  return planGroups(d).map((g) => ({
    title: g.title,
    rows: g.rows.map((r, i) => ({ cells: r.cells, sudo: g.title === "Packages" && !!d.steps[i]?.sudo })),
  }));
}

function upgradeGroups(d: OutdatedReport["data"]): Group[] {
  const rows = (d.packages ?? [])
    .filter((p) => p.state === "outdated")
    .map((p) => ({ cells: [p.package, p.provider, `${p.installed} → ${p.latest ?? "latest"}`], sudo: false }));
  return rows.length ? [{ title: "Packages", rows }] : [];
}

function Notice(props: { title: string; children: JSX.Element; onClose: () => void }) {
  let close: HTMLButtonElement | undefined;
  onMount(() => close?.focus());
  return (
    <div class="backdrop">
      <div class="dialog plan-dialog" role="dialog" aria-modal="true" aria-label={props.title} onKeyDown={(e) => e.key === "Escape" && props.onClose()}>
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
 * Shows the fresh plan, then on confirm starts the run exactly once. Render it only while open.
 * Apply reads `plan <targets>`; `dots upgrade` has no preview, so upgrade lists `outdated`.
 * `startRun` is injectable for tests.
 */
export function PlanDialog(props: {
  kind: PlanKind;
  targets: string[];
  onClose: () => void;
  startRun?: (argv: readonly string[]) => Promise<{ runId: string }>;
}) {
  const isApply = props.kind === "apply";
  const q = isApply ? query<PlanReport>(["plan", ...props.targets]) : query<OutdatedReport>(["outdated", ...props.targets]);
  const [fresh, setFresh] = createSignal(false);
  const [changed, setChanged] = createSignal(false);
  const [withSudo, setWithSudo] = createSignal(false);
  const [running, setRunning] = createSignal(false);
  const [failure, setFailure] = createSignal<ApiFailure>();
  let started = false;
  void q.refresh().finally(() => setFresh(true));

  const errors = () => (q() && failed(q()!.report) ? (q()!.report.errors as ReportError[]) : []);
  const groups = createMemo<Group[]>(() => {
    const d = q()?.report.data as unknown;
    if (!d || errors().length) return [];
    return isApply ? applyGroups(d as PlanReport["data"]) : upgradeGroups(d as OutdatedReport["data"]);
  });
  const hasSudo = createMemo(() => groups().some((g) => g.rows.some((r) => r.sudo)));
  const empty = () => !!q() && groups().length === 0;
  // The step list as one string: a refetch that lands with a different one means the plan changed.
  const signature = createMemo(() => JSON.stringify(groups().map((g) => [g.title, g.rows.map((r) => r.cells)])));
  let baseline: string | undefined;
  createEffect(() => {
    const sig = signature();
    if (!fresh() || !q()) return;
    if (baseline !== undefined && sig !== baseline) setChanged(true);
    baseline = sig;
  });
  const busyLoading = () => !fresh() || q.loading;

  async function confirm() {
    if (started || busyLoading()) return;
    started = true;
    setRunning(true);
    try {
      await (props.startRun ?? realStart)(planArgv(props.kind, props.targets, withSudo()));
      props.onClose();
    } catch (e) {
      setFailure(e instanceof ApiFailure ? e : new ApiFailure("unreachable", String((e as Error)?.message ?? e)));
      setRunning(false);
      started = false;
    }
  }

  const what = () => (props.targets.length ? props.targets.join(", ") : isApply ? "everything" : "all packages");
  const title = () => (isApply ? `Apply ${what()}` : `Upgrade ${what()}`);
  return (
    <>
      <Show when={failure()}>
        {(f) => (
          <Notice title={title()} onClose={() => setFailure(undefined)}>
            <Show when={f().code === "busy"} fallback={<ErrorSentence message={f().message} code={f().code} />}>
              <p>A run is active. An action is running; try again when it has finished.</p>
              <Show when={f().runId}>{(rid) => <p><A href={`/runs/${rid()}`} onClick={props.onClose}>Open the running run</A></p>}</Show>
            </Show>
          </Notice>
        )}
      </Show>
      <Show when={!failure()}>
        <Show when={fresh() && (q() || q.error)} fallback={<Notice title={title()} onClose={props.onClose}><p class="muted">Loading the plan…</p></Notice>}>
          <Show when={!(q.error && !q())} fallback={<Notice title={title()} onClose={props.onClose}><ErrorSentence message={q.error!.message} code={q.error!.code} /></Notice>}>
            <Show when={errors().length === 0} fallback={
              <Notice title={title()} onClose={props.onClose}>
                <For each={errors()}>{(e) => <ErrorSentence message={e.message} code={e.code} hint={e.hint} provenance={e.provenance} />}</For>
              </Notice>
            }>
              <Show when={!empty()} fallback={
                <Notice title={title()} onClose={props.onClose}>
                  <p>{isApply ? "Everything is already applied" : "Everything is up to date"}</p>
                  <Show when={isApply}><p class="muted">Nothing to apply.</p></Show>
                </Notice>
              }>
                <PlanQuestion
                  title={`${title()}?`}
                  yes={running() ? (isApply ? "Applying…" : "Upgrading…") : isApply ? "Apply" : "Upgrade"}
                  disabled={busyLoading() || running()}
                  onYes={() => void confirm()}
                  onNo={props.onClose}
                >
                  <Show when={!isApply}>
                    <p class="muted">dots upgrade has no preview: this lists what is outdated now, and the upgrade does not ask again.</p>
                  </Show>
                  <Show when={changed()}><p class="plan-changed" role="status">The plan changed</p></Show>
                  <Show when={q.loading}><p class="muted" role="status">Refreshing the plan…</p></Show>
                  <For each={groups()}>
                    {(g) => (
                      <section class="plan-group" aria-label={g.title}>
                        <h3>{g.title} <span class="count">{g.rows.length}</span></h3>
                        <ul class="rows">
                          <For each={g.rows}>
                            {(r) => (
                              <li class="row" classList={{ "needs-sudo": r.sudo }}>
                                <For each={r.cells.filter(Boolean)}>{(c, i) => <span classList={{ muted: i() > 1 }}>{c}</span>}</For>
                                <Show when={r.sudo}><span class="sudo-mark" title="Needs sudo">sudo</span></Show>
                              </li>
                            )}
                          </For>
                        </ul>
                      </section>
                    )}
                  </For>
                  <Show when={hasSudo() || !isApply}>
                    <label class="include-sudo">
                      <input type="checkbox" checked={withSudo()} onChange={(e) => setWithSudo(e.currentTarget.checked)} />{" "}
                      Include steps that need sudo
                    </label>
                    <Show when={isApply && !withSudo()}><p class="muted">Steps marked sudo are left out; the run shows the command to run them in a terminal.</p></Show>
                  </Show>
                </PlanQuestion>
              </Show>
            </Show>
          </Show>
        </Show>
      </Show>
    </>
  );
}

/** ConfirmDialog with a confirm button that can be disabled. "No" has the focus; Escape cancels. */
function PlanQuestion(props: { title: string; yes: string; disabled: boolean; children: JSX.Element; onYes: () => void; onNo: () => void }) {
  let no: HTMLButtonElement | undefined;
  onMount(() => no?.focus());
  return (
    <div class="backdrop">
      <div class="dialog plan-dialog" role="alertdialog" aria-modal="true" aria-label={props.title} onKeyDown={(e) => e.key === "Escape" && props.onNo()}>
        <h2>{props.title}</h2>
        <div class="dialog-body">{props.children}</div>
        <div class="dialog-actions">
          <button type="button" disabled={props.disabled} onClick={props.onYes}>{props.yes}</button>
          <button type="button" class="default" ref={no} onClick={props.onNo}>No</button>
        </div>
      </div>
    </div>
  );
}
