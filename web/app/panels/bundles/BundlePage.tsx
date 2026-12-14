import { A } from "@solidjs/router";
import { createMemo, For, Show, type JSX } from "solid-js";
import { query } from "../../lib/api.ts";
import type { StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { ApplyButton } from "../_inventory/ApplyButton.tsx";
import { bundleHref, packageHref } from "../_inventory/links.ts";

function Section(props: { title: string; count: number; children: JSX.Element }) {
  return (
    <section class="page-section" aria-label={props.title}>
      <h2>{props.title} <span class="count">{props.count}</span></h2>
      <Show when={props.count > 0} fallback={<p class="muted">None.</p>}>{props.children}</Show>
    </section>
  );
}

export default function BundlePage(props: { name: string }) {
  const status = query<StatusAll>(["status", "--all"]);
  const bundle = createMemo(() => status()?.report.data.bundles?.find((b) => b.name === props.name));
  return (
    <section class="panel bundle-page">
      <nav class="crumbs" aria-label="Location">
        <A href="/bundles" end>Bundles</A> › <span>{props.name}</span>
      </nav>
      <h1>{props.name}</h1>
      <Show when={status.error && !status()}>
        <ErrorSentence message={status.error!.message} code={status.error!.code} />
      </Show>
      <Show when={status.loading && !status()}><p class="muted">Loading…</p></Show>
      <Show when={status() && !bundle()}>
        <p>There is no such bundle: <code>{props.name}</code>. <A href="/bundles">Back to Bundles</A></p>
      </Show>
      <Show when={bundle()}>
        {(b) => (
          <>
            <p class="page-head">
              <span class={b().applies ? "tone-ok" : "muted"}>{b().applies ? "Applies here" : "Does not apply here"}</span>
              <Show when={b().description}><span>{b().description}</span></Show>
              <Show when={status()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show>
            </p>
            <Show when={!b().applies && b().reason}><p class="muted">{b().reason}</p></Show>
            <ApplyButton name={props.name} kind="bundle" />

            <Section title="Included by" count={b().included_by.length}>
              <ul class="rows included-by">
                <For each={b().included_by}>
                  {(n) => (
                    <li class="row">
                      {/* `machine` is the machine's own list (machine.toml), not a bundle. */}
                      <Show when={n !== "machine"} fallback={<><span>machine</span> <span class="muted">machine.toml</span></>}>
                        <A href={bundleHref(n)}>{n}</A>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Section>

            <Section title="Includes" count={b().includes.length}>
              <ul class="rows includes">
                <For each={b().includes}>{(n) => <li class="row"><A href={bundleHref(n)}>{n}</A></li>}</For>
              </ul>
            </Section>

            <Section title="Provides" count={b().packages.length}>
              <ul class="rows provides">
                <For each={b().packages}>
                  {(p) => (
                    <li class="row">
                      <StateBadge state={p.state} />
                      <A href={packageHref(p.name)}>{p.name}</A>
                      <Show when={!p.applies}><span class="muted reason">{p.reason}</span></Show>
                    </li>
                  )}
                </For>
              </ul>
            </Section>
          </>
        )}
      </Show>
    </section>
  );
}
