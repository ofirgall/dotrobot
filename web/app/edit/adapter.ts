// The boundary between the page (index.tsx) and CodeMirror (cm.ts, loaded lazily). Types only.
export type Problem = { severity: string; code: string; message: string; line?: number; col?: number };
/** A problem as the editor holds it: where it is now (`line` follows edits above it). */
export type Shown = { severity: string; code: string; message: string; line: number };

export type EditorOptions = {
  parent: HTMLElement;
  doc: string;
  language: string;
  nonce?: string;
  readOnly: boolean;
  onChange(doc: string): void;
  onSave(): void;
  /** The problems still shown, after one was cleared by editing its line. */
  onProblems(list: Shown[]): void;
};

export type Editor = {
  getDoc(): string;
  /** Replace the text and keep the cursor at its line and column. */
  setDoc(text: string): void;
  setReadOnly(on: boolean): void;
  setProblems(list: Problem[]): void;
  focus(): void;
  destroy(): void;
};

export type EditorFactory = (o: EditorOptions) => Promise<Editor>;
export type DiffView = { destroy(): void };
export type DiffFactory = (parent: HTMLElement, mine: string, disk: string) => Promise<DiffView>;
