import { A, useNavigate, useSearchParams } from "@solidjs/router";
import { createMemo, For, Show } from "solid-js";
import { query } from "../../lib/api.ts";
import type { StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { packageHref } from "../_inventory/links.ts";
import { filterTree } from "../_inventory/filter.ts";
import { packageTree, type Entry, type FolderSummary } from "../_inventory/tree.ts";
import { WindowedList } from "../_inventory/WindowedList.tsx";
import { entryKey, folderSections, topSections, type Section } from "./model.ts";
import { dwellPrefetch } from "./prefetch.ts";

const folderHref = (path: string) => (path ? `/packages?folder=${encodeURIComponent(path)}` : "/packages");

const one = (v: string | string[] | undefined) => (Array.isArray(v) ? v[0] : v) ?? "";

function PackageRow(props: { entry: Entry; showCategory: boolean }) {
  const { start, cancel } = dwellPrefetch(() => props.entry.name);
  return (
    <span
      class="pkg-row"
      classList={{ dimmed: props.entry.kind === "unselected" }}
      onMouseEnter={start}
      onMouseLeave={cancel}
      onFocusIn={start}
      onFocusOut={cancel}
    >
      <Show when={props.entry.state}>{(s) => <StateBadge state={s()} />}</Show>
      <A href={packageHref(props.entry.name)}>{props.entry.name}</A>
      <Show when={props.showCategory && props.entry.category}>
        <span class="muted category">{props.entry.category}</span>
      </Show>
    </span>
  );
}

function FolderRows(props: { folders: FolderSummary[] }) {
  return (
    <ul class="rows folder-rows">
      <For each={props.folders}>
        {(f) => (
          <li class="row">
            <A href={folderHref(f.path)}>{f.name}</A>
            <span class="muted">{f.items} {f.items === 1 ? "package" : "packages"}</span>
            <Show when={f.attention > 0}>
              <span class="folder-attention tone-warn">{f.attention} need attention</span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}

export default function PackageList() {
  const status = query<StatusAll>(["status", "--all"]);
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const folder = () => one(params.folder).replace(/^\/+|\/+$/g, "");
  const q = () => one(params.q);
  const tree = createMemo(() => {
    const data = status()?.report.data;
    return data ? packageTree(data) : undefined;
  });
  const open = (e: Entry) => navigate(packageHref(e.name));

  const crumbs = () => {
    const segs = folder() ? folder().split("/") : [];
    return segs.map((s, i) => ({ name: s, path: segs.slice(0, i + 1).join("/") }));
  };

  return (
    <section class="panel packages">
      <h1>Packages</h1>
      <Show when={status.error && !status()}>
        <ErrorSentence message={status.error!.message} code={status.error!.code} />
      </Show>
      <Show when={status.loading && !status()}>
        <p class="muted">Loading…</p>
      </Show>
      <Show when={tree()}>
        {(t) => {
          const current = () => t().folders.get(folder());
          const sections = createMemo(() => (folder() ? (current() ? folderSections(current()!) : []) : topSections(t())));
          const SectionView = (p: { s: Section }) => (
            <section class="inv-section" classList={{ dimmed: p.s.dimmed }} aria-label={p.s.title}>
              <h2>{p.s.title} <span class="count">{p.s.items.length}</span></h2>
              <WindowedList
                label={p.s.title}
                items={p.s.items}
                itemKey={entryKey}
                onActivate={open}
                row={(e) => <PackageRow entry={e} showCategory={t().categorized && (p.s.id === "attention" || p.s.id === "unused") && !folder()} />}
              />
            </section>
          );
          const matches = createMemo(() => filterTree(t(), folder(), q()));
          return (
            <>
              <nav class="crumbs" aria-label="Folder">
                <A href="/packages" end>Packages</A>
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
                    There is no folder <code>{folder()}</code>. <A href="/packages">Back to Packages</A>
                  </p>
                }
              >
                <input
                  type="search"
                  class="filter-box"
                  aria-label="Filter packages"
                  placeholder="Filter packages"
                  value={q()}
                  onInput={(e) => setParams({ q: e.currentTarget.value || undefined }, { replace: true })}
                />
                <Show
                  when={q().trim()}
                  fallback={
                    <>
                      <Show when={t().all.length === 0}>
                        <p class="muted">No packages.</p>
                      </Show>
                      <For each={sections().filter((s) => s.id === "attention")}>
                        {(s) => <SectionView s={s} />}
                      </For>
                      <Show when={(current()?.subfolders.length ?? 0) > 0}>
                        <section class="inv-section" aria-label="Folders">
                          <h2>Folders <span class="count">{current()!.subfolders.length}</span></h2>
                          <FolderRows folders={current()!.subfolders} />
                        </section>
                      </Show>
                      <For each={sections().filter((s) => s.id !== "attention")}>
                        {(s) => <SectionView s={s} />}
                      </For>
                    </>
                  }
                >
                  <section class="inv-section" aria-label="Matches">
                    <h2>
                      Matches <span class="count">{matches().items.length + matches().folders.length}</span>
                    </h2>
                    <Show when={matches().folders.length > 0}>
                      <FolderRows folders={matches().folders} />
                    </Show>
                    <Show
                      when={matches().items.length > 0}
                      fallback={<Show when={matches().folders.length === 0}><p class="muted">Nothing matches “{q()}”.</p></Show>}
                    >
                      <WindowedList
                        label="Matching packages"
                        items={matches().items}
                        itemKey={entryKey}
                        onActivate={open}
                        row={(e) => <PackageRow entry={e} showCategory={true} />}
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
