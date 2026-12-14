import { useLocation, useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, Show } from "solid-js";
import { openEditor, query } from "../../lib/api.ts";
import { failed, loadErrors } from "../../lib/report.ts";
import type { LintReport, OverrideReport, ShowReport } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { Details, Field } from "../../ui/Details.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { SectionList } from "../../ui/SectionList.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { Diff } from "../_activity/diff.tsx";
import {
  buildOverrides, changesOf, diffLines, isAmbiguous, itemKey, lineOf, overrideHref, selectOverride, setAt, valueText,
  type Mark, type OverrideItem,
} from "./model.ts";

/** A mark as symbol and word, so it reads without color. */
function MarkBadge(props: { mark: Mark }) {
  return (
    <Show when={props.mark === "redundant"} fallback={<StateBadge state={props.mark === "stale" ? "stale" : "ok"} />}>
      <span class="state tone-warn">
        <span class="state-symbol" aria-hidden="true">≡</span>
        <span class="state-word">redundant</span>
      </span>
    </Show>
  );
}

export default function OverridesPanel() {
  const list = query<OverrideReport>(["override", "list"]);
  const lint = query<LintReport>(["lint"]);
  const location = useLocation();
  const navigate = useNavigate();
  const model = createMemo(() => buildOverrides(list()?.report.data, lint()?.report.data ? lint()!.report : undefined));
  const params = () => new URLSearchParams(location.search);
  const address = () => params().get("address");
  const selected = createMemo(() => selectOverride(model().sections, address(), params().get("scope")));
  const errors = () => loadErrors(list()?.report);
  const headline = () => {
    const m = model();
    if (m.total === 0) return "No overrides";
    return `${m.total} ${m.total === 1 ? "override" : "overrides"}${m.stale > 0 ? ` · ${m.stale} stale` : ""}`;
  };

  return (
    <section class="panel overrides">
      <h1>Overrides</h1>
      <Show when={list()}>{(a) => <p class="age-line"><AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} /></p>}</Show>
      <Show when={list.error && !list()}><ErrorSentence code={list.error!.code} message={list.error!.message} /></Show>
      <For each={errors()}>{(e) => <ErrorSentence {...e} />}</For>
      <Show when={!list() && !list.error}><p class="muted">Loading…</p></Show>
      <Show when={list() && !failed(list()!.report)}>
        <div class="two-pane">
          <div class="list-pane">
            <p class="headline">{headline()}</p>
            <SectionList
              label="Overrides"
              sections={model().sections}
              itemKey={itemKey}
              onActivate={(i) => navigate(overrideHref(i, isAmbiguous(model().sections, i.target)))}
              selected={selected() ? itemKey(selected()!) : undefined}
              row={(i) => (
                <>
                  <MarkBadge mark={i.mark} />
                  <span class="row-text">{i.target}</span>
                  <span class="muted">{i.keys.join(", ")}</span>
                  <Show when={i.findings[0]}>{(f) => <span class="muted reason">{f().message}</span>}</Show>
                </>
              )}
            />
          </div>
          <div class="details-pane">
            {/* Keyed by scope and address: a new selection gets fresh queries and a closed diff. */}
            <Show
              when={selected() && itemKey(selected()!)}
              keyed
              fallback={<p class="muted">{address() ? "This override is not there any more." : "Select an override to see its details."}</p>}
            >
              {(_k: string) => <OverrideDetail item={selected()!} />}
            </Show>
          </div>
        </div>
      </Show>
    </section>
  );
}

function OverrideDetail(props: { item: OverrideItem }) {
  const diff = query<OverrideReport>(["override", "diff", props.item.target]);
  const show = query<ShowReport>(["show", props.item.target, "--effective"]);
  const [showDiff, setShowDiff] = createSignal(false);
  const changes = () => changesOf(diff()?.report.data, props.item.file);
  const lines = () => diffLines(changes());
  const at = () => setAt(show()?.report, props.item.file);

  return (
    <Details title={props.item.target} subtitle={<MarkBadge mark={props.item.mark} />}>
      <Field label="Scope">{props.item.scope}</Field>
      <Field label="Address">{props.item.target}</Field>
      <Field label="File">{props.item.file}</Field>
      <Field label="Keys">{props.item.keys.join(", ")}</Field>
      <For each={props.item.findings}>
        {(f) => (
          <Field label="Lint">
            <p>{f.message}</p>
            <p class="muted"><code>{f.code}</code><Show when={f.at}> at <code>{f.at}</code></Show></p>
            <Show when={f.hint}><p class="muted">{f.hint}</p></Show>
          </Field>
        )}
      </For>
      <Show when={at().length > 0}><Field label="Set at">{at().join(", ")}</Field></Show>
      <Show when={diff.error && !diff()}><ErrorSentence code={diff.error!.code} message={diff.error!.message} /></Show>
      <Show when={diff.loading && !diff()}><p class="muted">Loading the changes…</p></Show>
      <Show
        when={changes().length > 0}
        fallback={<Show when={diff()}><p class="muted">No value differs from what it would be without this override.</p></Show>}
      >
        <div class="before-after">
          <h3>Before and after</h3>
          <For each={changes()}>
            {(c) => (
              <section class="change" aria-label={c.path}>
                <h4>
                  {c.path}{" "}
                  <small class="muted">
                    set in {props.item.file}
                    <Show when={lineOf(show()?.report, props.item.file, c.path)}>{(l) => `:${l()}`}</Show>
                  </small>
                </h4>
                <p class="muted">before</p>
                <pre class="before">{valueText(c.before)}</pre>
                <p class="muted">after</p>
                <pre class="after">{valueText(c.after)}</pre>
              </section>
            )}
          </For>
        </div>
      </Show>
      <div class="actions" role="group" aria-label="Actions">
        <button type="button" aria-expanded={showDiff()} disabled={lines().length === 0} onClick={() => setShowDiff(!showDiff())}>
          {showDiff() ? "Hide diff" : "Diff"}
        </button>
        <button type="button" onClick={() => void openEditor(props.item.target).catch(() => {})}>Edit</button>
      </div>
      <Show when={showDiff() && lines().length > 0}>
        <Diff lines={lines()} />
      </Show>
    </Details>
  );
}
