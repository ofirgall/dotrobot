import { A, useLocation, useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, Show } from "solid-js";
import { openEditor, query, run } from "../../lib/api.ts";
import { failed, loadErrors } from "../../lib/report.ts";
import type { ShowReport, StatusAll } from "../../lib/types.gen.ts";
import { AgeStamp } from "../../ui/AgeStamp.tsx";
import { ConfirmDialog } from "../../ui/ConfirmDialog.tsx";
import { Details, Field } from "../../ui/Details.tsx";
import { ErrorSentence } from "../../ui/ErrorSentence.tsx";
import { SectionList } from "../../ui/SectionList.tsx";
import { StateBadge } from "../../ui/StateBadge.tsx";
import { Diff } from "../_activity/diff.tsx";
import { adoptable, buildFiles, deepFile, diffLines, fileSource, filesHref, type FileItem } from "./model.ts";

export default function FilesPanel() {
  const status = query<StatusAll>(["status", "--all"]);
  const location = useLocation();
  const navigate = useNavigate();
  const model = createMemo(() => buildFiles(status()?.report.data.items ?? []));
  const selectedPath = () => new URLSearchParams(location.search).get("path") ?? undefined;
  const selected = createMemo(() => model().sections.flatMap((s) => s.items).find((i) => i.name === selectedPath()));
  const errors = () => loadErrors(status()?.report);

  return (
    <section class="panel files">
      <h1>Files</h1>
      <Show when={status()}>{(a) => <p class="age-line"><AgeStamp fetchedAt={a().fetchedAt} stale={a().stale} /></p>}</Show>
      <Show when={status.error && !status()}><ErrorSentence code={status.error!.code} message={status.error!.message} /></Show>
      <For each={errors()}>{(e) => <ErrorSentence {...e} />}</For>
      <Show when={!status() && !status.error}><p class="muted">Loading…</p></Show>
      <Show when={status() && !failed(status()!.report)}>
        <div class="two-pane">
          <div class="list-pane">
            <p class="headline">
              {model().total === 0
                ? "dots manages no files here"
                : model().attention === 0
                  ? (model().total === 1 ? "The file is as dots wrote it" : `All ${model().total} files are as dots wrote them`)
                  : `${model().attention} ${model().attention === 1 ? "file needs" : "files need"} attention`}
            </p>
            <SectionList
              label="Managed files"
              sections={model().sections}
              itemKey={(i) => i.name}
              onActivate={(i) => navigate(filesHref(i.name))}
              selected={selectedPath()}
              row={(i) => (
                <>
                  <StateBadge state={i.state} />
                  <span class="row-text">{i.name}</span>
                  <span class="muted">{i.package}</span>
                  <span class="muted">{i.provider}</span>
                </>
              )}
            />
          </div>
          <div class="details-pane">
            {/* Keyed by destination: a new selection gets fresh queries and no open dialog. */}
            <Show
              when={selected()?.name}
              keyed
              fallback={<p class="muted">{selectedPath() ? "dots does not manage this file any more." : "Select a file to see its details."}</p>}
            >
              {(_id: string) => <FileDetail item={selected()!} />}
            </Show>
          </div>
        </div>
      </Show>
    </section>
  );
}

function FileDetail(props: { item: FileItem }) {
  const pkg = () => props.item.package;
  // The difference and the source come from the owning package's own reports.
  const deep = query<StatusAll>(["status", pkg()]);
  const show = query<ShowReport>(["show", pkg(), "--effective"]);
  const entry = () => deepFile(deep()?.report, props.item.name);
  const lines = () => diffLines(entry()?.diff);
  const src = () => fileSource(show()?.report, props.item.name);
  const [asking, setAsking] = createSignal<"adopt" | "put-back">();

  async function confirm(argv: string[]) {
    setAsking(undefined);
    try {
      await run(argv);
    } catch {
      // The command bar already says why.
    }
  }
  const argvFor = (k: "adopt" | "put-back") =>
    k === "adopt" ? ["adopt", props.item.name] : ["apply", pkg(), "--files-only", "--yes"];

  return (
    <Details title={props.item.name} subtitle={<StateBadge state={props.item.state} />}>
      <Field label="Package"><A href={`/packages/${encodeURIComponent(pkg())}`}>{pkg()}</A></Field>
      <Field label="Mode">{props.item.provider}</Field>
      <Show when={props.item.detail}><Field label="Detail">{props.item.detail}</Field></Show>
      <Show when={props.item.hints.length > 0}>
        <Field label="Hints"><For each={props.item.hints}>{(h) => <code class="hint">{h}</code>}</For></Field>
      </Show>
      <Show when={lines().length > 0}>
        <div class="difference">
          <h3>What differs <small class="muted">- only on disk, + what dots would write</small></h3>
          <Diff lines={lines()} />
        </div>
      </Show>
      <Show when={deep.loading && !deep()}><p class="muted">Loading the difference…</p></Show>
      <div class="actions" role="group" aria-label="Actions">
        <button
          type="button"
          disabled={!adoptable(props.item.name)}
          title={adoptable(props.item.name) ? undefined : "Only absolute or ~/ paths can be adopted"}
          onClick={() => setAsking("adopt")}
        >
          Adopt this file
        </button>
        <button type="button" disabled={!pkg()} onClick={() => setAsking("put-back")}>Put dots' version back</button>
        <button
          type="button"
          disabled={!src()}
          title={src() ? undefined : "The source of this file is not known"}
          onClick={() => void openEditor(`${pkg()}:${src()}`).catch(() => {})}
        >
          Edit
        </button>
      </div>
      <Show when={asking()}>
        {(k) => (
          <ConfirmDialog
            title={k() === "adopt" ? `Adopt ${props.item.name}?` : `Put dots' version of ${props.item.name} back?`}
            yesLabel={k() === "adopt" ? "Adopt" : "Put back"}
            onYes={() => void confirm(argvFor(k()))}
            onNo={() => setAsking(undefined)}
          >
            <p class="muted">
              {k() === "adopt"
                ? "dots will take the file as it is on disk as its new version."
                : "dots will overwrite the file on disk with what it would write."}
            </p>
            <Show when={lines().length > 0} fallback={<p class="muted">There is no difference to show.</p>}>
              <Diff lines={lines()} />
            </Show>
            <code>dots {argvFor(k()).join(" ")}</code>
          </ConfirmDialog>
        )}
      </Show>
    </Details>
  );
}
