import { createMemo, For, Show } from "solid-js";
import { query } from "../../lib/api.ts";
import { useNow } from "../../lib/now.ts";
import type { DoctorReport, LintReport, LogReport, SourcesReport, StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { buildHome } from "./model.ts";

/** Home: the headline, then what needs a look (design: Home dashboard). */
export default function Home() {
  const status = query<StatusAll>(["status", "--all"]);
  const log = query<LogReport>(["log"]);
  const doctor = query<DoctorReport>(["doctor"]);
  // Fetched on demand, not prefetched by the server.
  const lint = query<LintReport>(["lint"]);
  const sources = query<SourcesReport>(["sources"]);
  const now = useNow();
  const model = createMemo(() =>
    buildHome({ status: status(), lint: lint(), log: log(), doctor: doctor(), sources: sources(), now: now() }),
  );

  return (
    <section class="panel home">
      <h1 class={`headline headline-${model().kind}`}>{model().headline}</h1>
      <Show when={status.error && !status()}>
        <p class="muted">Could not read the status: {status.error!.message}</p>
      </Show>
      <For each={model().sections}>
        {(s) => (
          <section class="home-section" aria-label={s.title}>
            <h2>
              {s.title} <span class="count">{s.rows.length}</span>
              <span class="age-slot" classList={{ stale: s.age.stale }}>{s.age.text}{s.age.stale ? " (stale)" : ""}</span>
            </h2>
            <ul class="rows">
              <For each={s.rows}>
                {(r) => (
                  <li class="row">
                    <Show when={r.state}>{(st) => <StateBadge state={st()} />}</Show>
                    <span class="row-text">{r.text}</span>
                    <Show when={r.where}><code class="where">{r.where}</code></Show>
                    <Show when={r.detail}><span class="muted">{r.detail}</span></Show>
                    <Show when={r.hint}><span class="hint">{r.hint}</span></Show>
                  </li>
                )}
              </For>
            </ul>
          </section>
        )}
      </For>
      <Show when={model().okLine}>
        <p class="ok-line">
          <StateBadge state="ok" /> {model().okLine}
          <Show when={status()}>{(a) => <> <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} /></>}</Show>
        </p>
      </Show>
    </section>
  );
}
