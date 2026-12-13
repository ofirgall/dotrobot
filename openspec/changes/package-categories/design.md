# Design

## Context

- `dots-model/src/repo.rs` discovers items with a single `read_dir`. `load_packages` takes each child of `packages/` as a package and warns `package-missing-manifest` when it has no `package.toml`. `load_bundles` takes each `*.toml` child of `bundles/`.
- `Package` already carries its real directory (`pkg.dir`). `Bundle` has no path; its file is always assumed to be `bundles/<name>.toml`.
- About 79 call sites build display or filesystem paths by hand (`format!("packages/{name}/package.toml")`, `root.join("packages").join(name)`, `format!("bundles/{name}.toml")`). They live in `dots-resolve` (`lint.rs`, `pass.rs`), `dots-config`, `dots-review`, `dots-model` (`effective.rs`, `explain.rs`, `follow.rs`) and `dots-cli` (`add`, `eject`, `sources`, `init`, `pin`, `pin_rev`, `migrate`, `history`, `verify`, `integrity`, `inspect`, `agent_skill`, `completions`).
- Upstream code reads source repos two ways. It calls `Repo::load` on a checkout (follow), and it reads fixed paths inside an unpacked tree (`add --copy`'s `copy_item`, `eject`'s `upstream_definition`, `sources::item_path`/`content_item`).
- Override locations (`effective.rs:553`, `:576`) scan `overrides/packages/*` and `overrides/bundles/*`. Under this change they stay flat and keyed by name, so they need no change.
- The in-flight change `pin-config-dependencies` also modifies the `cli-surface` "Command signatures" table. This change therefore adds a separate requirement instead of rewriting that table.

## Goals / Non-Goals

**Goals:**
- One discovery routine, shared by the repo, upstream checkouts and unpacked source trees, that returns `name → real path` for packages and bundles.
- Every path dots prints comes from that real path.
- No change to the lock, state, journal or address formats.

**Non-Goals:**
- Category-aware behaviour: selecting, excluding or grouping by category, or category tags in output.
- Categories in `overrides/`, `machines/<name>/overrides/` or `~/.config/dots/overrides/`.
- A `dots mv` command or an automatic re-layout of existing repos.
- Following a package's git history across a `git mv` (see Risks).

## Decisions

**1. Recursive walk; a `package.toml` makes a leaf.**
`walk_packages(root/packages)` descends directories in sorted order and skips names starting with `.`. When a directory has `package.toml`, it yields `(dirname, dir)` and does not descend further. When it has none, the directory is a category and the walk descends into it. `walk_bundles(root/bundles)` yields every `*.toml` at any depth as `(stem, path)`. Package contents (`config/`, `manual/`) are never scanned for more packages, which keeps load cost the same as today's for flat repos.
*Alternative:* a marker file for categories (`category.toml`). Rejected: it is extra ceremony and carries no information, because the absence of `package.toml` already identifies a category.

**2. `package-missing-manifest` moves to "a category with no packages under it".**
Today every manifest-less child warns. Now an intermediate folder is normal, so the warning fires only for a directory under `packages/` whose whole subtree holds no `package.toml`. That still catches leftovers and placeholders without flagging real categories.

**3. Duplicates are found during the walk.**
The walk collects `name → Vec<path>`. For any name with more than one path, dots reports a new `duplicate-name` error with both paths, at the first file's source. It drops every copy, so nothing ambiguous loads. The code is registered in `dots-core/src/errors.rs` and documented in `docs/errors.md`.
*Alternative:* first one wins, with a warning. Rejected: the result would depend on sort order, and the name is the identity.

