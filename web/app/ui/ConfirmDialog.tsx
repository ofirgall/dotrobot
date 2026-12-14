import { onMount, type JSX } from "solid-js";

/**
 * Asks before an action. "No" has the focus, so pressing Enter cancels; Escape cancels too.
 * Render it only while the question is open.
 */
export function ConfirmDialog(props: {
  title: string;
  children?: JSX.Element;
  yesLabel?: string;
  noLabel?: string;
  onYes: () => void;
  onNo: () => void;
}) {
  let no: HTMLButtonElement | undefined;
  onMount(() => no?.focus());
  return (
    <div class="backdrop">
      <div
        class="dialog"
        role="alertdialog"
        aria-modal="true"
        aria-label={props.title}
        onKeyDown={(e) => e.key === "Escape" && props.onNo()}
      >
        <h2>{props.title}</h2>
        <div class="dialog-body">{props.children}</div>
        <div class="dialog-actions">
          <button type="button" onClick={props.onYes}>{props.yesLabel ?? "Yes"}</button>
          <button type="button" class="default" ref={no} onClick={props.onNo}>{props.noLabel ?? "No"}</button>
        </div>
      </div>
    </div>
  );
}
