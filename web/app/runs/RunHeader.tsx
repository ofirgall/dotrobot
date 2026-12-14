// The shell header (design R7): Apply, Upgrade and the active-run chip, plus the tab title.
import { A, useLocation } from "@solidjs/router";
import { createEffect, createSignal, on, onCleanup, onMount, Show, untrack } from "solid-js";
import { client } from "../lib/api.ts";
import { PlanDialog, type PlanKind } from "./PlanDialog.tsx";

/** How long a finished run's result stays in the tab title when the user stays on the page. */
export const TITLE_HOLD_MS = 30_000;

export type TitleRun = { command: string; done: number; total: number; exit?: number };

/**
 * The tab title: `▶ 7/23 apply — dots` while running; `✓ apply — dots` on success, `✗` on a
 * failure and `■` when stopped (exit 130, interrupted).
 */
export function runTitle(base: string, run: TitleRun | undefined): string {
  if (!run) return base;
  if (run.exit === undefined) return `▶ ${run.done}/${run.total} ${run.command} — ${base}`;
  return `${run.exit === 0 ? "✓" : run.exit === 130 ? "■" : "✗"} ${run.command} — ${base}`;
}

/** `dots apply x --yes` -> `apply` */
const verbOf = (commandLine: string) => commandLine.replace(/^dots\s+/, "").split(" ")[0] ?? commandLine;

type Active = { runId: string; commandLine: string };

export function RunHeader() {
  const [dialog, setDialog] = createSignal<PlanKind>();
  const [active, setActive] = createSignal<Active>();
  const [ended, setEnded] = createSignal<{ runId: string; command: string; exit: number }>();
  const location = useLocation();
  const base = document.title || "dots";
  let hold: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    client.activeRun().then(
      (a) => {
        if (a && !(client.lastRun()?.runId === a.runId && !client.lastRun()?.running)) {
          setActive({ runId: a.runId, commandLine: `dots ${a.argv.join(" ")}` });
          // A run that began before this page loaded: replay it so the title has its progress.
          client.attach(a.runId);
        }
      },
      () => {},
    );
  });

  // Follow the `run` messages through `lastRun` (started -> active, finished -> not).
  createEffect(() => {
    const r = client.lastRun();
    if (!r) return;
    if (r.running) {
      clearTimeout(hold);
      setEnded(undefined);
      setActive({ runId: r.runId, commandLine: r.commandLine });
    } else if (untrack(active)?.runId === r.runId || r.exit !== undefined) {
      setActive(undefined);
      setEnded({ runId: r.runId, command: verbOf(r.commandLine), exit: r.exit ?? 1 });
      clearTimeout(hold);
      hold = setTimeout(() => setEnded(undefined), TITLE_HOLD_MS);
    }
  });
  // Leaving the finished run's page puts the normal title back.
  createEffect(
    on(
      () => location.pathname,
      (path) => {
        const e = ended();
        if (e && path !== `/runs/${encodeURIComponent(e.runId)}` && path !== `/runs/${e.runId}`) setEnded(undefined);
      },
      { defer: true },
    ),
  );

  createEffect(() => {
    const a = active();
    const e = ended();
    if (a) {
      const phases = Object.values(client.runState(a.runId)().phases);
      const done = phases.reduce((n, p) => n + (p?.done ?? 0), 0);
      const total = phases.reduce((n, p) => n + (p?.total ?? 0), 0);
      document.title = runTitle(base, { command: verbOf(a.commandLine), done, total });
    } else document.title = runTitle(base, e && { command: e.command, done: 0, total: 0, exit: e.exit });
  });
  onCleanup(() => {
    clearTimeout(hold);
    document.title = base;
  });

  const busy = () => !!active();
  return (
    <header class="run-header">
      <Show when={active()}>
        {(a) => (
          <A class="chip run-chip" href={`/runs/${encodeURIComponent(a().runId)}`} title="A run is active">
            <span aria-hidden="true">▶</span> <code>{a().commandLine}</code>
          </A>
        )}
      </Show>
      <button type="button" disabled={busy()} title={busy() ? "A run is active" : undefined} onClick={() => setDialog("apply")}>Apply</button>
      <button type="button" disabled={busy()} title={busy() ? "A run is active" : undefined} onClick={() => setDialog("upgrade")}>Upgrade</button>
      <Show when={dialog()}>{(kind) => <PlanDialog kind={kind()} targets={[]} onClose={() => setDialog(undefined)} />}</Show>
    </header>
  );
}
