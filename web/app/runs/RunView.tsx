// `/runs/<id>`: the live view of a run (design R6). Steps and output come from the pure reducer
// in model.ts through `client.runState(id)`; this file only draws them.
import { A, useParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { ApiFailure, client, commandLine } from "../lib/api.ts";
import type { RunSummary as RunMeta } from "../lib/wire.ts";
import { WindowedList } from "../panels/_inventory/WindowedList.tsx";
import { stripAnsi } from "./ansi.ts";
import { type RunState, type Step, type StepState } from "./model.ts";
import { RunSummary } from "./RunSummary.tsx";
import { SudoStatus } from "./SudoStatus.tsx";

const SYMBOL: Record<StepState, string> = { pending: "·", running: "◐", ok: "✓", failed: "✗", skipped: "–", unfinished: "■" };
const WORD: Record<StepState, string> = { pending: "waiting", running: "running", ok: "done", failed: "failed", skipped: "skipped", unfinished: "did not finish" };

/** The server sends a second signal only this long after the previous Stop (server/runs.ts). */
export const STOP_AGAIN_MS = 10_000;

export function fmtElapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, "0")}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m`;
}

const fmtDur = (ms?: number) => (ms === undefined ? "" : ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);

function phaseLine(s: RunState): string {
  const parts: string[] = [];
  for (const [name, p] of Object.entries(s.phases)) if (p && p.total > 0) parts.push(`${p.done}/${p.total} ${name}`);
  return parts.join(" · ");
}

export function RunView() {
  const params = useParams<{ id: string }>();
  const id = () => params.id!;
  const state = createMemo(() => client.runState(id())());
  const [meta, setMeta] = createSignal<RunMeta>();
  const [notFound, setNotFound] = createSignal(false);
  const [stopping, setStopping] = createSignal(false);
  /** When the last Stop was sent: after STOP_AGAIN_MS the button offers "Stop now" (design R4). */
  const [stoppedAt, setStoppedAt] = createSignal(0);
  const [stopError, setStopError] = createSignal<string>();
  const [picked, setPicked] = createSignal<string>();
  const [following, setFollowing] = createSignal(true);
  const [now, setNow] = createSignal(Date.now());

  // Attach on open (and, in the client, after every reconnect); ask whether the run exists at all.
  createEffect(on(id, (rid) => {
    setNotFound(false);
    setMeta(undefined);
    setPicked(undefined);
    setStopping(false);
    client.attach(rid);
    client.runSummary(rid).then(
      (m) => rid === id() && setMeta(m),
      (e) => { if (rid === id() && e instanceof ApiFailure && e.status === 404) setNotFound(true); },
    );
  }));

  const running = () => state().seen && !state().result;
  const canStopAgain = () => stopping() && now() - stoppedAt() >= STOP_AGAIN_MS;
  const timer = setInterval(() => running() && setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(timer));
  const elapsed = () => {
    const s = state();
    if (s.result) return s.result.tMs ?? 0;
    return now() - (meta()?.startedAt ?? s.seenAt);
  };

  const argv = () => (state().argv.length ? state().argv : (meta()?.argv ?? []));
  const label = () => {
    const s = state();
    if (!s.seen) return "Loading the run…";
    if (!s.result) return stopping() ? "Stopping after the current step…" : "Running";
    if (s.result.interrupted) return "Interrupted";
    return s.result.exit === 0 ? "Done" : "Failed";
  };

  async function stop() {
    setStopError(undefined);
    setStopping(true);
    setStoppedAt(Date.now());
    try {
      await client.stopRun(id());
    } catch (e) {
      // `run-finished`: the end arrives on its own. Anything else: say so and allow another try.
      if (e instanceof ApiFailure && e.code === "run-finished") return;
      setStopping(false);
      setStopError(e instanceof ApiFailure ? e.message : String((e as Error)?.message ?? e));
    }
  }

  const selectedId = createMemo(() => picked() ?? state().current.at(-1) ?? state().steps.at(-1)?.id);
  const selected = createMemo<Step | undefined>(() => state().steps.find((s) => s.id === selectedId()));
  const lines = createMemo(() => {
    const st = selected();
    return st ? st.lines.map((text, i) => ({ i, text })) : [];
  });

  // Auto-scroll: follow the end until the user scrolls up; "Jump to latest" follows again.
  let pane: HTMLDivElement | undefined;
  const list = () => pane?.querySelector<HTMLElement>(".wl");
  const atEnd = (el: HTMLElement) => el.scrollHeight - el.scrollTop - el.clientHeight <= 24;
  const toEnd = () => {
    const el = list();
    if (el) el.scrollTop = el.scrollHeight;
  };
  createEffect(() => {
    lines().length;
    if (following()) queueMicrotask(toEnd);
  });
  createEffect(on(selectedId, () => { setFollowing(true); queueMicrotask(toEnd); }));
  const onPaneScroll = (e: Event) => {
    const el = e.target as HTMLElement;
    if (el.classList?.contains("wl")) setFollowing(atEnd(el));
  };
  const attachScroll = (el: HTMLDivElement) => {
    pane = el;
    el.addEventListener("scroll", onPaneScroll, true);
    onCleanup(() => el.removeEventListener("scroll", onPaneScroll, true));
  };

  return (
    <Show
      when={state().seen || !notFound()}
      fallback={
        <section class="panel run-view">
          <h1>Run not found</h1>
          <p class="muted">There is no run with this id. The server keeps only the last few runs, and forgets them when it restarts.</p>
          <p><A href="/">Home</A></p>
        </section>
      }
    >
      <section class="panel run-view">
        <h1>{argv().length ? commandLine(argv()) : "Run"}</h1>
        <div class="run-head">
          <span class="run-status" role="status" classList={{ running: running(), stopping: stopping() && running() }}>
            <span class="spinner" aria-hidden="true" />{label()}
          </span>
          <Show when={state().seen}><span class="run-elapsed muted" title="Elapsed time">{fmtElapsed(elapsed())}</span></Show>
          <Show when={phaseLine(state())}><span class="run-phases muted">{phaseLine(state())}</span></Show>
          <Show when={running()}>
            <button type="button" class="stop" disabled={stopping() && !canStopAgain()} onClick={() => void stop()}>
              {!stopping() ? "Stop" : canStopAgain() ? "Stop now" : "Stopping…"}
            </button>
          </Show>
        </div>
        <Show when={stopError()}>{(m) => <p class="error-sentence" role="alert">{m()}</p>}</Show>

        <SudoStatus sudo={state().sudo} skipped={state().skipped} />
        <Show when={state().result}><RunSummary state={state()} /></Show>
        <Show when={state().checks.length > 0}>
          <ul class="run-checks" aria-label="Checked todos">
            <For each={state().checks}>{(c) => <li>{c.id}: {c.result}</li>}</For>
          </ul>
        </Show>

        <Show when={state().steps.length > 0} fallback={<Show when={state().seen && !state().result}><p class="muted">Waiting for the first step…</p></Show>}>
          <div class="run-body">
            <div class="run-steps">
              <WindowedList<Step>
                label="Steps"
                items={state().steps}
                itemKey={(s) => s.id}
                onActivate={(s) => setPicked(s.id)}
                row={(s) => (
                  <>
                    <span class="step-state" data-state={s.state} aria-hidden="true">{SYMBOL[s.state]}</span>
                    <span class="step-title">{s.title}</span>
                    <span class="muted step-kind">{s.kind === "batch" ? (s.provider ?? "") : s.kind}</span>
                    <Show when={s.needsSudo}><span class="muted">sudo</span></Show>
                    <span class="state-word muted">{WORD[s.state]}</span>
                    <span class="hint">{fmtDur(s.durMs)}</span>
                  </>
                )}
              />
            </div>
            <div class="output-pane" ref={attachScroll}>
              <Show when={selected()} fallback={<p class="muted">Select a step to see its output.</p>}>
                {(st) => (
                  <>
                    <h2>{st().title} <span class="muted">output</span></h2>
                    <Show when={st().dropped > 0}><p class="muted">{st().dropped} earlier lines are not shown. The full output is in the run log.</p></Show>
                    <Show when={lines().length > 0} fallback={<p class="muted">No output yet.</p>}>
                      <WindowedList<{ i: number; text: string }>
                        label={`Output of ${st().title}`}
                        items={lines()}
                        itemKey={(l) => String(l.i)}
                        row={(l) => <code class="out-line">{stripAnsi(l.text)}</code>}
                        viewportRows={30}
                      />
                    </Show>
                    <Show when={!following() && lines().length > 0}>
                      <button type="button" class="jump" onClick={() => { setFollowing(true); toEnd(); }}>Jump to latest</button>
                    </Show>
                  </>
                )}
              </Show>
            </div>
          </div>
        </Show>
      </section>
    </Show>
  );
}
