import { A, useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { openEditor, query, run } from "../../lib/api.ts";
import { failed, loadErrors } from "../../lib/report.ts";
import type { TodoReport } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { Details, Field } from "../../ui/Details.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { SectionList } from "../../ui/SectionList.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { Markdown } from "../_activity/markdown.tsx";
import {
  badges, buildTodo, closedTitle, doneArgv, idFromPath, nextSelection, noteProblem, NOTE_MAX, todoHref,
  type TodoAction,
} from "./model.ts";

export default function TodoPanel() {
  const todo = query<TodoReport>(["todo"]);
  const location = useLocation();
  const navigate = useNavigate();
  // `todo check` opens the live run view (web-runs); only navigate if this page is still showing.
  let alive = true;
  onCleanup(() => (alive = false));
  const [closedOpen, setClosedOpen] = createSignal(false);
  const actions = () => todo()?.report.data.actions ?? [];
  const model = createMemo(() => buildTodo(actions()));
  const selectedId = () => idFromPath(location.pathname);
  const selected = createMemo(() => actions().find((a) => a.id === selectedId()));
  // A link to a closed action opens the closed section.
  createEffect(() => {
    const s = selected();
    if (s && s.status !== "pending") setClosedOpen(true);
  });
  const errors = () => loadErrors(todo()?.report);
  const settings = () => todo()?.report.data.settings ?? [];

  const open = (a: TodoAction) => navigate(todoHref(a.id));
  const row = (a: TodoAction) => (
    <>
      <StateBadge state={a.status} />
      <span class="row-text">{a.title}</span>
      <For each={badges(a)}>{(b) => <span class="chip">{b}</span>}</For>
    </>
  );

  /** Run, then go where `after` says (null: the list); a failing or rejected run leaves things as they are. */
  async function act(argv: string[], after?: string | null) {
    try {
      const f = await run(argv);
      if (f.exit === 0 && after !== undefined && alive) navigate(after === null ? "/todo" : todoHref(after));
    } catch {
      // The command bar already says why (busy, unreachable, ...).
    }
  }

  return (
    <section class="panel todo">
      <h1>Todo</h1>
      <Show when={todo()}>{(a) => <p class="age-line"><AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} /></p>}</Show>
      <Show when={todo.error && !todo()}><ErrorSentence code={todo.error!.code} message={todo.error!.message} /></Show>
      <For each={errors()}>{(e) => <ErrorSentence {...e} />}</For>
      <Show when={!todo() && !todo.error}><p class="muted">Loading…</p></Show>
      <Show when={todo() && !failed(todo()!.report)}>
        <div class="two-pane">
          <div class="list-pane">
            <p class="headline">
              {model().pending === 0 ? "Nothing left to do" : `${model().pending} manual ${model().pending === 1 ? "step" : "steps"} left`}
            </p>
            <Show when={settings().length > 0}>
              <section aria-label="Settings waiting">
                <h3 class="list-heading">Settings waiting</h3>
                <ul class="rows">
                  <For each={settings()}>
                    {(s) => <li class="row"><StateBadge state="pending" /> <A href={`/packages/${encodeURIComponent(s.package)}`}>{s.package}</A> <span class="muted">{s.reason}</span></li>}
                  </For>
                </ul>
              </section>
            </Show>
            <Show when={model().groups.length > 0}>
              <SectionList
                label="Pending manual actions"
                sections={model().groups.map((g) => ({ id: g.package, title: g.package, items: g.items }))}
                itemKey={(a) => a.id}
                row={row}
                onActivate={open}
                selected={selectedId()}
              />
            </Show>
            <Show when={model().closed.length > 0}>
              <section class="closed">
                <button type="button" aria-expanded={closedOpen()} onClick={() => setClosedOpen(!closedOpen())}>
                  {closedOpen() ? "▾" : "▸"} {closedTitle(model().closed.length)}
                </button>
                <Show when={closedOpen()}>
                  <SectionList
                    label="Closed manual actions"
                    sections={[{ id: "closed", title: "Closed", items: model().closed }]}
                    itemKey={(a) => a.id}
                    row={row}
                    onActivate={open}
                    selected={selectedId()}
                  />
                </Show>
              </section>
            </Show>
          </div>
          <div class="details-pane">
            {/* Keyed by id: a new selection gets a fresh Detail (and an empty note). */}
            <Show
              when={selected() ? selectedId() : undefined}
              keyed
              fallback={<p class="muted">{selectedId() ? `There is no action ${selectedId()}.` : "Select an action to read it."}</p>}
            >
              {(_id: string) => <Detail a={selected()!} order={model().order} act={act} />}
            </Show>
          </div>
        </div>
      </Show>
    </section>
  );
}

function Detail(props: {
  a: TodoAction;
  order: string[];
  act: (argv: string[], after?: string | null) => Promise<void>;
}) {
  const [note, setNote] = createSignal("");
  const problem = () => noteProblem(note());
  const isPending = () => props.a.status === "pending";
  // Computed before running, from the list as it is now.
  const next = () => nextSelection(props.order, props.a.id);
  return (
    <Details title={props.a.title} subtitle={<StateBadge state={props.a.status} />}>
      <Field label="Package"><A href={`/packages/${encodeURIComponent(props.a.package)}`}>{props.a.package}</A></Field>
      <Field label="Id"><code>{props.a.id}</code></Field>
      <Show when={props.a.requires.length > 0}>
        <Field label="Requires"><For each={badges(props.a)}>{(b) => <span class="chip">{b}</span>}</For></Field>
      </Show>
      <Show when={props.a.check}><Field label="Self-check">This action has a check that <code>dots todo check</code> runs.</Field></Show>
      <Show when={props.a.interactive}><Field label="Interactive">Needs you at the keyboard.</Field></Show>
      <Show when={props.a.note}><Field label="Note">{props.a.note}</Field></Show>
      <Show when={props.a.at}><Field label="Closed at">{props.a.at}</Field></Show>
      <Show when={props.a.after}><Field label="After">{props.a.after}</Field></Show>
      <Field label="Revision">{props.a.revision}</Field>
      <Show when={props.a.body.trim() !== ""}>
        <div class="body"><Markdown source={props.a.body} /></div>
      </Show>
      <div class="actions" role="group" aria-label="Actions">
        <Show when={isPending()}>
          <label>
            Note (optional)
            <textarea
              maxLength={NOTE_MAX}
              rows="2"
              value={note()}
              onInput={(e) => setNote(e.currentTarget.value)}
              aria-invalid={problem() ? "true" : undefined}
            />
          </label>
          <Show when={problem()}><p class="inline-error" role="alert">{problem()}</p></Show>
          <button type="button" disabled={problem() !== undefined} onClick={() => props.act(doneArgv(props.a.id, note()), next())}>
            Mark done
          </button>
          <button type="button" onClick={() => props.act(["todo", "skip", props.a.id], next())}>Skip</button>
        </Show>
        <Show when={!isPending()}>
          <button type="button" onClick={() => props.act(["todo", "reopen", props.a.id])}>Reopen</button>
        </Show>
        <button type="button" onClick={() => props.act(["todo", "check"])}>Run self-checks</button>
        <button type="button" onClick={() => void openEditor(props.a.id).catch(() => {})}>Edit</button>
      </div>
    </Details>
  );
}
