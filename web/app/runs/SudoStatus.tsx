import { createSignal, For, Show } from "solid-js";
import type { SudoSkipped, SudoStatus as Sudo } from "./model.ts";

/** What a sudo `skipped` reason means, as one sentence. */
export function skippedSentence(reason: string): string {
  switch (reason) {
    case "not-requested": return "Steps that need sudo were left alone: this run did not ask for sudo.";
    case "no-prompt-available": return "Steps that need sudo were skipped: there is no way to ask for the password here.";
    case "declined": return "Steps that need sudo were skipped because the password dialog was cancelled or refused.";
    case "dependency-not-applied": return "Steps that need sudo were skipped because a package they depend on is not applied yet.";
    default: return "Some steps that need sudo were skipped.";
  }
}

function authorizedSentence(method: string | null): string {
  return method === "cached" ? "sudo already authorized" : "sudo access granted";
}

/** Copy `text`; with no clipboard (an insecure context) select it in `fallback` instead. */
async function copy(text: string, fallback: HTMLElement | undefined): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    if (fallback) {
      const sel = window.getSelection?.();
      const range = document.createRange();
      range.selectNodeContents(fallback);
      sel?.removeAllRanges();
      sel?.addRange(range);
    }
    return false;
  }
}

/**
 * The sudo part of a run (design R6): the state from the `sudo` events, and the steps left alone
 * with the command that runs them in a terminal. There is no password field anywhere: the
 * password is entered in the system dialog or the terminal, never in the page.
 */
export function SudoStatus(props: { sudo: Sudo; skipped?: SudoSkipped }) {
  let code: HTMLElement | undefined;
  const [copied, setCopied] = createSignal<boolean>();
  return (
    <Show when={props.sudo.status !== "none" || props.skipped}>
      <section class="run-sudo" aria-label="Sudo">
        <Show when={props.sudo.status === "prompting"}>
          <p class="sudo-state prompting" role="status">
            {(props.sudo as { method: string | null }).method === "askpass"
              ? "Answer the password dialog on this machine"
              : "Waiting for the sudo password in the terminal where dots web is running"}
          </p>
        </Show>
        <Show when={props.sudo.status === "authorized"}>
          <p class="sudo-state authorized">{authorizedSentence((props.sudo as { method: string | null }).method)}</p>
        </Show>
        <Show when={props.sudo.status === "denied"}>
          <p class="sudo-state denied" role="alert">
            {(props.sudo as { method: string | null }).method === "terminal"
              ? "The sudo password was refused"
              : "The password dialog was cancelled or refused"}
          </p>
        </Show>
        <Show when={props.skipped}>
          {(sk) => (
            <div class="sudo-skipped">
              <p>{skippedSentence(sk().reason)}</p>
              <Show when={sk().steps.length > 0}>
                <ul class="skipped-steps">
                  <For each={sk().steps}>
                    {(s) => <li><span>{s.name}</span> <span class="muted">{s.what}{s.provider ? ` via ${s.provider}` : ""}</span></li>}
                  </For>
                </ul>
              </Show>
              <Show when={sk().hint}>
                <p>
                  Run this in a terminal to do them: <code ref={code} class="hint-command">{sk().hint}</code>{" "}
                  <button type="button" class="copy" onClick={async () => setCopied(await copy(sk().hint, code))}>
                    {copied() === true ? "Copied" : "Copy"}
                  </button>
                  <Show when={copied() === false}><span class="muted"> Selected: copy it with the keyboard</span></Show>
                </p>
              </Show>
            </div>
          )}
        </Show>
      </section>
    </Show>
  );
}
