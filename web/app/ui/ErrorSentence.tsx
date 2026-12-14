import { Show } from "solid-js";
import { where, type Provenance } from "../lib/report.ts";

/** An error as a sentence, with its code (and file and line, when it has them) in the details. */
export function ErrorSentence(props: { message: string; code: string; provenance?: Provenance[]; hint?: string }) {
  const at = () => where(props.provenance?.find((p) => p.file));
  return (
    <div class="error-sentence" role="alert">
      <p>{props.message}</p>
      <Show when={props.hint}>
        <p class="muted">{props.hint}</p>
      </Show>
      <p class="muted details">
        <code>{props.code}</code>
        <Show when={at()}>
          {" "}
          at <code>{at()}</code>
        </Show>
      </p>
    </div>
  );
}
