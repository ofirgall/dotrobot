import { A } from "@solidjs/router";
import { createMemo, For, Show } from "solid-js";
import { query } from "../../lib/api.ts";
import { failed } from "../../lib/report.ts";
import type { SourcesReport } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { Details, Field } from "../../ui/Details.tsx";
import { bundleHref, packageHref } from "../_inventory/links.ts";
import { behindText, SourceState, SourcesProblem, unavailable } from "./shared.tsx";

export default function SourcePage(props: { name: string }) {
  const sources = query<SourcesReport>(["sources"]);
  const found = createMemo(() => {
    const a = sources();
    if (!a || failed(a.report)) return undefined;
    return a.report.data.sources?.find((s) => s.name === props.name);
  });
  const loaded = () => {
    const a = sources();
    return a !== undefined && !failed(a.report);
  };
  return (
    <section class="panel source-page">
      <nav class="crumbs" aria-label="Location">
        <A href="/sources" end>Sources</A> › <span>{props.name}</span>
      </nav>
      <h1>{props.name}</h1>
      <SourcesProblem answer={sources()} error={sources.error} loading={sources.loading} />
      <Show when={loaded() && !found() && !unavailable(sources(), sources.error)}>
        <p>There is no such source: <code>{props.name}</code>. <A href="/sources">Back to Sources</A></p>
      </Show>
      <Show when={found()}>
        {(s) => (
          <>
            <p class="page-head"><Show when={sources()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show></p>
            <Details title={s().alias || s().name}>
              <Field label="URL">{s().url}</Field>
              <Field label="State"><SourceState state={s().state} /></Field>
              <Field label="Behind">{behindText(s().behind)}</Field>
              <Field label="Follows">{s().follow ?? "default branch"}</Field>
              <Field label="Revision">{s().rev ?? "unknown"}</Field>
              <Field label="Head">{s().head ?? "unknown"}</Field>
              <Show when={s().detail}><Field label="Detail">{s().detail}</Field></Show>
            </Details>
            <section class="page-section" aria-label="Items">
              <h2>Items <span class="count">{s().items.length}</span></h2>
              <Show when={s().items.length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows source-items">
                  <For each={s().items}>
                    {(i) => (
                      <li class="row">
                        <A href={i.kind === "bundle" ? bundleHref(i.name) : packageHref(i.name)}>{i.name}</A>
                        <span class="muted">{i.kind}</span>
                        <span class={i.change === "same" ? "muted" : "tone-warn"}>{i.change}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </section>
            <section class="page-section" aria-label="Pull blockers">
              <h2>Pull blockers <span class="count">{s().pull_blockers.length}</span></h2>
              <Show when={s().pull_blockers.length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows pull-blockers">
                  <For each={s().pull_blockers}>{(b) => <li class="row"><span>{b.message}</span> <code class="muted">{b.code}</code></li>}</For>
                </ul>
              </Show>
            </section>
          </>
        )}
      </Show>
    </section>
  );
}
