import { Show } from "solid-js";
import type { Answer } from "../../lib/api.ts";
import { failed } from "../../lib/report.ts";
import { STATES } from "../../lib/states.ts";
import type { SourcesReport } from "../../lib/types.gen.ts";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";

/** "3 commits behind", "up to date", or "behind unknown". */
export const behindText = (n: number | null | undefined): string =>
  n == null ? "behind unknown" : n === 0 ? "up to date" : `${n} ${n === 1 ? "commit" : "commits"} behind`;

/** A source or copy state: the badge when the word is in the state vocabulary, else plain text. */
export function SourceState(props: { state: string }) {
  return (
    <Show when={props.state in STATES} fallback={<span class="muted">{props.state}</span>}>
      <StateBadge state={props.state} />
    </Show>
  );
}

/** The "not available yet" case (as the TUI: `not-implemented`; the server's `command-not-allowed` reads the same). */
export const unavailable = (a: Answer<SourcesReport> | undefined, err: { code: string } | undefined): boolean =>
  (err !== undefined && err.code === "command-not-allowed") ||
  (a !== undefined && failed(a.report) && a.report.errors.some((e) => e.code === "not-implemented" || e.code === "command-not-allowed"));

/** What to show in place of the data when the report is missing or failed; undefined when there is data. */
export function SourcesProblem(props: { answer: Answer<SourcesReport> | undefined; error: { code: string; message: string } | undefined; loading: boolean }) {
  return (
    <>
      <Show when={unavailable(props.answer, props.error)}><p class="not-available">Sharing is not available yet.</p></Show>
      <Show when={!unavailable(props.answer, props.error)}>
        <Show when={props.error && !props.answer}><ErrorSentence message={props.error!.message} code={props.error!.code} /></Show>
        <Show when={props.answer && failed(props.answer.report)}>
          <ErrorSentence message={props.answer!.report.errors[0]!.message} code={props.answer!.report.errors[0]!.code} hint={props.answer!.report.errors[0]!.hint} />
        </Show>
        <Show when={props.loading && !props.answer}><p class="muted">Loading…</p></Show>
      </Show>
    </>
  );
}
