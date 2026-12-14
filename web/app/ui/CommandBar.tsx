import { Show } from "solid-js";
import { client } from "../lib/api.ts";

/** The last action's command line and headline (and exit code), and short notices such as "An action is already running." */
export function CommandBar() {
  const run = () => client.lastRun();
  return (
    <footer class="command-bar" aria-live="polite">
      <Show when={client.notice()}>
        {(text) => (
          <span class="notice">
            {text()}{" "}
            <button type="button" class="link" onClick={client.dismissNotice}>
              dismiss
            </button>
          </span>
        )}
      </Show>
      <Show when={run()} fallback={<span class="muted">No action run yet.</span>}>
        {(r) => (
          <span class="last-run">
            <code>{r().commandLine}</code>
            <Show when={r().running} fallback={<span> {r().headline} (exit {r().exit})</span>}>
              <span> running…</span>
            </Show>
          </span>
        )}
      </Show>
    </footer>
  );
}
