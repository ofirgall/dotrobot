import { A } from "@solidjs/router";
import { createMemo, For, Show, type JSX } from "solid-js";
import { query } from "../../lib/api.ts";
import { failed, type ReportError } from "../../lib/report.ts";
import type { ConfigReport, StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { ApplyButton } from "../_inventory/ApplyButton.tsx";
import { bundleHref, filesHref, packageHref, todoHref } from "../_inventory/links.ts";
import { categoryOf } from "../_inventory/tree.ts";

const HISTORY_SHOWN = 10;

type Candidate = { id: string; installed?: string | null; outcome?: string; reason?: string | null };
type Provider = { chosen?: { id?: string } | null; candidates?: Candidate[]; ranking?: string | null } | null;

const show = (v: unknown): string => (v === null || v === undefined ? "—" : typeof v === "string" ? v : JSON.stringify(v));

function Section(props: { title: string; count?: number; children: JSX.Element }) {
  return (
    <section class="page-section" aria-label={props.title}>
      <h2>
        {props.title}
        <Show when={props.count !== undefined}> <span class="count">{props.count}</span></Show>
      </h2>
      {props.children}
    </section>
  );
}

const None = () => <p class="muted">None.</p>;

export default function PackagePage(props: { name: string }) {
  const pkg = query<StatusAll>(["status", props.name]);
  const all = query<StatusAll>(["status", "--all"]);
  const config = query<ConfigReport>(["config", "list"]);
  const data = () => pkg()?.report.data;
  const errors = () => (pkg() && failed(pkg()!.report) ? (pkg()!.report.errors as ReportError[]) : []);

  // The package's directory comes from `status --all`: `status <pkg>` does not carry it.
  const category = createMemo(() => {
    const d = all()?.report.data;
    const hit =
      d?.items?.find((i) => i.area === "packages" && i.name === props.name) ??
      d?.unselected?.find((u) => u.name === props.name);
    return hit ? { dir: hit.path, category: categoryOf(hit.path, props.name) } : undefined;
  });
  const settings = createMemo(() => (config()?.report.data.settings ?? []).filter((s) => s.package === props.name));
  const provider = () => (data()?.provider ?? null) as Provider;

  return (
    <section class="panel package-page">
      <nav class="crumbs" aria-label="Location">
        <A href="/packages" end>Packages</A> › <span>{props.name}</span>
      </nav>
      <h1>{props.name}</h1>
      <Show when={pkg.error && !pkg()}>
        <ErrorSentence message={pkg.error!.message} code={pkg.error!.code} />
      </Show>
      <Show when={pkg.loading && !pkg()}>
        <p class="muted">Loading…</p>
      </Show>
      <For each={errors()}>
        {(e) => <ErrorSentence message={e.message} code={e.code} hint={e.hint} provenance={e.provenance} />}
      </For>
      <Show when={pkg() && errors().length === 0 && data()}>
        {(d) => (
          <>
            <p class="page-head">
              <Show when={d().state}>{(s) => <StateBadge state={s()} />}</Show>
              <Show when={d().description}>{(t) => <span>{t()}</span>}</Show>
              <Show when={pkg()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show>
            </p>
            <Show when={category()?.category && category()?.dir}>
              {(dir) => <p class="directory">Directory: <code>{dir()}</code></p>}
            </Show>
            <Show when={d().detail}><p class="muted">{d().detail}</p></Show>
            <ApplyButton name={props.name} kind="package" />

            <Section title="Why it is here">
              <Show when={d().inclusion} fallback={<p class="muted">Not included on this machine.</p>}>
                <p>{d().inclusion}</p>
              </Show>
            </Section>

            <Section title="Conditions" count={d().conditions?.length ?? 0}>
              <Show when={(d().conditions ?? []).length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={d().conditions}>
                    {(c) => (
                      <li class="row">
                        <span class={c.applies ? "tone-ok" : "tone-err"}>{c.applies ? "✓ applies" : "✗ does not apply"}</span>
                        <span>{c.text || `only when ${c.expr}`}</span>
                        <Show when={c.from}><span class="muted">(from {c.from})</span></Show>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Provider">
              <Show when={provider()} fallback={<p class="muted">No provider (nothing to install).</p>}>
                {(p) => (
                  <>
                    <p>
                      <Show when={p().chosen?.id} fallback={<span class="muted">No provider chosen.</span>}>
                        Chosen: <strong>{p().chosen!.id}</strong>
                      </Show>
                      <Show when={p().ranking}> <span class="muted">({p().ranking})</span></Show>
                    </p>
                    <ul class="rows">
                      <For each={p().candidates ?? []}>
                        {(c) => (
                          <li class="row">
                            <strong>{c.id}</strong>
                            <span>{c.outcome}</span>
                            <Show when={c.installed}><span class="muted">installed {c.installed}</span></Show>
                            <Show when={c.reason}><span class="muted">{c.reason}</span></Show>
                          </li>
                        )}
                      </For>
                    </ul>
                  </>
                )}
              </Show>
            </Section>

            <Section title="Versions">
              <Show when={d().versions} fallback={<None />}>
                {(v) => (
                  <dl class="kv">
                    <dt>installed</dt><dd>{show(v().installed)}</dd>
                    <dt>latest</dt><dd>{show(v().latest)}</dd>
                    <dt>locked</dt><dd>{show(v().locked)}</dd>
                    <dt>wanted</dt><dd>{show(v().wanted)}</dd>
                  </dl>
                )}
              </Show>
            </Section>

            <Section title="Configuration" count={settings().length}>
              <Show when={config.error && !config()}>
                <ErrorSentence message={config.error!.message} code={config.error!.code} />
              </Show>
              <Show when={settings().length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={settings()}>
                    {(s) => (
                      <li class="row">
                        <code>{s.key}</code>
                        <span>{s.secret || s.redacted ? "•••• (hidden)" : show(s.value)}</span>
                        <span class="muted">set at {s.scope ?? "default"}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Depends on" count={d().depends_on?.length ?? 0}>
              <Show when={(d().depends_on ?? []).length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={d().depends_on}>
                    {(p) => (
                      <li class="row">
                        <StateBadge state={p.state} />
                        <A href={packageHref(p.name)}>{p.name}</A>
                        <Show when={p.constraint}><span class="muted">{p.constraint}</span></Show>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Needed by">
              <h3>Packages <span class="count">{d().needed_by?.packages.length ?? 0}</span></h3>
              <Show when={(d().needed_by?.packages ?? []).length > 0} fallback={<None />}>
                <ul class="rows needed-by-packages">
                  <For each={d().needed_by?.packages}>
                    {(p) => (
                      <li class="row">
                        <A href={packageHref(p.name)}>{p.name}</A>
                        <Show when={p.constraint}><span class="muted">{p.constraint}</span></Show>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
              <h3>Bundles <span class="count">{d().needed_by?.bundles.length ?? 0}</span></h3>
              <Show when={(d().needed_by?.bundles ?? []).length > 0} fallback={<None />}>
                <ul class="rows needed-by-bundles">
                  <For each={d().needed_by?.bundles}>
                    {(b) => <li class="row"><A href={bundleHref(b.name)}>{b.name}</A></li>}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Files" count={d().files?.length ?? 0}>
              <Show when={(d().files ?? []).length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={d().files}>
                    {(f) => (
                      <li class="row">
                        <StateBadge state={f.state} />
                        <A href={filesHref(f.name)}>{f.name}</A>
                        <Show when={f.detail}><span class="muted">{f.detail}</span></Show>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Todos" count={d().todos?.length ?? 0}>
              <Show when={(d().todos ?? []).length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={d().todos}>
                    {(t) => (
                      <li class="row">
                        <StateBadge state={t.state} />
                        <A href={todoHref(t.name)}>{t.name}</A>
                        <Show when={t.detail}><span class="muted">{t.detail}</span></Show>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </Section>

            <Section title="Recent history" count={d().history?.length ?? 0}>
              <Show when={(d().history ?? []).length > 0} fallback={<None />}>
                <ul class="rows">
                  <For each={(d().history ?? []).slice(0, HISTORY_SHOWN)}>
                    {(h) => (
                      <li class="row">
                        <span class="muted">{h.ts}</span>
                        <span>{h.op}</span>
                        <Show when={h.provider}><span class="muted">{h.provider}</span></Show>
                        <Show when={h.from}><span class="muted">{h.from} →</span></Show>
                        <Show when={h.to}><span>{h.to}</span></Show>
                        <Show when={h.exit}><span class="tone-err">exit {h.exit}</span></Show>
                      </li>
                    )}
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
