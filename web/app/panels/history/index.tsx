import { useLocation, useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { query, run } from "../../lib/api.ts";
import { failed, loadErrors } from "../../lib/report.ts";
import type { LogReport } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ConfirmDialog } from "../../ui/ConfirmDialog.tsx";
import { Details, Field } from "../../ui/Details.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { SectionList } from "../../ui/SectionList.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { ago } from "../../lib/time.ts";
import { useNow } from "../../lib/now.ts";
import {
  absoluteTime, commandLabel, historyHref, plural, runChanges, runFromPath, summaries, undoable, undoQuestion, version,
  type Entry, type RunSummary,
} from "./model.ts";

export default function HistoryPanel() {
  const log = query<LogReport>(["log"]);
  const location = useLocation();
  const navigate = useNavigate();
  const data = () => (log() && !failed(log()!.report) ? log()!.report.data : undefined);
  const runs = createMemo(() => (data() ? summaries(data()!) : []));
  const selectedId = () => runFromPath(location.pathname);
  const selected = createMemo(() => runs().find((r) => r.id === selectedId()));
  const errors = () => loadErrors(log()?.report);

  return (
    <section class="panel history">
      <h1>History</h1>
      <Show when={log()}>{(a) => <p class="age-line"><AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} /></p>}</Show>
      <Show when={log.error && !log()}><ErrorSentence code={log.error!.code} message={log.error!.message} /></Show>
      <For each={errors()}>{(e) => <ErrorSentence {...e} />}</For>
      <Show when={!log() && !log.error}><p class="muted">Loading…</p></Show>
      <Show when={data()}>
        <div class="two-pane">
          <div class="list-pane">
            <p class="headline">
              {runs().length === 0 ? "No runs recorded on this machine" : `${plural(runs().length, "run", "runs")} recorded on this machine`}
            </p>
            <SectionList
              label="Runs"
              sections={runs().length ? [{ id: "runs", title: "Runs", items: runs() }] : []}
              itemKey={(r) => r.id}
              onActivate={(r) => navigate(historyHref(r.id))}
              selected={selectedId()}
              row={(r) => <RunRow run={r} log={data()!} />}
            />
          </div>
          <div class="details-pane">
            {/* Keyed by run: a new selection closes any open dialog. */}
            <Show
              when={selected()?.id}
              keyed
              fallback={<p class="muted">{selectedId() ? "This run is not in the log any more." : "Select a run to see its changes."}</p>}
            >
              {(_id: string) => <RunDetail run={selected()!} log={data()!} />}
            </Show>
          </div>
        </div>
      </Show>
    </section>
  );
}

function RunRow(props: { run: RunSummary; log: LogReport["data"] }) {
  const now = useNow();
  const t = () => Date.parse(props.run.ts);
  return (
    <>
      <span class="muted">
        {absoluteTime(props.run.ts)}
        <Show when={!Number.isNaN(t())}> · {ago(t(), now())}</Show>
      </span>
      <span class="row-text">{commandLabel(props.run, props.log)}</span>
      <span>{plural(props.run.changes, "change", "changes")}</span>
      <Show when={props.run.failures > 0}>
        <span class="failed-count"><StateBadge state="failed" /> {props.run.failures} failed</span>
      </Show>
    </>
  );
}

function RunDetail(props: { run: RunSummary; log: LogReport["data"] }) {
  const navigate = useNavigate();
  const [asking, setAsking] = createSignal(false);
  const changes = () => runChanges(props.log, props.run.id);
  const id = () => props.run.id;
  // A restore opens the live run view (web-runs); only come back here if the page is still showing.
  let alive = true;
  onCleanup(() => (alive = false));

  async function confirm() {
    setAsking(false);
    try {
      const f = await run(["restore", id()]);
      if (f.exit === 0 && alive) navigate("/history");
    } catch {
      // The command bar already says why.
    }
  }

  const entry = (e: Entry, bad: boolean) => (
    <li class="change">
      <StateBadge state={bad ? "failed" : "ok"} />{" "}
      <span>{e.op.replace(/[_-]/g, " ")}</span>{" "}
      <Show when={e.pkg}><strong>{e.pkg}</strong>{" "}</Show>
      <Show when={e.provider}><span class="muted">{e.provider}</span>{" "}</Show>
      <Show when={version(e)}><span class="muted">{version(e)}</span>{" "}</Show>
      <Show when={e.exit != null}><span class="muted">exit {e.exit}</span></Show>
    </li>
  );

  return (
    <Details title={commandLabel(props.run, props.log)} subtitle={absoluteTime(props.run.ts)}>
      <Field label="Run">{id()}</Field>
      <Field label="Changes">
        {plural(props.run.changes, "change", "changes")}
        <Show when={props.run.failures > 0}>, {props.run.failures} failed</Show>
      </Field>
      <Show when={props.run.rev}><Field label="Revision">{props.run.rev}</Field></Show>
      <Show when={changes().failed.length > 0}>
        <div class="failed-changes">
          <h3>Failed</h3>
          <ul class="rows"><For each={changes().failed}>{(e) => entry(e, true)}</For></ul>
        </div>
      </Show>
      <div class="ok-changes">
        <h3>Changes</h3>
        <ul class="rows"><For each={changes().ok}>{(e) => entry(e, false)}</For></ul>
      </div>
      <div class="actions" role="group" aria-label="Actions">
        <button
          type="button"
          disabled={!undoable(id())}
          title={undoable(id()) ? undefined : "This run id cannot be undone from here"}
          onClick={() => setAsking(true)}
        >
          Undo this run
        </button>
      </div>
      <Show when={asking()}>
        <ConfirmDialog title={undoQuestion(id(), props.run.changes)} yesLabel="Undo" onYes={() => void confirm()} onNo={() => setAsking(false)}>
          <code>dots restore {id()}</code>
        </ConfirmDialog>
      </Show>
    </Details>
  );
}
