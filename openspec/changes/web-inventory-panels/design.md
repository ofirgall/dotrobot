# Design

## Context

See proposal.md for motivation. This change builds only against the `web-foundation` contracts (its design.md D5–D7): the panel registry, `query()`, `run()` and the shared `app/ui/` components. It runs in parallel with `web-activity-panels`, so it stays inside its own folders.

As implemented by `web-foundation`:

- `query<R>(argv)` returns a `Query<R>`: a callable accessor giving the latest `Answer<R>` (`{key, report, fetchedAt, stale, exit}`, a Solid store) or `undefined`, with `loading`, `error` (`ApiFailure`) and `refresh()`. It is not a `createResource`: it never throws and keeps the last answer visible during refetches and errors. Panels read `q()?.report.data` and show `q.error` themselves.
- Each panel's attention count lives in `panels/<id>/attention.ts`, which `registry.ts` imports. This change edits those four files and never `registry.ts`.

Data available today (checked against real reports):

- `status --all --json`: `items[]` (`area`, `name`, `package`, `path`, `state`, `have`/`want`/`latest`, `provider`, `hints`, `detail`), `bundles[]` (`name`, `path`, `description`, `applies`, `reason`, `included_by`, `includes`, `packages[]` with `applies`/`reason`/`state`), `unselected[]` (`name`, `path`), `counts`, `attention`, `header`. The `path` fields come from the `package-categories` change.
- `status <pkg> --json`: `inclusion`, `conditions`, `provider` (`chosen`, `candidates`, `reasons`, `ranking`), `versions`, `depends_on`, `needed_by` (`packages`, `bundles`), `files`, `todos`, `history`, `overrides`, `env`.
- `show <pkg> --effective --json`: the effective value with `provenance[]` (`path`, `file`, `line`, `scope`, `source`), used for "where each setting was set". The TUI uses `config list` for package settings.
- `facts --json`: `facts{}` (each `{value, source, detail?}`), `platform_chain`, `tags`, `skipped[]` (`kind`, `name`, `reason`).
- `sources --json`: `sources[]`, `copies[]`, `offline`.

## Goals / Non-Goals

**Goals:**
- Parity with the TUI's Packages, Bundles, Machine and Sources features, with addresses for everything.
- Fast with about 230 packages: rendering a list never waits on per-package queries.

**Non-Goals:**
- A command palette and a dependency graph view (later changes).
- Live apply progress (`web-runs` replaces the run executor; this change only calls `run()`).
- Editing (no edit buttons here; package editing comes with `web-editor`).

## Decisions

### D1. Routes

| Address | View |
|---|---|
| `/packages` | sections, top-level folders |
| `/packages?folder=<a/b>&q=<filter>` | a folder, or filter results |
| `/packages/<name>` | package page |
| `/bundles`, `/bundles?folder=..&q=..`, `/bundles/<name>` | same pattern |
| `/machine` | machine |
| `/sources`, `/sources/<name>` | sources |

The folder goes in the query string rather than the path, so a folder can never be confused with an item name. Package and bundle names are unique across folders (`repo-schema`), so `/packages/<name>` is never ambiguous.

### D2. Lists come from one query; pages add queries

- Every list and the attention counts derive from `status --all`, which the foundation already prefetches. Folder trees, sections and filters are computed in the client from `items[].path`, `bundles[].path` and `unselected[].path` (a memoized tree, rebuilt only when the report changes).
- A package page queries `status <pkg>`, and `config list` (filtered to the package) for settings with their sources. A bundle page needs only `status --all`. Machine queries `facts`; Sources queries `sources`.
- Hovering or focusing a row for 150 ms prefetches `status <pkg>`, so opening it feels instant. The foundation's server cache absorbs repeat requests.

### D3. Folder tree and filter (`app/panels/_inventory/`)

- `tree.ts`: builds `{folders, items}` per folder path from repo-relative paths (`packages/<cat...>/<name>/` and `bundles/<cat...>/<name>.toml`), with item and attention counts. Attention follows the same rule as Home: the states the TUI counts, excluding `unselected`.
- `filter.ts`: a case-insensitive substring match on item names and folder names under the current folder, returning a flat list with categories.
- Lists render with windowing (only visible rows are in the DOM), because "Up to date" can have 200+ rows.
- Folder `_inventory` is private to this change. `web-activity-panels` does not import it.

### D4. Plan, then apply (`_inventory/apply-dialog.tsx`)

1. `query(["plan", name])`, then `refresh()` on it, so the plan shown is read now and not served from the server cache.
2. Show its steps grouped as in the plan report. If the plan is empty, say "Nothing to apply" and stop.
3. On confirm: `run(["apply", name, "--yes"])`. The command bar shows the command line and headline (foundation D7). The finished run invalidates everything, so the page refreshes.

Steps that need sudo are run as `--no-input` allows. Until `web-runs` and `sudo-askpass` land they may fail, and the headline says so. This dialog is local to this change. `web-runs` may later swap its run step for the live run view, without changing this requirement.

### D5. Allowlist additions (`server/dots.ts`)

- Query: `status <name>`, `show <name> --effective`, `why <name>`, `plan <name>...`, `config list`. `web-foundation` already allows all of these, so no query pattern is added.
- Run: `apply <name>... --yes`, with `--yes` required. Positionals never start with `-` (the foundation's matcher treats those as flags), and must be plain item names.

The patterns are added in their own block, which keeps a merge with `web-activity-panels`' block trivial.

### D6. States and wording

The foundation's `lib/states.ts` state badge is used everywhere (symbol plus word). Condition verdicts and skip reasons are shown exactly as the reports word them. The web never rephrases them, so wording stays consistent with the CLI.

## Risks / Trade-offs

- [Settings provenance comes from `config list` (whole repo) and is filtered client-side] → It's cached per session and refetched only on invalidation. If it's slow on large repos, a later change can use `config list <pkg>` if the CLI adds it.
- [Both panel changes edit `registry.ts` and `server/dots.ts`] → Each touches only its own entries and blocks, so conflicts are line-local and resolved by keeping both.
- [Applying from the page before `sudo-askpass` lands can't run sudo steps] → The headline reports the failure, and `web-runs` addresses it.
