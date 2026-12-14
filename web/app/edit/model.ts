// The editor's versions (web-editor design E4), as pure functions. `base` is what the client last
// read or saved, `doc` the current text, `disk` the newer version found on disk (a banner).
export type Version = { sha: string | null; content: string };

export type EditState = {
  base: Version;
  doc: string;
  /** A different version on disk than `base`; set means the banner is up. */
  disk?: Version;
  /** Why the banner is up: the file changed (`disk`), or a save was refused (`save`). */
  via?: "disk" | "save";
  saving: boolean;
};

export const init = (v: Version): EditState => ({ base: v, doc: v.content, saving: false });

export const isDirty = (s: EditState): boolean => s.doc !== s.base.content;

/** The user typed: `doc` changes, nothing else does (so text typed during a save stays dirty). */
export const edit = (s: EditState, doc: string): EditState => (doc === s.doc ? s : { ...s, doc });

export type DiskResult = { state: EditState; action: "none" | "replaced" | "banner" | "deferred" };

/**
 * A fresh read of the file. Same sha: nothing. Different and clean: replace `doc` (quiet reload).
 * Different and dirty: keep `doc`, remember `disk` (banner). During a save the answer is
 * `deferred`: the caller reads again when the save has finished.
 */
export function applyDisk(s: EditState, disk: Version): DiskResult {
  if (s.saving) return { state: s, action: "deferred" };
  if (disk.sha === s.base.sha) {
    return { state: s.disk ? { ...s, disk: undefined, via: undefined } : s, action: "none" };
  }
  if (!isDirty(s)) return { state: { ...s, base: disk, doc: disk.content, disk: undefined, via: undefined }, action: "replaced" };
  if (s.disk?.sha === disk.sha && s.disk.content === disk.content) return { state: s, action: "none" };
  return { state: { ...s, disk, via: s.via === "save" ? "save" : "disk" }, action: "banner" };
}

/** "Reload": take the disk version, dropping my changes. */
export function reload(s: EditState): EditState {
  if (!s.disk) return s;
  return { ...s, base: s.disk, doc: s.disk.content, disk: undefined, via: undefined };
}

/** The `expect` of a save: the version on disk if the banner is up ("keep mine"), else the one read or saved. */
export const expectOf = (s: EditState): string => (s.disk ?? s.base).sha ?? "none";

/** A save starts. `sent` is what goes to the server. */
export function saveStart(s: EditState): { state: EditState; sent: string; expect: string } {
  return { state: { ...s, saving: true }, sent: s.doc, expect: expectOf(s) };
}

/** The write succeeded: `base` is what was sent, under the new sha. Text typed meanwhile stays dirty. */
export function saveDone(s: EditState, sent: string, sha: string): EditState {
  return { ...s, saving: false, base: { sha, content: sent }, disk: undefined, via: undefined };
}

/** `edit-conflict`: the disk version (read again by the caller) becomes the banner. */
export function saveConflict(s: EditState, disk: Version): EditState {
  return { ...s, saving: false, disk, via: "save" };
}

/** The save failed for another reason: nothing changes except that it is over. */
export const saveFailed = (s: EditState): EditState => ({ ...s, saving: false });

/** A 1-based line and column to an offset in `text`, clamped to the document. Missing line: the start. */
export function offsetOf(text: string, line?: number, col?: number): number {
  const l = Math.max(1, line ?? 1);
  let start = 0;
  for (let n = 1; n < l; n++) {
    const nl = text.indexOf("\n", start);
    if (nl < 0) return text.length;
    start = nl + 1;
  }
  const nl = text.indexOf("\n", start);
  const end = nl < 0 ? text.length : nl;
  return Math.min(end, start + Math.max(0, (col ?? 1) - 1));
}

/** The 1-based line and column of an offset. */
export function lineCol(text: string, offset: number): { line: number; col: number } {
  const o = Math.max(0, Math.min(offset, text.length));
  const before = text.slice(0, o);
  const line = before.split("\n").length;
  return { line, col: o - (before.lastIndexOf("\n") + 1) + 1 };
}
