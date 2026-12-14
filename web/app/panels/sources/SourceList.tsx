import { A } from "@solidjs/router";
import { For, Show } from "solid-js";
import { query } from "../../lib/api.ts";
import { failed } from "../../lib/report.ts";
import type { SourcesReport } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { bundleHref, packageHref } from "../_inventory/links.ts";
import { behindText, SourceState, SourcesProblem } from "./shared.tsx";

export default function SourceList() {
  const sources = query<SourcesReport>(["sources"]);
  const data = () => {
    const a = sources();
    return a && !failed(a.report) ? a.report.data : undefined;
  };
  return (
    <section class="panel sources">
      <h1>Sources</h1>
      <SourcesProblem answer={sources()} error={sources.error} loading={sources.loading} />
      <Show when={data()}>
        {(d) => (
          <>
            <p class="page-head">
              <Show when={d().offline}><span class="muted">offline</span></Show>
              <Show when={sources()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show>
            </p>
            <section class="page-section" aria-label="Sources">
              <h2>Sources <span class="count">{(d().sources ?? []).length}</span></h2>
              <Show when={(d().sources ?? []).length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows source-rows">
                  <For each={d().sources}>
                    {(s) => (
                      <li class="row">
                        <A href={`/sources/${encodeURIComponent(s.name)}`}>{s.name}</A>
                        <SourceState state={s.state} />
                        <span>{behindText(s.behind)}</span>
                        <span class="muted">{s.url}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </section>
            <section class="page-section" aria-label="Copies">
              <h2>Copies <span class="count">{(d().copies ?? []).length}</span></h2>
              <Show when={(d().copies ?? []).length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows copy-rows">
                  <For each={d().copies}>
                    {(c) => (
                      <li class="row">
                        <A href={c.kind === "bundle" ? bundleHref(c.name) : packageHref(c.name)}>{c.name}</A>
                        <span class="muted">{c.kind}</span>
                        <SourceState state={c.state} />
                        <span>{behindText(c.behind)}</span>
                        <Show when={c.moved}><span class="tone-warn">moved</span></Show>
                        <span class="muted">{c.url}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </section>
          </>
        )}
      </Show>
    </section>
  );
}
