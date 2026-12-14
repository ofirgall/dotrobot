// Spawning `dots` and deciding which argv the query and run APIs may pass to it (design D4).
import type { Report } from "../app/lib/wire.ts";

/** What `--home`, `--machine-config` and `--offline` the server was started with. */
export type BaseFlags = string[];

/**
 * One allowed command shape: the leading words, which `--flags` it takes (`flags` are boolean,
 * `valueFlags` consume the next element) and how many positionals follow. Anything else, in
 * particular the global flags (`--home`, `--json`, ...) and `--refresh`, does not match.
 */
export type Pattern = {
  cmd: string[];
  flags?: string[];
  valueFlags?: string[];
  min?: number;
  max?: number;
  /** Every positional must match this. */
  positional?: RegExp;
  /** Flags that must all be present. */
  required?: string[];
  /** Longest allowed value of a value-flag. */
  valueMax?: number;
  /** Either this flag and no positionals, or positionals (at least one, `min` is ignored) and not the flag. */
  allOrNames?: string;
};

const MANY = 100;

/** A package or bundle name as `apply`/`upgrade` targets take it (no flags, paths or spaces). */
const ITEM_NAME = /^[A-Za-z0-9_][A-Za-z0-9._+@-]*$/;

/** Read commands the query API may run. */
export const QUERY_ALLOWLIST: Pattern[] = [
  { cmd: ["status"], flags: ["--all", "--strict"], max: 1 },
  { cmd: ["todo"] },
  { cmd: ["todo", "show"], min: 1, max: 1 },
  { cmd: ["log"], valueFlags: ["--since", "--host"], max: 1 },
  { cmd: ["facts"] },
  { cmd: ["roots"] },
  { cmd: ["outdated"], max: MANY },
  { cmd: ["sources"] },
  { cmd: ["doctor"] },
  { cmd: ["lint"] },
  { cmd: ["show"], flags: ["--effective"], min: 1, max: 1 },
  { cmd: ["why"], min: 1, max: 1 },
  { cmd: ["which"], min: 1, max: 1 },
  { cmd: ["bins"], flags: ["--managed", "--unmanaged", "--unknown", "--shadowed"], max: 1 },
  { cmd: ["diff"], min: 1, max: 1 },
  { cmd: ["plan"], flags: ["--files-only", "--packages-only", "--check"], max: MANY },
  // `dots upgrade` has no --dry-run (cli.rs), so there is no read form of it to list here.
  { cmd: ["override", "list"] },
  { cmd: ["override", "diff"], min: 1, max: 1 },
  { cmd: ["config", "list"] },
];

/** Commands the run API may run. Each later change adds its entries here. */
export const RUN_ALLOWLIST: Pattern[] = [
  { cmd: ["todo", "done"], min: 1, max: 1 },
  // web-activity-panels
  // `--note` text starting with `-` is refused (it reads as a flag); accepted limitation.
  { cmd: ["todo", "done"], valueFlags: ["--note"], valueMax: 2000, min: 1, max: 1 },
  { cmd: ["todo", "skip"], min: 1, max: 1 },
  { cmd: ["todo", "reopen"], min: 1, max: 1 },
  { cmd: ["todo", "check"] },
  // An absolute or home-relative destination without `..` segments; no --layer/--as-patch/--machine.
  { cmd: ["adopt"], min: 1, max: 1, positional: /^(?:\/|~\/)(?!(?:.*\/)?\.\.(?:\/|$))/ },
  { cmd: ["apply"], flags: ["--files-only", "--yes"], required: ["--files-only", "--yes"], min: 1, max: 1 },
  { cmd: ["restore"], min: 1, max: 1, positional: /^r-[0-9a-f]{1,16}$/ },

  // --- web-inventory-panels: apply from a package or bundle page ---
  // `apply <name>... --yes`: plain item names (repo directory and file names), `--yes` required
  // because the web never prompts.
  { cmd: ["apply"], flags: ["--yes"], required: ["--yes"], min: 1, max: MANY, positional: /^[A-Za-z0-9_][A-Za-z0-9._+@-]*$/ },
  // --- end web-inventory-panels ---

  // --- web-runs: the plan dialog's apply/upgrade (with no names: the whole machine / --all) ---
  // `restore` takes no --yes (cli.rs); `upgrade` takes neither --yes nor --dry-run (it never
  // asks), and `--sudo-only` is the terminal hand-off, so it is not offered.
  { cmd: ["apply"], flags: ["--yes", "--with-sudo"], required: ["--yes"], max: MANY, positional: ITEM_NAME },
  { cmd: ["upgrade"], flags: ["--all", "--with-sudo"], allOrNames: "--all", max: MANY, positional: ITEM_NAME },
  // --- end web-runs ---
];

/** The kinds `dots edit --kind` takes. */
export const EDIT_KINDS = ["package", "file", "bundle", "override", "todo", "machine"] as const;

/**
 * The `dots edit` shapes the server builds for `/api/edit/*` (the client never sends argv).
 * `--json` is not listed: `Dots.command` appends it. A write always carries `--expect`.
 */
