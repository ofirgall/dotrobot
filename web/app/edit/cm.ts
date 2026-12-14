// CodeMirror 6, loaded on demand (the only module that imports it besides diff.ts). Languages are
// dynamic imports of their own; `text` loads nothing.
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { type Diagnostic, lintGutter, setDiagnostics } from "@codemirror/lint";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { drawSelection, EditorView, keymap, lineNumbers } from "@codemirror/view";
import { bracketMatching, defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { lineCol, offsetOf } from "./model.ts";
import type { Editor, EditorFactory, Shown } from "./adapter.ts";

async function languageExtension(language: string): Promise<Extension> {
  switch (language) {
    case "toml": {
      const [{ StreamLanguage }, { toml }] = await Promise.all([
        import("@codemirror/language"),
        import("@codemirror/legacy-modes/mode/toml"),
      ]);
      return StreamLanguage.define(toml);
    }
    case "markdown":
      return (await import("@codemirror/lang-markdown")).markdown();
    case "json":
      return (await import("@codemirror/lang-json")).json();
    case "yaml":
      return (await import("@codemirror/lang-yaml")).yaml();
    default:
      return [];
  }
}

export const createCm: EditorFactory = async (o) => {
  const lang = await languageExtension(o.language);
  const mode = new Compartment();
  const modeOf = (ro: boolean) => [EditorState.readOnly.of(ro), EditorView.editable.of(!ro)];
  let programmatic = false;
  let destroyed = false;
  // The problems with their current offsets; a problem goes away when its line is edited.
  let shown: { from: number; to: number; severity: string; code: string; message: string }[] = [];

  const toDiagnostics = (view: EditorView): Diagnostic[] =>
    shown.map((p) => ({
      from: p.from,
      to: p.to,
      severity: p.severity === "error" ? "error" : p.severity === "warning" ? "warning" : "info",
      message: p.message,
      source: p.code,
    }));
  const report = (view: EditorView) => {
    const text = view.state.doc.toString();
    o.onProblems(
      shown.map((p): Shown => ({ severity: p.severity, code: p.code, message: p.message, line: lineCol(text, p.from).line })),
    );
  };

  const view = new EditorView({
    parent: o.parent,
    state: EditorState.create({
      doc: o.doc,
      extensions: [
        o.nonce ? EditorView.cspNonce.of(o.nonce) : [],
        lineNumbers(),
        lintGutter(),
        history(),
        drawSelection(),
        bracketMatching(),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        keymap.of([
          { key: "Mod-s", preventDefault: true, run: () => (o.onSave(), true) },
          ...defaultKeymap,
          ...historyKeymap,
          indentWithTab,
        ]),
        lang,
        mode.of(modeOf(o.readOnly)),
        EditorView.updateListener.of((u) => {
          if (!u.docChanged) return;
          if (shown.length > 0) {
            const old = u.startState.doc;
            const touched: [number, number][] = [];
            u.changes.iterChangedRanges((fromA, toA) => touched.push([fromA, toA]));
            const before = shown.length;
            shown = shown
              .filter((p) => {
                const line = old.lineAt(Math.min(p.from, old.length));
                return !touched.some(([a, b]) => a <= line.to && b >= line.from);
              })
              .map((p) => ({ ...p, from: u.changes.mapPos(p.from), to: u.changes.mapPos(p.to) }));
            queueMicrotask(() => {
              if (destroyed) return;
              view.dispatch(setDiagnostics(view.state, toDiagnostics(view)));
              if (shown.length !== before) report(view);
            });
          }
          if (!programmatic) o.onChange(u.state.doc.toString());
        }),
      ],
    }),
  });

  const editor: Editor = {
    getDoc: () => view.state.doc.toString(),
    setDoc(text) {
      const cur = lineCol(view.state.doc.toString(), view.state.selection.main.head);
      const head = offsetOf(text, cur.line, cur.col);
      shown = [];
      programmatic = true;
      try {
        view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: head } });
        view.dispatch(setDiagnostics(view.state, []));
      } finally {
        programmatic = false;
      }
    },
    setReadOnly(on) {
      view.dispatch({ effects: mode.reconfigure(modeOf(on)) });
    },
    setProblems(list) {
      const text = view.state.doc.toString();
      shown = list.map((p) => {
        const from = offsetOf(text, p.line, p.col);
        return { from, to: Math.min(text.length, from + 1), severity: p.severity, code: p.code, message: p.message };
      });
      view.dispatch(setDiagnostics(view.state, toDiagnostics(view)));
    },
    focus: () => view.focus(),
    destroy() {
      destroyed = true;
      view.destroy();
    },
  };
  return editor;
};
