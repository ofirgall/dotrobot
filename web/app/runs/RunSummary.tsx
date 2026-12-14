import { A } from "@solidjs/router";
import { For, Show } from "solid-js";
import { headlineOf } from "../lib/api.ts";
import type { ReportError } from "../lib/report.ts";
import { historyHref } from "../panels/history/model.ts";
import { ErrorSentence } from "../ui/ErrorSentence.tsx";
import { counts, type RunState, type Step } from "./model.ts";

/** The error for a failed step: the report's error that names it, else the step's own first line. */
function errorFor(step: Step, errors: ReportError[]): ReportError {
  const names = step.results?.filter((r) => r.state === "failed").map((r) => r.package) ?? [step.title];
  const hit = errors.find((e) => names.some((n) => e.message.includes(`\`${n}\``)));
  if (hit) return hit;
  return { code: "step-failed", message: `${step.title} failed${step.error ? `: ${step.error.split("\n")[0]}` : ""}`, hint: "", provenance: [] };
}

/** What a finished run says: the headline, the counts, the failed steps and a link to History. */
export function RunSummary(props: { state: RunState }) {
  const result = () => props.state.result!;
  const c = () => counts(props.state);
  const headline = () => (result().interrupted ? "Interrupted" : headlineOf(result().report));
  const errors = () => result().report.errors as ReportError[];
  const failedSteps = () => props.state.steps.filter((s) => s.state === "failed");
  return (
    <section class="run-summary" aria-label="Summary" classList={{ interrupted: result().interrupted, failed: !result().interrupted && result().exit !== 0 }}>
      <h2>{headline()}</h2>
      <Show when={result().interrupted}>
        <p class="muted">The run was stopped before it finished. What was already applied stays applied.</p>
      </Show>
      <p class="run-counts">
        <span class="changed">{c().changed} changed</span>{" · "}
        <span class="failed">{c().failed} failed</span>{" · "}
        <span class="skipped">{c().skipped} skipped</span>
      </p>
      <For each={failedSteps()}>
        {(s) => {
          const e = () => errorFor(s, errors());
          return (
            <div class="failed-step">
              <h3>{s.title}</h3>
              <ErrorSentence message={e().message} code={e().code} hint={e().hint} provenance={e().provenance} />
            </div>
          );
        }}
      </For>
      <Show when={failedSteps().length === 0 && result().exit !== 0 && !result().interrupted}>
        <For each={errors()}>{(e) => <ErrorSentence message={e.message} code={e.code} hint={e.hint} provenance={e.provenance} />}</For>
      </Show>
      <Show when={props.state.journalId}>
        {(id) => <p><A href={historyHref(id())}>See this run in History</A></p>}
      </Show>
    </section>
  );
}
