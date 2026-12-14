// `on:` (not delegated) handlers: a delegated one makes this module call delegateEvents() on import, which throws when nav.test.ts imports every panel without a DOM.
import { A, useNavigate, useSearchParams } from "@solidjs/router";
import { createMemo, For, Show } from "solid-js";
import { query } from "../../lib/api.ts";
import type { StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { filterTree } from "../_inventory/filter.ts";
import { FolderRows } from "../_inventory/FolderRows.tsx";
import { bundleHref } from "../_inventory/links.ts";
import { bundleTree, type Entry } from "../_inventory/tree.ts";
import { WindowedList } from "../_inventory/WindowedList.tsx";

const folderHref = (path: string) => (path ? `/bundles?folder=${encodeURIComponent(path)}` : "/bundles");
const one = (v: string | string[] | undefined) => (Array.isArray(v) ? v[0] : v) ?? "";
const NOUN: [string, string] = ["bundle", "bundles"];

type Info = { description: string | null; packages: number; applies: boolean };

export default function BundleList() {
  const status = query<StatusAll>(["status", "--all"]);
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const folder = () => one(params.folder).replace(/^\/+|\/+$/g, "");
  const q = () => one(params.q);
  const tree = createMemo(() => {
    const data = status()?.report.data;
    return data ? bundleTree(data) : undefined;
  });
  const info = createMemo(() => {
    const m = new Map<string, Info>();
    for (const b of status()?.report.data.bundles ?? []) {
      m.set(b.name, { description: b.description, packages: b.packages.length, applies: b.applies });
    }
    return m;
  });
  const crumbs = () => {
    const segs = folder() ? folder().split("/") : [];
    return segs.map((s, i) => ({ name: s, path: segs.slice(0, i + 1).join("/") }));
  };
  const open = (e: Entry) => navigate(bundleHref(e.name));

  const BundleRow = (p: { entry: Entry; showCategory: boolean }) => {
    const i = () => info().get(p.entry.name);
    return (
      <span class="pkg-row" classList={{ dimmed: i()?.applies === false }}>
        <A href={bundleHref(p.entry.name)}>{p.entry.name}</A>
        <Show when={p.showCategory && p.entry.category}>
          <span class="muted category">{p.entry.category}</span>
        </Show>
        <Show when={i()?.description}><span class="muted">{i()!.description}</span></Show>
        <span class="muted">{i()?.packages ?? 0} {i()?.packages === 1 ? "package" : "packages"}</span>
        <span class={i()?.applies ? "tone-ok" : "muted"}>{i()?.applies ? "applies" : "does not apply"}</span>
      </span>
    );
  };

  return (
    <section class="panel bundles">
      <h1>Bundles</h1>
      <Show when={status.error && !status()}>
        <ErrorSentence message={status.error!.message} code={status.error!.code} />
      </Show>
      <Show when={status.loading && !status()}>
        <p class="muted">Loading…</p>
      </Show>
      <Show when={tree()}>
        {(t) => {
          const current = () => t().folders.get(folder());
          const groups = createMemo(() => {
            const items = current()?.items ?? [];
            return [
              { id: "applies", title: "Applies here", items: items.filter((e) => e.applies), dimmed: false },
              { id: "not-here", title: "Not on this machine", items: items.filter((e) => !e.applies), dimmed: true },
            ].filter((g) => g.items.length > 0);
          });
          const matches = createMemo(() => filterTree(t(), folder(), q()));
          return (
            <>
              <nav class="crumbs" aria-label="Folder">
                <A href="/bundles" end>Bundles</A>
                <For each={crumbs()}>
                  {(c) => (
                    <>
                      {" › "}
                      <A href={folderHref(c.path)} end>{c.name}</A>
                    </>
                  )}
                </For>
                <Show when={status()}>{(a) => <AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} />}</Show>
              </nav>
              <Show
                when={!folder() || current()}
                fallback={
                  <p class="muted">
                    There is no folder <code>{folder()}</code>. <A href="/bundles">Back to Bundles</A>
                  </p>
                }
              >
                <input
                  type="search"
                  class="filter-box"
                  name="q"
                  aria-label="Filter bundles"
                  placeholder="Filter bundles"
                  value={q()}
                  on:input={(e) => setParams({ q: e.currentTarget.value || undefined }, { replace: true })}
                />
                <Show
                  when={q().trim()}
                  fallback={
                    <>
                      <Show when={t().all.length === 0}><p class="muted">No bundles.</p></Show>
                      <Show when={(current()?.subfolders.length ?? 0) > 0}>
                        <section class="inv-section" aria-label="Folders">
                          <h2>Folders <span class="count">{current()!.subfolders.length}</span></h2>
                          <FolderRows folders={current()!.subfolders} href={folderHref} noun={NOUN} />
                        </section>
                      </Show>
                      <For each={groups()}>
                        {(g) => (
                          <section class="inv-section" classList={{ dimmed: g.dimmed }} aria-label={g.title}>
                            <h2>{g.title} <span class="count">{g.items.length}</span></h2>
                            <WindowedList
                              label={g.title}
                              items={g.items}
                              itemKey={(e) => e.name}
                              onActivate={open}
                              row={(e) => <BundleRow entry={e} showCategory={false} />}
                            />
                          </section>
                        )}
                      </For>
                    </>
                  }
                >
                  <section class="inv-section" aria-label="Matches">
                    <h2>Matches <span class="count">{matches().items.length + matches().folders.length}</span></h2>
                    <Show when={matches().folders.length > 0}>
                      <FolderRows folders={matches().folders} href={folderHref} noun={NOUN} />
                    </Show>
                    <Show
                      when={matches().items.length > 0}
                      fallback={<Show when={matches().folders.length === 0}><p class="muted">Nothing matches “{q()}”.</p></Show>}
                    >
                      <WindowedList
                        label="Matching bundles"
                        items={matches().items}
                        itemKey={(e) => e.name}
                        onActivate={open}
                        row={(e) => <BundleRow entry={e} showCategory={true} />}
                      />
                    </Show>
                  </section>
                </Show>
              </Show>
            </>
          );
        }}
      </Show>
    </section>
  );
}
