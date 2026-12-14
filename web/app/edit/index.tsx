// `/edit/<target>`: the page editor (web-editor). This module is a lazy route chunk; CodeMirror
// itself is a further dynamic import (cm.ts, diff.ts), so the entry bundle has none of it.
import { useBeforeLeave, useParams } from "@solidjs/router";
import { batch, createEffect, createMemo, createSignal, For, on, onCleanup, onMount, Show, untrack } from "solid-js";
import { ApiFailure, client } from "../lib/api.ts";
import type { ReportError } from "../lib/report.ts";
import type { EditFile, EditWritten } from "../lib/wire.ts";
import { ConfirmDialog } from "../ui/ConfirmDialog.tsx";
import { ErrorSentence } from "../ui/ErrorSentence.tsx";
import type { DiffFactory, Editor, EditorFactory, Shown } from "./adapter.ts";
import * as model from "./model.ts";

const loadEditor: EditorFactory = async (o) => (await import("./cm.ts")).createCm(o);
const loadDiff: DiffFactory = async (p, a, b) => (await import("./diff.ts")).createDiff(p, a, b);

const nonce = () => document.querySelector<HTMLMetaElement>('meta[name="csp-nonce"]')?.content;

/** The override address a followed item's hint names (`Run \`dots edit pkg:shell\` instead`), if the report has one. */
function overrideAddress(items: unknown[]): string | undefined {
  for (const it of items) {
    const hint = (it as { hint?: unknown }).hint;
    const m = typeof hint === "string" ? /dots edit (\S+?)`/.exec(hint) : null;
    if (m) return m[1];
  }
  return undefined;
}

export type EditPageProps = {
  target: string;
  /** Tests inject fakes here. */
  editor?: EditorFactory;
  diff?: DiffFactory;
};

export function EditPage(props: EditPageProps) {
  const [file, setFile] = createSignal<EditFile>();
  const [warnings, setWarnings] = createSignal<ReportError[]>([]);
  const [failure, setFailure] = createSignal<ReportError[] | string>();
  const [loading, setLoading] = createSignal(true);
  const [state, setState] = createSignal<model.EditState>();
  const [problems, setProblems] = createSignal<Shown[]>([]);
  const [saved, setSaved] = createSignal<{ valid: boolean; had: number }>();
  const [saveError, setSaveError] = createSignal<ReportError | string>();
  const [showDiff, setShowDiff] = createSignal(false);
  const [ask, setAsk] = createSignal<() => void>();
  const target = createMemo(() => props.target);
  let container!: HTMLDivElement;
  let diffEl!: HTMLDivElement;
  let editor: Editor | undefined;
  let seq = 0;
  let pendingRead = false;

  const dirty = () => (state() ? model.isDirty(state()!) : false);
  const disk = createMemo(() => state()?.disk);
  const connected = () => client.connection() === "open";
  const readOnly = () => file()?.read_only === true;
  const saveBlock = (): string | undefined => {
    if (!connected()) return "Not connected to the server: saving is disabled until it reconnects.";
    if (readOnly()) return "This file is read-only here.";
    return undefined;
  };
  const canSave = () => !!state() && !state()!.saving && !saveBlock();

  async function load(t: string) {
    const my = ++seq;
    editor?.destroy();
    editor = undefined;
    batch(() => {
      setFile(undefined);
      setWarnings([]);
      setFailure(undefined);
      setState(undefined);
      setProblems([]);
      setSaved(undefined);
      setSaveError(undefined);
      setShowDiff(false);
      setLoading(true);
    });
    let ans;
    try {
      ans = await client.editRead(t);
    } catch (e) {
      if (my === seq) batch(() => (setFailure(e instanceof ApiFailure ? e.message : String(e)), setLoading(false)));
      return;
    }
    if (my !== seq) return;
    const data = ans.report.data as Partial<EditFile> | undefined;
    if (!ans.report.ok || !data || typeof data.content !== "string") {
      batch(() => {
        setFailure(ans.report.errors as ReportError[]);
        setLoading(false);
      });
      return;
    }
    const f = data as EditFile;
    batch(() => {
      setWarnings(ans.report.warnings as ReportError[]);
      setFile(f);
      setState(model.init({ sha: f.sha, content: f.content }));
      setLoading(false);
    });
    const made = await (props.editor ?? loadEditor)({
      parent: container,
      doc: f.content,
      language: f.language,
      nonce: nonce(),
      readOnly: f.read_only,
      onChange: (doc) => {
        const s = state();
        if (s) setState(model.edit(s, doc));
      },
      onSave: () => void save(),
      onProblems: setProblems,
    });
    if (my !== seq) return made.destroy();
    editor = made;
  }

  /** Re-read the file (after an invalidation or a reconnect) and apply E4. */
  async function refresh() {
    const t = target();
    if (!file() || !state()) return;
    let ans;
    try {
      ans = await client.editRead(t);
    } catch {
      return;
    }
    const d = ans.report.data as Partial<EditFile> | undefined;
    const s = state();
    if (t !== target() || !s || !ans.report.ok || !d || typeof d.content !== "string") return;
    const res = model.applyDisk(s, { sha: d.sha ?? null, content: d.content });
    setState(res.state);
    if (res.action === "deferred") pendingRead = true;
    if (res.action === "replaced") {
      editor?.setDoc(d.content);
      batch(() => {
        setFile({ ...file()!, ...(d as EditFile) });
        setProblems([]);
        setSaved(undefined);
      });
    }
  }

  async function save() {
    const s0 = state();
    if (!s0 || !canSave()) return;
    const t = target();
    const { state: s1, sent, expect } = model.saveStart(s0);
    batch(() => (setState(s1), setSaveError(undefined)));
    let ans;
    try {
      ans = await client.editWrite(t, sent, expect);
    } catch (e) {
      setState(model.saveFailed(state()!));
      setSaveError(e instanceof ApiFailure ? e.message : String(e));
      return;
    }
    if (t !== target()) return;
    const r = ans.report;
    const first = (r.errors as ReportError[])[0];
    if (r.ok) {
      const w = r.data as EditWritten;
      batch(() => {
        setState(model.saveDone(state()!, sent, w.sha));
        setFile({ ...file()!, exists: true });
        setSaved({ valid: w.valid, had: w.diagnostics.length });
      });
      editor?.setProblems(w.diagnostics);
      setProblems(
        w.diagnostics.map((p) => ({ severity: p.severity, code: p.code, message: p.message, line: p.line ?? 1 })),
      );
      if (pendingRead) {
        pendingRead = false;
        void refresh();
      }
    } else if (first?.code === "edit-conflict") {
      let cur;
      try {
        cur = (await client.editRead(t)).report.data as Partial<EditFile> | undefined;
      } catch {
        cur = undefined;
      }
      if (cur && typeof cur.content === "string") {
        setState(model.saveConflict(state()!, { sha: cur.sha ?? null, content: cur.content }));
      } else {
        setState(model.saveFailed(state()!));
        setSaveError("The file changed on disk, and it could not be read again.");
      }
    } else {
      setState(model.saveFailed(state()!));
      setSaveError(first ?? "The save failed.");
    }
  }

  function reload() {
    const s = state();
    if (!s?.disk) return;
    const next = model.reload(s);
    setState(next);
    editor?.setDoc(next.doc);
    batch(() => (setProblems([]), setSaved(undefined), setSaveError(undefined)));
  }

  createEffect(on(target, (t) => void load(t)));
  onMount(() => {
    const off = client.onInvalidate(() => void refresh());
    onCleanup(off);
  });
  createEffect(() => editor?.setReadOnly(readOnly()));

  // The diff of mine against the disk version, only while the banner is up.
  createEffect(() => {
    if (!disk()) return setShowDiff(false);
  });
  createEffect(() => {
    const d = disk();
    if (!showDiff() || !d) return;
    const mine = untrack(() => state()!.doc);
    let dead = false;
    let view: { destroy(): void } | undefined;
    void (props.diff ?? loadDiff)(diffEl, mine, d.content).then((v) => (dead ? v.destroy() : (view = v)));
    onCleanup(() => {
      dead = true;
      view?.destroy();
    });
  });

  // Leaving with unsaved changes: ask first ("Stay" is the default).
  useBeforeLeave((e) => {
    if (!dirty() || e.defaultPrevented) return;
    e.preventDefault();
    setAsk(() => () => e.retry(true));
  });
  const beforeUnload = (e: BeforeUnloadEvent) => {
    e.preventDefault();
    e.returnValue = "";
  };
  createEffect(() => {
    if (!dirty()) return;
    window.addEventListener("beforeunload", beforeUnload);
    onCleanup(() => window.removeEventListener("beforeunload", beforeUnload));
  });
  onCleanup(() => {
    seq++;
    editor?.destroy();
  });

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== "s") return;
    e.preventDefault();
    void save();
  };

  const followedAddress = () => overrideAddress([...(warnings() as unknown[]), ...(failure() instanceof Array ? (failure() as unknown[]) : [])]);

  return (
    <section class="panel edit" onKeyDown={onKeyDown}>
      <h1>
        Edit <code>{props.target}</code>
      </h1>
      <Show when={failure()}>
        {(f) => (
          <Show when={typeof f() !== "string"} fallback={<p role="alert">{f() as string}</p>}>
            <For each={f() as ReportError[]}>{(e) => <ErrorSentence {...e} />}</For>
          </Show>
        )}
      </Show>
      <Show when={loading()}>
        <p class="muted">Loading…</p>
      </Show>
      <For each={warnings()}>{(w) => <ErrorSentence {...w} />}</For>
      <Show when={file()}>
        {(f) => (
          <div class="edit-meta">
            <code class="where">{f().path}</code>
            <Show when={!f().exists}>
              <p class="note">This file does not exist yet; it will be created on save.</p>
            </Show>
            <Show when={f().read_only}>
              <p class="note" role="note">
                This file belongs to a followed source and is read-only here. Edit an override instead
                <Show when={followedAddress()}>
                  {(a) => (
                    <>
                      {" "}
                      (<code>{a()}</code>
                      ): <button type="button" onClick={() => void client.openEditor(a(), "here")}>Edit the override</button>
                    </>
                  )}
                </Show>
                .
              </p>
            </Show>
          </div>
        )}
      </Show>
      <Show when={state()?.disk}>
        <div class="edit-banner" role="alert">
          <p>
            {state()?.via === "save"
              ? "Not saved: the file changed on disk after it was opened here. Your text is kept."
              : "The file changed on disk. Your text is kept."}
          </p>
          <div class="edit-actions">
            <button type="button" onClick={reload}>Reload</button>
            <button type="button" disabled={!canSave()} onClick={() => void save()}>Keep mine</button>
            <button type="button" aria-pressed={showDiff()} onClick={() => setShowDiff(!showDiff())}>
              {showDiff() ? "Hide diff" : "Show diff"}
            </button>
          </div>
        </div>
      </Show>
      <div class="edit-diff" classList={{ hidden: !showDiff() }} ref={diffEl} aria-label="Diff of your text against the file on disk" />
      <div class="editor-host" classList={{ hidden: !file() }} ref={container} />
      <Show when={file()}>
        <div class="edit-bar">
          <button type="button" class="default" disabled={!canSave()} onClick={() => void save()}>
            Save
          </button>
          <Show when={saveBlock()}>{(why) => <span class="muted save-reason">{why()}</span>}</Show>
          <Show when={dirty()}>
            <span class="muted">Unsaved changes</span>
          </Show>
        </div>
        <Show when={saveError()}>
          {(e) => (typeof e() === "string" ? <p role="alert">{e() as string}</p> : <ErrorSentence {...(e() as ReportError)} />)}
        </Show>
        <div class="edit-status" aria-live="polite">
          <Show when={saved()}>
            {(sv) => (
              <>
                <Show when={!sv().valid}>
                  <p class="note">Saved, but the repo still does not load.</p>
                </Show>
                <Show when={problems().length === 0}>
                  <p class="muted">{sv().had === 0 ? "No problems" : "Edited since the last save"}</p>
                </Show>
              </>
            )}
          </Show>
          <Show when={problems().length > 0}>
            <ul class="problems">
              <For each={problems()}>
                {(p) => (
                  <li class={p.severity}>
                    line {p.line}: {p.message} (<code>{p.code}</code>)
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </div>
      </Show>
      <Show when={ask()}>
        {(go) => (
          <ConfirmDialog
            title="Discard unsaved changes?"
            yesLabel="Leave"
            noLabel="Stay"
            onYes={() => {
              const leave = go();
              setAsk(undefined);
              leave();
            }}
            onNo={() => setAsk(undefined)}
          >
            <p>Your changes to {props.target} have not been saved.</p>
          </ConfirmDialog>
        )}
      </Show>
    </section>
  );
}

/** Each segment of the address is decoded by the router already; `:` and `/` stay as typed. */
export default function Edit() {
  const params = useParams();
  return <EditPage target={params.target ?? ""} />;
}
