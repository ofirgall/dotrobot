# Design

## Context

See proposal.md for motivation. This change builds only against the `web-foundation` contracts (its design.md D5–D8): the panel registry, `query()`, `run()`, `openEditor()` and the shared `app/ui/` components. `query(argv)` is a callable accessor (`Query<R>`: call it for the latest answer, plus `loading`, `error` and `refresh()`), not a `createResource`: it never throws, and it keeps the last answer visible during refetches and errors, so panels read `q()?.report` and show `q.error` beside the last data. It runs in parallel with `web-inventory-panels`, so it stays inside its own folders.

Data available today (checked against real reports and the TUI's panels in `crates/dots-tui/src/panels/`):

- `todo --json`: `actions[]` (`id`, `package`, `title`, `body` markdown, `status`, `requires`, `check`, `interactive`, `note`, `at`, `after`, `revision`), `pending`.
- Files: `status --all --json` `items[]` with `area == "files"` (`name` = destination, `package`, `state`, `detail`, `hints`). The TUI gets the difference from the file items in `status <pkg> --json` (`detail`, and `diff` when present).
- `log --json`: `runs[]` (`run`, `ts`, `command`, `changes`, `failures`, `machine`, `rev`) and `entries[]` (per change: `op`, `pkg`, `provider`, `from`, `to`, `exit`, `run`, `ts`, ...).
- `override list --json` (`scopes`), `show <address> --effective --json` (value plus `provenance[]` with `file` and `line`), `override diff <address> --json`, and `lint --json` for the stale and redundant messages.

## Goals / Non-Goals

**Goals:**
- Parity with the TUI's Todo, Files, History and Overrides features, with an address per item.
- Untrusted markdown can never run script in the page.

**Non-Goals:**
- In-page editing (`web-editor`). Edit buttons only call `openEditor()`.
- Live progress for long actions (`web-runs`).
- A configurable external markdown previewer like the TUI's `previewer.markdown`: the web renders markdown itself.

## Decisions

### D1. Routes

| Address | View |
|---|---|
| `/todo`, `/todo/<id>` | todo list, selected action (`<id>` may contain `/`, e.g. `karabiner/permissions`, so it's a catch-all route) |
| `/files`, `/files?path=<dst>` | file list, selected file |
| `/history`, `/history/<run>` | runs, run page |
| `/overrides`, `/overrides?address=<a>` | overrides, selected override |

Destinations and override addresses go in the query string, because they contain `/`, `~` and `:`. When the same address is overridden in both scopes, `&scope=repo|machine` tells them apart.

The details pane is keyed by the selected item, so selecting another item creates fresh per-item queries (`status <pkg>`, `show ... --effective`) and closes any open confirmation or note. The shared `SectionList` gained one optional prop, `selected`, so the address can set the active row.

### D2. Markdown rendering (`app/panels/_activity/markdown.tsx`)

- Libraries: `markdown-it` and `xss` (js-xss), both bundled. DOMPurify was tried first but misbehaves under happy-dom in `bun test` (it skipped sanitizing the first top-level node), so tests would not have reflected the browser; `sanitize-html` works but pulls in postcss (~60 KB gzipped). `xss` is string based, so tests and browser run the same code, and adds ~7 KB gzipped.
- Raw HTML in the markdown is parsed and then dropped (neither rendered nor echoed as text). markdown-it's own link validation is bypassed so that unsafe links reach the sanitizer, which keeps the link text and removes the `href`; an autolink with an unsafe scheme shows `[link removed]`. The sanitizer rebuilds every `a`: `href` only when it parses as `http:`, `https:` or `mailto:` with no whitespace or control characters, and `target`/`rel` only ever set by us.
- Parse with a CommonMark parser, then sanitize the produced HTML with an allowlist sanitizer: allowed elements are headings, p, lists, code/pre, blockquote, em/strong, a, hr and tables. Allowed attributes: `href` on `a` (only `http:`, `https:` and `mailto:`). Every link gets `target="_blank" rel="noopener noreferrer"`. Images are dropped and replaced by their alt text, because the CSP forbids remote images and a local one could be used for tracking.
- The sanitized HTML is inserted into a container. The foundation's CSP (no inline scripts) is the second line of defense.
- Alternatives considered: rendering markdown on the server via a CLI command (none exists), or plain text only (loses the instructions' structure). The client-side sanitizer is a few KB and keeps parity with the TUI, which renders markdown.
- Folder `_activity` is private to this change.

### D3. Diff viewer (`_activity/diff.tsx`)

It renders a unified diff with line numbers, or ready-made lines: a file item's `diff` in `status <pkg>` is structured (`{kind, lines: [{tag, text}]}`, no line numbers), and a changed line shows `~`. Either way it shows and added/removed marks: `+`/`-` symbols as well as color, never color alone. It's used by Files (details and the confirmations) and Overrides.

### D4. Actions and confirmations

| Action | argv sent to `run()` | Confirmation |
|---|---|---|
| todo done | `todo done <id> [--note <text>]` | none |
| todo skip | `todo skip <id>` | none |
| todo reopen | `todo reopen <id>` | none |
| self-checks | `todo check` | none |
| adopt | `adopt <dst>` | yes, shows the diff, "no" default |
| put back | `apply <pkg> --files-only --yes` | yes, shows the diff, "no" default |
| undo run | `restore <run>` | yes, names the run and its change count, "no" default |
| override diff | query `override diff <address>` | n/a |
| edit (files, overrides, todo source) | `openEditor(target)` | n/a |

- The page confirms; the command runs with `--no-input`, exactly as the TUI's in-process backend does, so the CLI never prompts. Destructive actions (adopt, restore) are buttons in a details "Actions" menu, not one-click row actions, matching the TUI's rule that they're only reachable from the action menu.
- Selection after done or skip: the client computes the next open action before running. After the finished run invalidates and `todo` refetches, it selects that id (or the previous one when it was the last).
- Edit targets: a file uses `<pkg>:<source path>` from the file item, an override uses its address, and a todo uses its id.

### D5. Allowlist additions (`server/dots.ts`, own block)

- Query: `lint`, `override list`, `override diff <address>`, `show <address> --effective`, `todo show <id>`, `log`, `status <pkg>`.
- The query patterns above were already in the foundation's allowlist; this change only tests them.
- `Pattern` gains three optional fields, used only by this block: `positional` (a RegExp every positional must match), `required` (flags that must be present) and `valueMax` (longest value of a value flag). Existing patterns are unaffected.
- A note that starts with `-` is refused, because the matcher reads it as a flag; the page says so before running.
- Run: `todo done <id> [--note <text>]`, `todo skip <id>`, `todo reopen <id>`, `todo check`, `adopt <dst>` (absolute path or `~/` path, no `--layer`/`--as-patch`/`--machine` in this change), `apply <pkg> --files-only --yes`, `restore <run-id>` (the run id pattern).

### D6. Attention counts

- Todo: `status --all` items with area `todos` and state `pending`. These are `todo.pending` plus the settings reminders (`todo.settings`), so the Todo view also lists the settings waiting, and the badge never counts something the view doesn't show.
- Files: `status --all` file items that need attention (`needsAttention`, as the TUI).
- History: failures of the most recent run (0 when it succeeded).
- Overrides: overrides with a stale or redundant lint message.
- The registry's `attention(s: StatusAll)` only receives `status --all`. History and Overrides need `log`, `override list` and `lint`, so their `attention` calls `query()` for those reports. This works because the shell calls `attention` inside its reactive nav memo: the memo owns the queries (their users are released on cleanup) and refetches them on invalidation. Each returns 0 until its reports arrive. `lint` exits non-zero when it finds a stale override; its errors and warnings are still read.

## Risks / Trade-offs

- [`dots restore` records no run in the journal] → After an undo, History refreshes but the restore does not appear as the newest run, as the spec scenario expects. That needs the CLI to journal restores; this change does not alter the CLI.
- [Edits to managed files in the home directory are not watched (foundation D9 watches the repo, the state dir and the machine config)] → The Files view can show a file as ok after it was edited on disk, until something else invalidates `status`. The confirmation dialogs say so implicitly by showing "There is no difference to show"; a later change can watch managed destinations or add a refresh control.
- [Two foundation bugs found during the browser check, fixed minimally here] → `scripts/build.ts` emitted relative asset URLs, so any nested address (`/todo/<id>`, `/history/<run>`, `/packages/<name>`) loaded a blank page; it now sets `publicPath: "/"`. `shell/nav.ts` showed counts only when `status.ok`, but `status --all` exits 2 (`ok: false`) with full data whenever something needs attention; it now uses `failed()` from `lib/report.ts`.

- [Sanitizer bypasses] → Use a maintained allowlist sanitizer rather than a regex, keep the allowlist small, test with known XSS payloads, and rely on the CSP as a second layer.
- [A note entered in the page goes into argv] → It's passed as one argument with no shell (foundation D4). Length is capped at 2,000 characters.
- [`restore` runs with `--no-input` and may hit a step that needs sudo] → The headline reports the failure. `sudo-askpass` and `web-runs` address sudo.
- [Both panel changes edit `registry.ts` and `server/dots.ts`] → Changes are confined to their own entries and block.