export const EDIT_READ: Pattern = { cmd: ["edit"], valueFlags: ["--kind"], min: 1, max: 1 };
export const EDIT_WRITE: Pattern = { cmd: ["edit"], flags: ["--write"], valueFlags: ["--kind", "--expect"], min: 1, max: 1 };
export const EDIT_ALLOWLIST: Pattern[] = [EDIT_READ, EDIT_WRITE];

/** Target grammar: a string, no leading `-`, no NUL, at most 512 bytes. */
export function validTarget(t: unknown): t is string {
  return (
    typeof t === "string" &&
    t.length > 0 &&
    !t.startsWith("-") &&
    !t.includes("\0") &&
    Buffer.byteLength(t) <= 512
  );
}

/** `--expect` takes the 64-hex sha or `none`. */
export function validExpect(e: unknown): e is string {
  return typeof e === "string" && (e === "none" || /^[0-9a-f]{64}$/.test(e));
}

/**
 * Whether an `edit` argv is one the server may run: it matches a pattern, the target obeys the
 * grammar, `--kind` is a known kind, and `--write` and `--expect <sha|none>` come together.
 */
export function editAllowed(argv: unknown): argv is string[] {
  if (!allowed(EDIT_ALLOWLIST, argv)) return false;
  const a = argv as string[];
  const value = (flag: string) => {
    const i = a.indexOf(flag, 2);
    return i < 0 ? undefined : a[i + 1];
  };
  if (!validTarget(a[1])) return false;
  const kind = value("--kind");
  if (kind !== undefined && !(EDIT_KINDS as readonly string[]).includes(kind)) return false;
  const write = a.includes("--write", 2);
  const expect = value("--expect");
  return write ? validExpect(expect) : expect === undefined;
}

/** Commands that accept `--refresh` (cli.rs). */
const REFRESHABLE = new Set(["status", "outdated", "which", "bins", "doctor"]);

export function matches(p: Pattern, argv: string[]): boolean {
  if (argv.length < p.cmd.length || p.cmd.some((w, i) => argv[i] !== w)) return false;
  let positionals = 0;
  for (let i = p.cmd.length; i < argv.length; i++) {
    const a = argv[i]!;
    if (a.startsWith("-")) {
      if (p.flags?.includes(a)) continue;
      if (p.valueFlags?.includes(a)) {
        const v = argv[++i];
        if (v === undefined || v.startsWith("-")) return false;
        if (p.valueMax !== undefined && v.length > p.valueMax) return false;
        continue;
      }
      return false;
    }
    if (p.positional && !p.positional.test(a)) return false;
    positionals++;
  }
  if (p.required?.some((f) => !argv.includes(f))) return false;
  if (p.allOrNames) {
    const all = argv.includes(p.allOrNames);
    if (all !== (positionals === 0)) return false;
    return positionals <= (p.max ?? 0);
  }
  return positionals >= (p.min ?? 0) && positionals <= (p.max ?? 0);
}

export function allowed(list: Pattern[], argv: unknown): argv is string[] {
  return (
    Array.isArray(argv) &&
    argv.length > 0 &&
    argv.every((a) => typeof a === "string" && !a.includes("\0")) &&
    list.some((p) => matches(p, argv as string[]))
  );
}

export function acceptsRefresh(argv: string[]): boolean {
  return REFRESHABLE.has(argv[0]!);
}

export type Finished = { exit: number; report: Report };

/** The failure envelope used when a child printed no JSON document. */
export function invalidReport(message: string): Report {
  return {
    schema: "dots/web-error@1",
    ok: false,
    data: null,
    warnings: [],
    errors: [{ code: "report-invalid", message, hint: "", provenance: [] }],
  };
}

export class Dots {
  constructor(
    readonly exe: string,
    readonly base: BaseFlags,
  ) {}

  /** The full child argv: `<exe> <argv> --json --no-input --color never <base flags>`. */
  command(argv: string[]): string[] {
    return [this.exe, ...argv, "--json", "--no-input", "--color", "never", ...this.base];
  }

  /**
   * The child argv of an events run: `<exe> <argv> --events --color never <base flags>`.
   * `--events` implies `--no-input` and conflicts with `--json`, so neither is added.
   */
  eventsCommand(argv: string[]): string[] {
    return [this.exe, ...argv, "--events", "--color", "never", ...this.base];
  }

  /** Run one child (never through a shell), with `stdin` content when given, and return its exit code and stdout. */
  async exec(argv: string[], stdin?: string): Promise<{ exit: number; stdout: string }> {
    const proc = Bun.spawn(this.command(argv), {
      stdin: stdin === undefined ? "ignore" : Buffer.from(stdin),
      stdout: "pipe",
      stderr: "ignore",
    });
    const [stdout, exit] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
    return { exit, stdout };
  }
}

/** Parse a child's stdout as a report envelope, or null when it is not a JSON object. */
export function parseReport(stdout: string): Report | null {
  try {
    const v: unknown = JSON.parse(stdout);
    return v !== null && typeof v === "object" && !Array.isArray(v) ? (v as Report) : null;
  } catch {
    return null;
  }
}
