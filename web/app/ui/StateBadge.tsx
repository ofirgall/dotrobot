import { stateInfo } from "../lib/states.ts";

/** A state as symbol and word, so it reads without color. */
export function StateBadge(props: { state: string }) {
  const info = () => stateInfo(props.state);
  return (
    <span class={`state tone-${info().tone}`}>
      <span class="state-symbol" aria-hidden="true">{info().symbol}</span>
      <span class="state-word">{info().word}</span>
    </span>
  );
}
