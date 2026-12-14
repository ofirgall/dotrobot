// A unified diff as a table: old and new line numbers, a +/-/space symbol column, and CSS
// classes. Text only (no innerHTML); the symbol means the state never rests on color alone.
import { For } from "solid-js";

export type DiffKind = "add" | "del" | "context" | "hunk" | "meta" | "changed";
export type DiffLine = { kind: DiffKind; text: string; oldNo: number | null; newNo: number | null };

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/** Hunk headers give the line counts, so `--- x` inside a hunk is a deletion, not a file header. */
export function parseUnifiedDiff(text: string): DiffLine[] {
  const out: DiffLine[] = [];
  const lines = text.split("\n");
  if (lines.length && lines[lines.length - 1] === "") lines.pop();
  let oldNo = 0;
  let newNo = 0;
  let oldLeft = 0;
  let newLeft = 0;
  for (const raw of lines) {
    const h = HUNK.exec(raw);
    if (oldLeft <= 0 && newLeft <= 0 || h) {
      if (h) {
        oldNo = Number(h[1]);
        newNo = Number(h[3]);
        oldLeft = Number(h[2] ?? 1);
        newLeft = Number(h[4] ?? 1);
        out.push({ kind: "hunk", text: raw, oldNo: null, newNo: null });
      } else {
        out.push({ kind: "meta", text: raw, oldNo: null, newNo: null });
      }
    } else if (raw.startsWith("\\")) {
      out.push({ kind: "meta", text: raw, oldNo: null, newNo: null });
    } else if (raw.startsWith("+")) {
      out.push({ kind: "add", text: raw.slice(1), oldNo: null, newNo: newNo++ });
      newLeft--;
    } else if (raw.startsWith("-")) {
      out.push({ kind: "del", text: raw.slice(1), oldNo: oldNo++, newNo: null });
      oldLeft--;
    } else {
      out.push({ kind: "context", text: raw.startsWith(" ") ? raw.slice(1) : raw, oldNo: oldNo++, newNo: newNo++ });
      oldLeft--;
      newLeft--;
    }
  }
  return out;
}

const SYMBOL: Record<DiffKind, string> = { add: "+", del: "-", context: " ", hunk: "", meta: "", changed: "~" };

/** Either unified diff `text`, or ready-made `lines` (e.g. from `status <pkg>`'s structured diff). */
export function Diff(props: { text?: string; lines?: DiffLine[] }) {
  const lines = () => props.lines ?? parseUnifiedDiff(props.text ?? "");
  return (
    <table class="diff">
      <tbody>
        <For each={lines()}>
          {(l) => (
            <tr class={`diff-${l.kind}`}>
              <td class="diff-no">{l.oldNo ?? ""}</td>
              <td class="diff-no">{l.newNo ?? ""}</td>
              <td class="diff-sym">{SYMBOL[l.kind]}</td>
              <td class="diff-text">
                <pre>{l.text}</pre>
              </td>
            </tr>
          )}
        </For>
      </tbody>
    </table>
  );
}