**4. `Bundle` gains a `path` (repo-relative, `#[serde(skip)]`), and `Package` gains `rel` (repo-relative dir).**
Each item stores its real repo-relative location. Two helpers on `Repo`, `package_file(name)` and `bundle_file(name)`, return the display path. Every `format!("packages/{..}")` / `format!("bundles/{..}")` call site switches to the item's stored path, or to the helper where only a name is in hand. For an item that is not in the repo (an upstream-only name in a collision message, say), the helper falls back to today's flat form. A final `rg 'packages/\{|bundles/\{|join\("packages"\)|join\("bundles"\)'` over `crates/*/src` must hit only the walker, the override locations and the code that creates new items.
*Alternative:* keep `format!` and add a category prefix lookup at each site. Rejected: that spreads the rule across about 79 sites.

**5. Source trees use the same walker.**
`dots-model` exposes `index_tree(root) -> (packages: name→rel, bundles: name→rel, duplicates)`. `copy_item`, `eject::upstream_definition` and `sources::content_item`/`item_path` resolve an item's source path through the index of the unpacked tree, not `packages/<name>`. `[origin].path` then records the real source path (it already stores a path, so the format is unchanged). `Repo::load` on followed checkouts gets categories for free.

**6. Destination of new items.**
A new helper `new_item_path(kind, name, category: Option<&str>)` gives `packages/<category or "flat">/<name>` or `bundles/<category or "flat">/<name>.toml`. Callers are `add --copy` (new item) and `eject`. `dots init` writes no starter package or bundle, so it is not a caller. When the item already exists in the repo (`dots pull` refreshing a copy), it keeps its current path. `add --copy` refuses a name already in the repo (a clash) before choosing a destination. `--category` is validated by clap (`value_parser`): non-empty `/`-separated segments, none `.`, `..` or dot-prefixed, no absolute path. The existence checks in `add.rs:901-912` ("is this name already taken locally?") switch from a path probe to a name lookup in the loaded repo, so an item in another category still counts as a clash.

**7. `dots log <pkg>` uses the real directory.**
`history.rs` passes `-- <pkg.rel>` to `git log` instead of `packages/<pkg>`. Commit trailers that name the package keep matching by name.

**8. A move relinks quietly.**
A link's target is the package's path under the active-root pointer (`active/packages/<path>/<file>`), so moving a package changes the target of each of its links. The file engine's link observation (`dots-files/src/status.rs`, `Mode::Link | Mode::Render`) treats any other target as a `Conflict`, which means a replace with a backup. The fix: when the symlink's current target equals the ledger record's `link_target` for the same package, the state is `Stale` (update, no backup). A relink like that does not add the package to the services phase's "config changed" set. Service config fingerprints already hash paths relative to the package directory, so they don't change on a move.
*Alternative:* a name-keyed indirection (`state/dots/pkg/<name>` pointing to the real dir) so that moves never touch `$HOME`. Rejected for now: it relinks every existing link once and reworks the link engine.

## Risks / Trade-offs

- [A `git mv` into a category cuts `dots log <pkg>`'s path-based history at the move] → Trailer-based matching by name still finds commits dots made. The docs suggest committing the move on its own. Adding `--follow` is deferred because git only supports it for a single path.
- [A missed hand-built path prints a wrong but harmless location] → The grep check in Decision 4, plus a test fixture `categorized/` (nested packages and bundles, an override, a duplicate) run through `lint`, `why`, `show`, `plan` and `add --copy` assertions.
- [Overlapping delta with `pin-config-dependencies` on the signature table] → This change adds a separate requirement. Whoever archives second folds `--category` into the `add` and `eject` rows.
- [A package that used to contain a nested folder with its own `package.toml` (unlikely)] → It was ignored before and stays ignored (the leaf rule), so behaviour is unchanged.

## Migration Plan

Nothing to migrate: a flat repo is a valid categorized repo with no categories. To organize one, run `git mv packages/<name> packages/<category>/<name>` (and the same for bundles), then `dots lint` and `dots plan`, which should show no changes. The docs (README, ARCHITECTURE §2, `docs/commands.md`) show this. Rollback is the reverse `git mv`.
