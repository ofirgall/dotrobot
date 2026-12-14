// Invalidation (design D9): watch the repo, the state files and machine.toml, debounce, and
// tell the cache and the open pages that data is stale. Coarse on purpose.
import { existsSync, type FSWatcher, statSync, watch } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { Dots } from "./dots.ts";
import { parseReport } from "./dots.ts";

export const LOCK_FILE = "dots.lock";

export type WatchOptions = {
  dots: Dots;
  /** Called once per debounced burst; `lockChanged` means `outdated` is stale too. */
  onChange: (lockChanged: boolean) => void;
  debounceMs?: number;
  pollMs?: number;
  env?: Record<string, string | undefined>;
  /** Replaceable in tests (to make the watcher fail). */
  watchFn?: typeof watch;
  log?: (line: string) => void;
};

type Dirs = { config: string; state: string };

/**
 * Where `dots` keeps the machine config and the state dir (dots-core `Dirs::resolve`): the
 * `dots roots`/`dots facts` reports do not carry these paths.
 */
export function resolveDirs(
  base: string[],
  env: Record<string, string | undefined>,
): Dirs & { machine: string } {
  const flag = (name: string) => {
    const i = base.indexOf(name);
    return i >= 0 ? base[i + 1] : undefined;
  };
  const home = flag("--home");
  const machine = flag("--machine-config");
  let config: string;
  let state: string;
  if (home) {
    config = join(home, ".config", "dots");
    state = join(home, ".local", "state", "dots");
  } else {
    const h = env.HOME ?? env.USERPROFILE ?? "/";
    const abs = (v: string | undefined) => (v && v.startsWith("/") ? v : undefined);
    config = abs(env.DOTS_CONFIG_DIR) ?? join(abs(env.XDG_CONFIG_HOME) ?? join(h, ".config"), "dots");
    state = abs(env.DOTS_STATE_DIR) ?? join(abs(env.XDG_STATE_HOME) ?? join(h, ".local", "state"), "dots");
  }
  return { config, state, machine: machine ?? join(config, "machine.toml") };
}

/** Files under the repo root that never matter (git internals other than HEAD/refs, build output). */
export function ignoredInRepo(rel: string): boolean {
  const parts = rel.split(/[\\/]/);
  if (parts[0] === "target") return true;
  if (parts[0] === ".git") return !(parts[1] === "HEAD" || parts[1] === "refs");
  return false;
}

const isStateFile = (name: string) =>
  name === "state.json" || name === "journal.jsonl" || name.startsWith("todo");

async function repoRoot(dots: Dots): Promise<string | null> {
  try {
    const report = parseReport((await dots.exec(["roots"])).stdout);
    const roots = (report?.data as { roots?: { path: string; active: boolean }[] } | undefined)?.roots;
    return roots?.find((r) => r.active)?.path ?? null;
  } catch {
    return null;
  }
}

export async function startWatch(opts: WatchOptions): Promise<{ close(): void }> {
  const { dots, onChange } = opts;
  const debounceMs = opts.debounceMs ?? 150;
  const pollMs = opts.pollMs ?? 2000;
  const watchFn = opts.watchFn ?? watch;
  const log = opts.log ?? ((l) => console.error(l));
  const dirs = resolveDirs(dots.base, opts.env ?? process.env);
  const root = await repoRoot(dots);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let lockChanged = false;
  const trigger = (lock: boolean) => {
    lockChanged ||= lock;
    clearTimeout(timer);
    timer = setTimeout(() => {
      const lock = lockChanged;
      lockChanged = false;
      onChange(lock);
    }, debounceMs);
  };

  const watchers: FSWatcher[] = [];
  let poller: ReturnType<typeof setInterval> | undefined;

  // Files the poller looks at when a watcher fails.
  const polled = [
    join(dirs.state, "state.json"),
    join(dirs.state, "journal.jsonl"),
    dirs.machine,
    ...(root ? [join(root, LOCK_FILE)] : []),
  ];
  const startPolling = (why: string) => {
    if (poller) return;
    log(`dots web: file watching failed (${why}); polling every ${pollMs} ms`);
    const stamp = (p: string) => {
      try {
        const s = statSync(p);
        return `${s.mtimeMs}:${s.size}`;
      } catch {
        return "";
      }
    };
    const last = new Map(polled.map((p) => [p, stamp(p)]));
    poller = setInterval(() => {
      let changed = false;
      let lock = false;
      for (const p of polled) {
        const now = stamp(p);
        if (now !== last.get(p)) {
          last.set(p, now);
          changed = true;
          lock ||= basename(p) === LOCK_FILE;
        }
      }
      if (changed) trigger(lock);
    }, pollMs);
  };

  const add = (dir: string, recursive: boolean, onEvent: (name: string) => void) => {
    if (!existsSync(dir)) return;
    try {
      const w = watchFn(dir, { recursive }, (_event, name) => {
        if (name) onEvent(String(name));
      });
      w.on("error", (e) => startPolling(String(e)));
      watchers.push(w);
    } catch (e) {
      startPolling(String(e));
    }
  };

  if (root) {
    add(root, true, (rel) => {
      if (!ignoredInRepo(rel)) trigger(rel === LOCK_FILE);
    });
  }
  add(dirs.state, false, (name) => {
    if (isStateFile(name)) trigger(false);
  });
  const machineDir = dirname(dirs.machine);
  add(machineDir, false, (name) => {
    if (name === basename(dirs.machine)) trigger(false);
  });

  return {
    close() {
      clearTimeout(timer);
      clearInterval(poller);
      for (const w of watchers) w.close();
    },
  };
}
