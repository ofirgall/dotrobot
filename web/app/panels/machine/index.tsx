import { A } from "@solidjs/router";
import { createMemo, For, Show, type JSX } from "solid-js";
import { query } from "../../lib/api.ts";
import { failed } from "../../lib/report.ts";
import type { FactsReport, StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { bundleHref, packageHref } from "../_inventory/links.ts";

/** A fact value as text: scalars as they are, anything else as JSON. */
const factText = (v: unknown): string => (v !== null && typeof v === "object" ? JSON.stringify(v) : String(v));

function Section(props: { title: string; count?: number; children: JSX.Element }) {
  return (
    <section class="page-section" aria-label={props.title}>
      <h2>{props.title}<Show when={props.count !== undefined}> <span class="count">{props.count}</span></Show></h2>
      {props.children}
    </section>
  );
}

/** Machine: what dots detected here (platform, tags, facts with their source) and what that leaves out. */
export default function MachinePanel() {
  const facts = query<FactsReport>(["facts"]);
  const status = query<StatusAll>(["status", "--all"]);
  const data = createMemo(() => {
    const a = facts();
    return a && !failed(a.report) ? a.report.data : undefined;
  });
  const failure = () => {
    const a = facts();
    return a && failed(a.report) ? a.report.errors[0] : undefined;
  };
  const name = () => status()?.report.data.header?.machine ?? (data()?.facts.hostname?.value as string | undefined);
  const active = () => (status()?.report.data.bundles ?? []).filter((b) => b.applies);
  const skipped = (kind: "bundle" | "package") => (data()?.skipped ?? []).filter((s) => s.kind === kind);
  const factKeys = () => Object.keys(data()?.facts ?? {}).sort();
  return (
    <section class="panel machine">
      <h1>Machine<Show when={name()}>: {name()}</Show></h1>
      <Show when={facts.error && !facts()}>
        <ErrorSentence message={facts.error!.message} code={facts.error!.code} />
      </Show>
      <Show when={failure()}>{(e) => <ErrorSentence message={e().message} code={e().code} hint={e().hint} />}</Show>
      <Show when={facts.loading && !facts()}><p class="muted">Loading…</p></Show>
      <Show when={data()}>
        {(d) => (
          <>
            <p class="page-head">
              <span>Architecture: {d().arch}</span>
              <Show when={facts()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show>
            </p>
            <Section title="Platform chain">
              <p class="platform-chain">{d().platform_chain.join(" › ") || "none"}</p>
            </Section>
            <Section title="Tags" count={d().tags.length}>
              <Show when={d().tags.length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows tags"><For each={d().tags}>{(t) => <li class="row"><code>{t}</code></li>}</For></ul>
              </Show>
            </Section>
            <Section title="Facts" count={factKeys().length}>
              <ul class="rows facts">
                <For each={factKeys()}>
                  {(k) => (
                    <li class="row">
                      <span class="fact-key">{k}</span>
                      <code>{factText(d().facts[k]!.value)}</code>
                      <span class="muted">{d().facts[k]!.source}</span>
                      <Show when={d().facts[k]!.detail}><span class="muted">{d().facts[k]!.detail}</span></Show>
                    </li>
                  )}
                </For>
              </ul>
            </Section>
            <Section title="Bundles active here" count={active().length}>
              <Show when={active().length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows bundles-active">
                  <For each={active()}>{(b) => <li class="row"><A href={bundleHref(b.name)}>{b.name}</A></li>}</For>
                </ul>
              </Show>
            </Section>
            <Section title="Bundles skipped" count={skipped("bundle").length}>
              <Show when={skipped("bundle").length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows bundles-skipped">
                  <For each={skipped("bundle")}>
                    {(s) => <li class="row"><A href={bundleHref(s.name)}>{s.name}</A><span class="muted reason">{s.reason}</span></li>}
                  </For>
                </ul>
              </Show>
            </Section>
            <Section title="Packages skipped" count={skipped("package").length}>
              <Show when={skipped("package").length > 0} fallback={<p class="muted">None.</p>}>
                <ul class="rows packages-skipped">
                  <For each={skipped("package")}>
                    {(s) => <li class="row"><A href={packageHref(s.name)}>{s.name}</A><span class="muted reason">{s.reason}</span></li>}
                  </For>
                </ul>
              </Show>
            </Section>
          </>
        )}
      </Show>
    </section>
  );
}
