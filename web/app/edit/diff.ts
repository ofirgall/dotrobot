// The side-by-side diff of my text against the file on disk (`@codemirror/merge`, loaded on Diff).
import { MergeView } from "@codemirror/merge";
import { EditorView } from "@codemirror/view";
import { EditorState } from "@codemirror/state";
import type { DiffFactory } from "./adapter.ts";

export const createDiff: DiffFactory = async (parent, mine, disk) => {
  const nonce = document.querySelector<HTMLMetaElement>('meta[name="csp-nonce"]')?.content;
  const ext = [
    EditorView.editable.of(false),
    EditorState.readOnly.of(true),
    ...(nonce ? [EditorView.cspNonce.of(nonce)] : []),
  ];
  const view = new MergeView({
    a: { doc: mine, extensions: ext },
    b: { doc: disk, extensions: ext },
    parent,
  });
  return { destroy: () => view.destroy() };
};
