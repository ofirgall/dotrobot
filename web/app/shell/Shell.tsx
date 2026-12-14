import { A, Route, useLocation, useNavigate } from "@solidjs/router";
import { createMemo, For, lazy, onCleanup, onMount, Show, Suspense, type ParentProps } from "solid-js";
import { client, query } from "../lib/api.ts";
import { isTyping } from "../lib/keys.ts";
import { loadErrors } from "../lib/report.ts";
import { getToken } from "../lib/token.ts";
import type { StatusAll } from "../lib/types.gen.ts";
import { PANELS } from "../panels/registry.ts";
import { RunHeader } from "../runs/RunHeader.tsx";
import { CommandBar } from "../ui/CommandBar.tsx";
import { ErrorSentence } from "../ui/ErrorSentence.tsx";
import { buildNav, panelAt, panelForKey } from "./nav.ts";

/** One route per registry entry: `path` and `path/*`, loading the panel on demand. */
export function panelRoutes() {
  return (
    <>
      <For each={PANELS}>
        {(def) => (
          <Route path={def.path === "/" ? "/" : [def.path, `${def.path}/*`]} component={lazy(def.component)} />
        )}
      </For>
      <Route path="/runs/:id" component={lazy(() => import("../runs/RunView.tsx").then((m) => ({ default: m.RunView })))} />
      <Route path="/edit/*target" component={lazy(() => import("../edit/index.tsx"))} />
      <Route path="*" component={NotFound} />
    </>
  );
}

function NotFound() {
  return (
    <section class="panel">
      <h1>Not found</h1>
      <p class="muted">There is no view at this address.</p>
    </section>
  );
}

/** The page around every panel: nav with attention counts, banner, load error gate, command bar. */
export function Shell(props: ParentProps) {
  if (!getToken()) return <NoToken />;
  const status = query<StatusAll>(["status", "--all"]);
  const nav = createMemo(() => buildNav(PANELS, status()?.report));
  const location = useLocation();
  const navigate = useNavigate();
  const current = () => panelAt(PANELS, location.pathname);
  // Panels other than Home need the model: when the repo does not load, say why instead.
  // The editor is exempt: fixing the broken file is the point.
  const blocking = () =>
    current()?.id === "home" || location.pathname.startsWith("/edit/") ? [] : loadErrors(status()?.report);
  client.setNavigate((to) => navigate(to));
  onCleanup(() => client.setNavigate(undefined));

  const onKey = (e: KeyboardEvent) => {
    if (e.altKey || e.ctrlKey || e.metaKey || isTyping(e.target)) return;
    const panel = panelForKey(PANELS, e.key);
    if (panel) navigate(panel.path);
  };
  // A run this tab starts opens its live view (web-runs).
  onCleanup(client.onOwnRunStarted((runId) => navigate(`/runs/${encodeURIComponent(runId)}`)));
  onMount(() => window.addEventListener("keydown", onKey));
  onCleanup(() => window.removeEventListener("keydown", onKey));

  return (
    <div class="shell" classList={{ offline: client.connection() === "closed" }}>
      <Show when={client.connection() === "closed"}>
        <div class="banner" role="alert">
          The server is not reachable. The data shown may be out of date; reconnecting…
        </div>
      </Show>
      <nav aria-label="Views">
        <strong class="brand">dots</strong>
        <ul>
          <For each={nav()}>
            {(item) => (
              <li>
                <A href={item.path} end={item.path === "/"} activeClass="current">
                  <span class="key">{item.order}</span> {item.title}
                  <Show when={item.count > 0}><span class="badge" title="Items needing attention">{item.count}</span></Show>
                </A>
              </li>
            )}
          </For>
        </ul>
        <Show when={client.serverVersion()}>{(v) => <small class="muted version">dots {v()}</small>}</Show>
      </nav>
      <RunHeader />
      <main>
        <Show when={blocking().length === 0} fallback={<LoadError errors={blocking()} />}>
          <Suspense fallback={<p class="muted">Loading…</p>}>{props.children}</Suspense>
        </Show>
      </main>
      <CommandBar />
    </div>
  );
}

function LoadError(props: { errors: ReturnType<typeof loadErrors> }) {
  return (
    <section class="panel">
      <h1>The repo could not be loaded</h1>
      <p class="muted">This view needs the repo. Fix the errors below; Home lists them too.</p>
      <For each={props.errors}>{(e) => <ErrorSentence {...e} />}</For>
    </section>
  );
}

function NoToken() {
  return (
    <main class="panel">
      <h1>No access token</h1>
      <p>
        Open the address that <code>dots web</code> printed (it ends in <code>#t=…</code>), or run <code>dots web</code> again.
      </p>
    </main>
  );
}
