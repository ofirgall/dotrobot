# Error codes

<!-- Generated from crates/dots-core/src/errors.rs. Do not edit; regenerate with `cargo run -p dots-core --example gen-errors-doc`. -->

Every error dots reports carries one of these stable codes (`errors[].code` in `--json`).
`{name}` marks a value filled in at report time.

## `not-implemented`

- Message: `{command}` is not implemented yet.
- Hint: This command is a placeholder in this build; see the roadmap in README.md.

## `usage-error`

- Message: {detail}
- Hint: Run `{help}` to see the accepted arguments.

## `bad-duration`

- Message: `{value}` is not a duration
- Hint: Use a number and a unit: `90m`, `12h`, `30d` or `2w`.

## `confirmation-required`

- Message: confirmation required: pass --yes
- Hint: Re-run with `--yes` to accept, or run interactively.

## `schema-unknown-key`

- Message: unknown key `{key}` in {file}:{line}
- Hint: Did you mean `{suggestion}`?
- Provenance: `file`, `line`

## `schema-unsupported`

- Message: {file} uses schema {found}, which this dots does not support
- Hint: Use a dots version that supports schema {found}, or lower `schema` in the file.
- Provenance: `file`

## `schema-name-mismatch`

- Message: {file} declares name `{declared}` but its location says `{expected}`
- Hint: Rename the file or directory, or fix `name` in {file}.
- Provenance: `file`

## `poke-not-link`

- Message: `{package}`: `poke` on `{dst}` needs mode `link`, but the entry is `{mode}` ({file}:{line})
- Hint: `poke` applies only to `link` entries. Remove it, or change the entry to `mode = "link"`.
- Provenance: `file`, `line`

## `path-escapes-package`

- Message: path `{path}` in {file} escapes the package directory
- Hint: Use a path inside the package directory; `..` and absolute sources are not allowed.
- Provenance: `file`, `line`

## `dots-too-old`

- Message: this repo requires dots {required}, but this is dots {current}
- Hint: Upgrade dots, or lower `requires_dots` in dots.toml.
- Provenance: `file`

## `version-conflict`

- Message: `{package}` has conflicting version requirements: {left} vs {right}
- Hint: No version satisfies both. Fix one of them, or override the dependent's `requires`.
- Provenance: `left`, `right`

## `version-unsupported`

- Message: `{provider}` cannot install the version `{version}` of `{package}`
- Hint: Use a version form the provider supports, or switch provider.
- Provenance: `file`

## `version-spec-invalid`

- Message: `{spec}` is not a valid version spec
- Hint: Use one of: `latest`, an exact version (`1.2.3`), a prefix (`1` or `1.2`), a floor (`>=1.2`), or `git:<ref>`.
- Provenance: `file`, `line`

## `no-provider-satisfies`

- Message: no provider can satisfy `{package}`
- Hint: Install or enable one of the candidate providers, or declare another provider for `{package}`.
- Provenance: `file`

## `provider-unknown`

- Message: package `{package}` uses provider `{provider}`, which this build of dots ({version}) does not know
- Hint: Upgrade dots (the repo may need a newer version than `requires_dots` says), or fix the provider name.
- Provenance: `file`

## `provider-unavailable`

- Message: provider `{provider}` is not available on this machine
- Hint: Run `dots doctor`, or choose another provider with `dots migrate {package} --to <provider>`.

## `binary-collision`

- Message: `{bin}` is provided by both `{left}` and `{right}`
- Hint: Declare `conflicts` or `replaces` on one package, or remove one of them.
- Provenance: `left`, `right`

## `dependency-cycle`

- Message: dependency cycle: {cycle}
- Hint: Break the cycle by removing one `requires` edge.
- Provenance: `file`

## `name-collision`

- Message: `{name}` is defined more than once ({left}, {right})
- Hint: Rename one definition, or exclude one with `--exclude`.
- Provenance: `left`, `right`

## `unknown-tag`

- Message: unknown tag `{tag}`
- Hint: Declare it under `tags` in dots.toml; did you mean `{suggestion}`?
- Provenance: `file`, `line`

## `unknown-platform`

- Message: unknown platform `{platform}`
- Hint: Did you mean `{suggestion}`? Custom platforms are declared in dots.toml.
- Provenance: `file`, `line`

## `unknown-name`

- Message: unknown name `{name}` in {file}:{line}
- Hint: Check the spelling; run `dots config list` to see available settings.
- Provenance: `file`, `line`

## `setting-no-default`

- Message: setting `{setting}` has no default and no value
- Hint: Give it a default in package.toml, or run `dots config set {setting} <value>`.
- Provenance: `file`

## `setting-conflict`

- Message: setting `{setting}` is set differently by {left} and {right}
- Hint: Set it explicitly with `dots config set {setting} <value> --repo`.
- Provenance: `left`, `right`

## `setting-ref-unresolved`

- Message: `{reference}` does not refer to a declared setting
- Hint: Declare the setting in package.toml, or fix the reference.
- Provenance: `file`, `line`

## `setting-invalid`

- Message: `{setting}` set in {origin} is invalid: {detail}
- Hint: Fix the value in {origin}, or run `dots config set {setting} <value>`.
- Provenance: `origin`

## `setting-required`

- Message: `{setting}` is required and has no value
- Hint: dots config set {setting} <value>

## `setting-unknown`

- Message: no declared setting `{setting}`.{suggestion}
- Hint: Run `dots config list` to see the settings.

## `setting-key-invalid`

- Message: `{key}` is not a setting key
- Hint: Name a setting as <package>.<setting>, like `ghostty.font_size`.

## `setting-stale`

- Message: `{setting}` is set in {origin} but no package declares it
- Hint: Remove it, or run `dots config unset {setting}` for the machine scope.
- Provenance: `origin`

## `setting-inapplicable`

- Message: setting `{setting}` does not exist on this machine (its `when` is false)
- Hint: Settings with a `when` condition can only be set where it holds.

## `setting-secret-scope`

- Message: `{setting}` is secret and can only be set in machine.toml, not in {origin}
- Hint: Use `dots config set {setting} <value>` (machine scope) and remove it from {origin}.
- Provenance: `origin`

## `override-identity-field`

- Message: `{field}` is an identity field and cannot be overridden
- Hint: Use `dots eject {address}` to take ownership instead.
- Provenance: `file`

## `stale-override`

- Message: override `{address}` refers to something that no longer exists
- Hint: Remove it, or run `dots override edit {address}` to update it.
- Provenance: `file`

## `origin-modified`

- Message: `origin` of `{address}` was edited; it is an identity field
- Hint: Restore it, or run `dots eject {address}` to make the item your own.
- Provenance: `file`

## `integrity-mismatch`

- Message: checksum mismatch for `{item}`: expected {expected}, got {actual}
- Hint: If the change is expected run `dots pull`; otherwise investigate before running anything.
- Provenance: `file`

## `check-failed-after-install`

- Message: install of `{package}` succeeded but its check fails
- Hint: See the log: {log}. Fix the package's `check` or `install` command.
- Provenance: `file`

## `timeout`

- Message: `{package}` {action} exceeded its timeout of {timeout}
- Hint: Raise `timeout` in the package, or investigate the hang in {log}.

## `query-timeout`

- Message: the check of `{package}` did not finish within {timeout}: `{command}`
- Hint: Something in the command is waiting (a prompt, a dead network). Fix it, or raise the limit with DOTS_QUERY_TIMEOUT (e.g. `DOTS_QUERY_TIMEOUT=5m`). Other packages are unaffected.

## `version-query-timeout`

- Message: the {what} query of `{package}` did not finish within {timeout}; its version is unknown
- Hint: Raise the limit with DOTS_QUERY_TIMEOUT (e.g. `DOTS_QUERY_TIMEOUT=5m`), or fix the command in the package's `{what}`.

## `min-rev-not-reached`

- Message: {detail}
- Hint: `min_rev` is the oldest commit the repo's config works with. Push or merge a commit that contains it to the package's `branch`, commit or stash the local changes in the clone, or lower `min_rev`.

## `min-rev-downgrade`

- Message: {package}: min_rev would go down from {from} to {to} ({detail})
- Hint: Pass --allow-downgrade to write it anyway, or pin a commit that contains {from}. Machines already past the new minimum keep their build.

## `min-rev-incomparable`

- Message: {package}: cannot tell whether {to} is newer than min_rev {from} ({detail})
- Hint: Check the network and that {to} exists in the package's repository, or pass --allow-downgrade to write it without the check.

## `min-rev-unchecked`

- Message: {package}: min_rev {min_rev} could not be checked ({reason})
- Hint: The package is left as it is. Check the network and the repository url, then run the command again.

## `claude-marketplace-conflict`

- Message: marketplace {marketplace} is declared from {settings} in the settings of {dir}, the package declares {declared}
- Hint: Claude drops a marketplace whose registered source differs from the one the user settings declare. Make `extraKnownMarketplaces.{marketplace}` in that settings.json match the package's source, or remove the entry; dots never edits that key.

## `claude-plugin-tip-not-reached`

- Message: {package}: {dir} is at {reached}, not at {tip}, the newest commit of its marketplace ({reason})
- Hint: The marketplace may not have fetched the commit yet. Run `dots upgrade {package}` again later.

## `claude-settings-restored`

- Message: `{command}` changed {file}; dots restored its previous content
- Hint: dots changes a Claude settings.json only by a claude-plugin package's own `enabledPlugins` entry. If a running Claude session saved an edit to that file during the command, make it again.

## `run-as-root`

- Message: dots is running under sudo (as root, for {user})
- Hint: Run `dots apply --with-sudo` without sudo: dots asks for the password itself and runs only the steps that need root as root. To run as root anyway, set DOTS_ALLOW_SUDO=1.

## `elevated-untrusted-links`

- Message: this shell is elevated and cannot follow symlinks a normal shell made ({links}): Windows treats them as untrusted mount points
- Hint: Run dots from a normal (non-elevated) shell, and use `--with-sudo` for the steps that need admin. To go on from an elevated shell anyway, set DOTS_ALLOW_ELEVATED=1.

## `skipped-due-to-dep`

- Message: `{package}` skipped because `{dependency}` failed
- Hint: Fix `{dependency}` and re-run `dots apply {package}`.

## `action-failed`

- Message: `{package}` {action} via {provider} failed: {detail}
- Hint: See the log: {log}. Fix the cause, then re-run `dots apply {package}`.

## `old-copy-taken-over`

- Message: `{package}`: {detail}
- Hint: Nothing to do: the new install now owns the {provider} package, so removing the old copy would have removed it.

## `plan-failed`

- Message: cannot plan `{package}`: {detail}
- Hint: Run `dots why {package}` to see the provider choice, or change the package's version or provider.

## `sudo-failed`

- Message: could not get root access for `{package}`
- Hint: Run `sudo -v` in a terminal and retry `dots apply --with-sudo`, or move the package to a provider that needs no root.

## `sudo-unavailable`

- Message: no way to ask for the sudo password without a terminal, so the steps that need sudo were not applied
- Hint: Run `dots {command} --sudo-only` in a terminal.

## `sudo-declined`

- Message: the sudo password dialog was cancelled or the password was refused, so the steps that need sudo were not applied
- Hint: Run `dots {command} --sudo-only` in a terminal.

## `declined`

- Message: the plan was not confirmed, so nothing was changed
- Hint: Re-run and answer yes, or pass `--yes`.

## `interrupted`

- Message: interrupted by a second signal; the run was cut short
- Hint: Check the state with `dots status`, then re-run the command.

## `lock-busy`

- Message: another dots run holds the lock (pid {pid})
- Hint: Wait for it to finish, then retry.

## `lock-conflicted`

- Message: dots.lock has merge-conflict markers
- Hint: Run `dots lock --fix` to regenerate it.
- Provenance: `file`

## `lock-invalid`

- Message: dots.lock cannot be read: {detail}
- Hint: Run `dots lock --fix` to regenerate it, keeping every valid row.
- Provenance: `file`

## `upgrade-blocked`

- Message: `{package}` cannot move to {version}: it would violate `{dependent}`'s requirement `{spec}`
- Hint: Relax the requirement in `{dependent}`, or upgrade `{dependent}` first.
- Provenance: `file`

## `lock-write-failed`

- Message: could not write dots.lock: {detail}
- Hint: Check that the repo directory is writable.
- Provenance: `file`

## `active-root-missing`

- Message: the active root `{name}` ({path}) no longer exists, so every link dots made through it dangles
- Hint: dots use main

## `unknown-root`

- Message: no root called `{name}` (known: {known})
- Hint: `dots roots` lists the roots; pass a path to switch to another checkout.

## `no-previous-root`

- Message: there is no previous root to switch back to
- Hint: `dots roots` lists the known roots; `dots use <name>` switches to one.

## `root-missing`

- Message: the root `{name}` ({path}) does not exist any more
- Hint: Switch to another root with `dots use`, or recreate the worktree with `git worktree add`.

## `bad-root-name`

- Message: `{name}` is not a usable trial name
- Hint: Use letters, digits, `.`, `_` and `-`.

## `worktree-exists`

- Message: {path} already exists
- Hint: Pick another name, or `dots use {name}` if that directory is already a trial.

## `not-a-git-repo`

- Message: {root} is not a git repository, so there is nothing to make a worktree of
- Hint: Run `git init` in it (and commit) first.

## `worktree-failed`

- Message: git could not do that: {detail}
- Hint: Fix the git problem and run the command again.

## `source-invalid`

- Message: `{input}` is not a source: {detail}
- Hint: A source is `owner/repo`, `github:owner/repo[@ref]`, `git+ssh://host/path`, `git+https://host/path` or a local path (`./dir`, `/abs/dir`, `~/dir`).

## `source-unreachable`

- Message: cannot reach {source}: {detail}
- Hint: Check the address and your network or credentials. With a cached copy, `--offline` reads that.

## `source-not-cached`

- Message: {source} has not been fetched yet, and --offline forbids fetching it
- Hint: Run the command once without `--offline`.

## `source-cache-stale`

- Message: could not update {source} ({detail}); using the copy cached earlier
- Hint: Retry when the source is reachable. Nothing was changed.

## `source-busy`

- Message: another dots process is updating {source}
- Hint: Wait for it to finish, then retry.

## `source-git-failed`

- Message: git failed while reading {source}: {detail}
- Hint: Run `git -C {mirror} fsck`, or delete {mirror} so dots fetches it again.

## `git-missing`

- Message: git is needed to read a source and was not found
- Hint: Install git (`brew install git`, `apt install git`, `winget install Git.Git`) and retry.

## `ref-not-found`

- Message: {source} has no branch, tag or commit `{ref}`
- Hint: Check the spelling; `git ls-remote {source}` lists what exists.

## `source-not-dots-repo`

- Message: {source} at {rev} is not a dots repository: it has no dots.toml
- Hint: Point at a repository whose root holds `dots.toml`, `bundles/` and `packages/`.

## `source-entry-skipped`

- Message: {path} in {source} was not unpacked: {detail}
- Hint: dots skips entries that would land outside the checkout. Nothing from it was used.

## `adopt-followed`

- Message: `{dst}` belongs to `{package}`, which is followed from {source}: adopting would edit the pinned checkout
- Hint: Keep the change as a patch over the upstream file with `dots adopt {dst} --as-patch`, only on this machine with `--machine`, or take the package over with `dots eject {package}`.

## `add-wrong-kind`

- Message: `{name}` is a {actual} in {source}, not a {wanted}
- Hint: Run `dots add {actual_word} {address}`.

## `add-item-not-found`

- Message: {source} has no {kind} named `{name}`{suggestion}
- Hint: `dots search {source}` lists what it offers.

## `add-option-unavailable`

- Message: `{option}` is not available for `dots add` yet
- Hint: {detail}

## `add-exclude-unknown`

- Message: `{name}` is not a package that {item} brings in
- Hint: `--exclude` takes one of: {candidates}.

## `add-copy-blocked`

- Message: {item} cannot be copied: {detail}
- Hint: Follow it instead (`dots add` without `--copy`), or copy it from the repository that owns it.

## `pull-target-unknown`

- Message: `{target}` is neither a source nor a followed or copied item{known}
- Hint: `dots sources` lists the sources and the copies that can be pulled.

## `pull-stopped`

- Message: pulling `{source}` to {rev} was stopped: {detail}; dots.lock is unchanged
- Hint: Fix what is named below (or pull a different rev with `--to`), then pull again.

## `upstream-history-rewritten`

- Message: `{alias}` was rewritten upstream: the pinned {pinned} is not an ancestor of {head}, and {head} is not one of the pinned's
- Hint: The pinned content is still unpacked here and unchanged, so nothing breaks. Review what {head} brings (`dots pull {alias} --dry-run`) before accepting it.

## `pull-gone-upstream`

- Message: {item} no longer exists at `{path}` in the source at {rev}
- Hint: Your copy is left as it is; delete it, or keep it as a local package.

## `pull-base-missing`

- Message: {item} was copied from revision {rev} of {source}, which that source no longer has
- Hint: Without the revision there is nothing to merge from. Re-copy the item with `dots add --copy --as <new name>` and move your edits over.

## `pull-merge-conflicts`

- Message: {item} has {count} file(s) with merge conflicts: {files}
- Hint: Edit them to remove the `<<<<<<<` markers; the item is already recorded at the new revision.

## `eject-target-unknown`

- Message: no followed item matches `{target}`{known}
- Hint: Use `pkg:<name>`, `bundle:<name>` or `<alias>:<name>`; `dots sources` lists what you follow.

## `eject-not-followed`

- Message: {item} is not followed from a source: {detail}
- Hint: Only an item imported from a source can be ejected. `dots uneject` turns a copy back into a followed item.

## `eject-through-chain`

- Message: {item} reaches you through the upstream of `{alias}`, not from `{alias}` itself ({detail})
- Hint: Eject it from the source that holds it, or add that source yourself with `dots add`.

## `eject-changed-effective`

- Message: ejecting {item} would change what it resolves to ({detail}); nothing was written
- Hint: This is a bug in dots. Please report it with the item and its source; `dots override diff {item}` shows the effective object.

## `uneject-target-unknown`

- Message: no copy matches `{target}`{known}
- Hint: Use `pkg:<name>` or `bundle:<name>` of an item with an `[origin]`; `dots sources` lists the copies.

## `uneject-not-a-copy`

- Message: {item} is not a copy of a source: {detail}
- Hint: Only an item with a complete `[origin]` (made by `dots add --copy` or `dots eject`) can be followed again.

## `uneject-not-expressible`

- Message: {item} has {count} edit(s) that overrides cannot express: {edits}
- Hint: Undo those edits to follow {item} again, or keep the copy (`dots pull` merges upstream changes into it).

## `uneject-changed-effective`

- Message: following {item} again would change what it resolves to ({detail}); nothing was written
- Hint: Keep the copy, or pull it first (`dots pull {item}`) so it matches the pinned revision, then retry.

## `upstream-import-invalid`

- Message: `{import}` in `[[upstream]]` `{alias}` is not `bundle:<name>` or `pkg:<name>`
- Hint: Fix the `import` list in dots.toml.

## `upstream-item-missing`

- Message: `{alias}` imports the {kind} `{name}`, but {alias} at {rev} has none
- Hint: `dots search {alias}` lists what it offers; remove the entry from `import` in dots.toml if it is gone.

## `upstream-alias-duplicate`

- Message: two `[[upstream]]` entries use the alias `{alias}`
- Hint: Give each upstream its own `alias` in dots.toml.

## `upstream-not-locked`

- Message: `[[upstream]]` `{alias}` has no pinned rev in dots.lock
- Hint: Add it again with `dots add`, which pins it, or restore dots.lock from git.

## `upstream-missing`

- Message: {alias} at {rev} is not on this machine and could not be fetched: {detail}
- Hint: Connect to the network and retry; `dots doctor` lists the missing checkouts.

## `upstream-cycle`

- Message: upstreams follow each other in a circle: {cycle}
- Hint: Remove one `[[upstream]]` entry from the cycle.

## `upstream-policy-invalid`

- Message: `{key} = "{value}"` on the upstream `{alias}` is not a policy dots knows
- Hint: `trust` is `review` (the default) or `trusted`; `scripts` is `allow` (the default) or `deny`; `skills` is `ask` (the default) or `deny`.

## `review-required`

- Message: {source} has {count} piece(s) of code you have not reviewed, and there is no terminal to ask on
- Hint: Read them with `--dry-run` (add `--json` for the full text), then pass `--yes` to accept them.

## `review-declined`

- Message: the code from {source} was not approved; nothing was changed
- Hint: Run the command again to review it, or set `scripts = "deny"` on the upstream to drop its scripts and hooks.

## `review-plugin-unreadable`

- Message: could not read the plugin manifest of `{package}` ({provider}): {detail}
- Hint: The commands its install runs are not in the review. Check the network, or review the plugin by hand before confirming.

## `bad-root-range`

- Message: `{value}` does not name two roots
- Hint: Write it as `<a>..<b>`, for example `dots diff main..try-zellij`.

## `commit-failed`

- Message: could not commit: {detail}
- Hint: The files were changed but not committed. Commit them yourself, or fix the git problem and re-run with `--commit`.

## `native-pin-failed`

- Message: `{provider}` could not {action} `{package}`: {detail}
- Hint: The version is set in the package file; apply the provider's own pin by hand if you need it.
- Provenance: `file`

## `pin-unsupported`

- Message: `{package}` cannot be pinned: {detail}
- Hint: Pin a package that has a version to hold, or edit `version` in its package file.
- Provenance: `file`

## `patch-does-not-apply`

- Message: patch layer `{patch}` for `{dst}` no longer applies: hunk {hunk} (line {line}): {detail}
- Hint: Fix the hunk by hand, or delete `{patch}`, apply, repeat your edit and run `dots adopt {dst} --as-patch`.
- Provenance: `file`

## `method-unsupported`

- Message: `{method}` is not supported by `{provider}` on this platform
- Hint: Use a different install method, or another provider.
- Provenance: `file`

## `file-unreadable`

- Message: cannot read {file}: {detail}
- Hint: Check that the file exists and is readable.
- Provenance: `file`

## `schema-syntax`

- Message: {file}:{line} is not valid TOML: {detail}
- Hint: Fix the syntax error at the reported position.
- Provenance: `file`, `line`

## `schema-wrong-type`

- Message: `{key}` in {file}:{line} must be {expected}, found {found}
- Hint: Change the value to {expected}.
- Provenance: `file`, `line`

## `schema-missing-key`

- Message: {file} is missing the required key `{key}`
- Hint: Add `{key}` to {file}.
- Provenance: `file`

## `schema-invalid-value`

- Message: invalid value for `{key}` in {file}:{line}: {detail}
- Hint: {hint}
- Provenance: `file`, `line`

## `escape-hatch-path`

- Message: path `{path}` in {file}:{line} uses the `//` repo-root escape hatch
- Hint: Move the file into the package directory; a package with a `//` path cannot be copied with `dots add --copy`.
- Provenance: `file`, `line`

## `target-not-active`

- Message: `{name}` is {detail}, so there is nothing to do for it
- Hint: {hint}

## `facts-override-ignored`

- Message: `[facts] {key}` in machine.toml is ignored: {detail}
- Hint: Only `sudo`, `gui` and `wsl` can be overridden (true or false); `os`, `distro` and `arch` are always detected.

## `manual-invalid`

- Message: {file}: {detail}
- Hint: Fix the front matter (`id`, `title`, `when`, `after`, `check`, `shell`, `requires`, `revision`, `interactive`).
- Provenance: `file`, `line`

## `manual-unknown`

- Message: no manual action `{id}`
- Hint: Run `dots todo` to see the ids; they look like `<package>/<id>`.

## `manual-duplicate-id`

- Message: two manual actions of one package share the id `{id}` (the other is {other})
- Hint: Give each file under manual/ its own `id`.
- Provenance: `file`

## `duplicate-name`

- Message: the {kind} `{name}` is defined twice: {left} and {right}
- Hint: A name is the only identity, whatever folder the file sits in. Rename or delete one of them.
- Provenance: `file`

## `package-missing-manifest`

- Message: {file} has no package.toml; the directory is skipped
- Hint: Add a package.toml (`schema = 1` and `name`), or delete the directory.
- Provenance: `file`

## `machine-profile-missing`

- Message: machine profile `{profile}` not found at {file}
- Hint: Create the profile, or fix `profile` in machine.toml.
- Provenance: `file`

## `unknown-fact`

- Message: unknown fact `{key}` in condition
- Hint: Run `dots facts` to see the available facts.{suggestion}
- Provenance: `file`, `line`

## `condition-syntax`

- Message: {detail}
- Hint: Conditions use cfg() syntax, e.g. `all(os = "linux", not(tag = "remote"))`.
- Provenance: `file`, `line`

## `condition-type`

- Message: {detail}
- Hint: Compare facts to quoted values; only boolean keys can stand alone.
- Provenance: `file`, `line`

## `unknown-package`

- Message: unknown package `{name}`
- Hint: Check the spelling, or add it under packages/.{suggestion}
- Provenance: `file`

## `unknown-bundle`

- Message: unknown bundle `{name}`
- Hint: Check the spelling, or add it under bundles/.{suggestion}
- Provenance: `file`

## `package-conflict`

- Message: `{left}` conflicts with `{right}`, but both are selected
- Hint: Remove one of them from your bundles, or add it to `exclude` in machine.toml.
- Provenance: `left`, `right`

## `excluded-dependency`

- Message: `{package}` is excluded on this machine but `{required_by}` requires it
- Hint: Remove `{package}` from `exclude` in machine.toml, or exclude `{required_by}` too.
- Provenance: `file`

## `script-no-check`

- Message: the script provider of `{package}` has no `check`
- Hint: Add a `check` command to [providers.script] in {file} so dots can tell whether the package is installed.
- Provenance: `file`

## `skill-conflict`

- Message: skill `{skill}` for {agent} is placed by {owners}
- Hint: Two declarations cannot place one skill directory: drop one, or give it another `name`. Neither copy is placed until then.

## `skill-not-accepted`

- Message: skill `{item}` is not accepted: {detail}
- Hint: {next}

## `skill-held`

- Message: `{item}` is held back: {why}
- Hint: The rest of its package is installed. Read the skill with `{accept} --dry-run`, then accept it with `{accept}`.

## `skill-unknown`

- Message: `{item}` is not a held skill ({known})
- Hint: Name a package (`app`), a skill (`app/fork-msg`), either with `<alias>:` in front, or an item as `dots status` shows it.

## `agent-skill-with-provider`

- Message: `{package}` declares `[providers.agent-skill]` next to `[providers.{other}]`
- Hint: Declare the skill as a `[[skills]]` entry in {file}: `agent-skill` is for packages that only ship a skill, and is never chosen over a real installer.
- Provenance: `file`

## `requires-sudo-redundant`

- Message: `{package}` sets `requires_sudo` on its `{provider}` provider, which already needs root
- Hint: Remove `requires_sudo` from {file}: a `{provider}` install is always a sudo step.
- Provenance: `file`

## `script-unpinned-fetch`

- Message: a script of `{package}` pipes a download into a shell: `{snippet}`
- Hint: Declare `fetch = { url, sha256 }` in [providers.script] in {file} and run it with `install = "sh {fetched}"` so the installer is pinned.
- Provenance: `file`

## `merge-type-mismatch`

- Message: `{path}` is {left_type} in {left} but {right_type} in {right}
- Hint: Make both layers use the same type, or delete the key in the later layer with "__dots_delete__".
- Provenance: `left`, `right`

## `layer-parse-error`

- Message: {file}:{line} is not valid {format}: {detail}
- Hint: Fix the syntax error at the reported position.
- Provenance: `file`, `line`

## `file-source-missing`

- Message: source `{src}` of a [[files]] entry in {file} {detail}
- Hint: Create the source file, or fix `src` (paths are relative to the package directory; `//` starts at the repo root). A submodule needs `git submodule update --init`.
- Provenance: `file`

## `set-path-not-table`

- Message: `{path}` crosses `{at}`, which is {found}, not a table
- Hint: Fix the key path in `[[files.set]]`, or change the value it crosses.
- Provenance: `file`

## `directive-error`

- Message: {file}:{line}: {detail}
- Hint: Fix the directive at the reported position; directives are `dots:if`, `dots:elif`, `dots:else`, `dots:end`, `dots:if!`, `dots:include` and `@dots(expr)@`.
- Provenance: `file`, `line`

## `fragment-collision`

- Message: fragments from `{left}` and `{right}` both set `{key}` at priority {priority} in {dst}
- Hint: Give one of the fragments a different `priority`, or drop the key from one of them.
- Provenance: `left`, `right`

## `include-unsupported`

- Message: no native include mechanism is known for `{dst}`
- Hint: Drop `kind = "include"` to concatenate the layers, or set `format` to one that has includes.

## `write-failed`

- Message: cannot write {path}: {detail}
- Hint: Check permissions and free space. The previous content is untouched.

## `parent-symlink`

- Message: not writing {path}: its parent {link} is a symlink dots does not own (to {target})
- Hint: Writing would change files inside the link target. Replace the link with a real directory (move what it holds there), or remove it, then run `dots apply` again.

## `backup-not-found`

- Message: no backup exists for run `{run_id}`
- Hint: Backups are kept under the state directory in backup/<run-id>/; check the run id.

## `restore-skipped`

- Message: `{path}` was changed after dots wrote it, so it was left as is
- Hint: Move or delete it, then run `dots restore {run_id}` again.

## `setting-failed`

- Message: cannot change {setting}: {detail}
- Hint: Run the command shown in `dots plan` by hand to see why. Nothing else of this run was undone.

## `restart-failed`

- Message: could not restart {app}: {detail}
- Hint: Quit and reopen {app} yourself; the setting is already written.

## `service-failed`

- Message: cannot {action} the service `{service}`: {detail}
- Hint: Run `dots status` for its state, and the manager's own logs (`journalctl --user -u <unit>`, `brew services info`) for why.

## `hook-failed`

- Message: the {event} hook of `{package}` failed: {detail} (log: {log})
- Hint: Fix the command in the package's `[hooks]` and run `dots apply {package}` again; a failed hook runs again until it passes.

## `service-name-invalid`

- Message: the service name `{name}` of package `{package}` is not allowed
- Hint: A service name, and the unit or label it uses, may only contain letters, digits, `.`, `_`, `@` and `-`, and cannot start with `-`. It ends up in commands, so nothing else is accepted.

## `not-initialized`

- Message: no dots repo at {root}
- Hint: Run `dots init` to set this machine up, or `dots init --from <source>` to clone your repo.

## `init-machine-exists`

- Message: a machine config already exists at {path}
- Hint: `dots init` never overwrites it. Edit it, or move it aside and run `dots init` again.

## `init-root-exists`

- Message: {path} already exists and is not empty
- Hint: Pick another location with `--root <path>`, or run `dots init` without `--from` to use the repo already there.

## `clone-failed`

- Message: cannot clone {source}: {detail}
- Hint: Check the source, your network and your credentials, then run `dots init --from {source}` again.

## `init-answers-needed`

- Message: no answer for required setting(s): {settings}
- Hint: Run `dots init` in a terminal to be asked, or add the values under `[settings.<pkg>]` in the repo's dots.toml, then run `dots init` again (without `--from`).

## `bin-not-found`

- Message: `{bin}` is not an executable on PATH
- Hint: Check the spelling, or run `dots bins` to list what is on PATH. If dots installed it, run `dots doctor` to check PATH order.

## `latest-lookup-failed`

- Message: could not look up the latest versions from {provider}: {detail}
- Hint: Run `dots outdated --refresh` again later, or `dots doctor` to check the provider.

## `address-invalid`

- Message: `{address}` is not a valid address: {detail}
- Hint: Addresses look like `pkg:<name>`, `pkg:<name>/file:<dst>` or `bundle:<name>`.

## `address-not-found`

- Message: nothing exists at `{address}`
- Hint: Check the address with `dots status` or `dots override list`.{suggestion}

## `redundant-override`

- Message: override `{address}` sets `{path}` to the value it already has
- Hint: Remove the key from {file}; it changes nothing.
- Provenance: `file`, `line`

## `edit-unknown-target`

- Message: nothing to edit at `{target}`
- Hint: Targets are a package, `<pkg>:<relpath>`, a bundle, an override address, a todo id or `machine`.{suggestion}

## `edit-repo-broken`

- Message: the repo does not load, so `{target}` cannot be resolved
- Hint: {detail}. Package, bundle, package-file and machine targets still work; fix the repo first for override and todo targets.

## `edit-ambiguous-target`

- Message: `{target}` matches more than one thing: {matches}
- Hint: Pick one with `--kind {choices}`.

## `edit-outside-target`

- Message: `{target}` points outside its package
- Hint: Use a path inside the package directory, without `..` or links that leave it.

## `edit-followed-item`

- Message: `{target}` comes from a followed upstream and cannot be edited here
- Hint: Run `dots edit {address}` instead; an override changes it without touching the upstream.

## `edit-not-text`

- Message: {target} is not valid UTF-8 text
- Hint: `dots edit` handles text files only; edit this one with another tool.

## `edit-too-large`

- Message: {target} is larger than 1 MiB
- Hint: `dots edit` handles files up to 1 MiB; edit this one with another tool.

## `edit-conflict`

- Message: {target} changed on disk since it was read
- Hint: Nothing was written. Read it again (the current sha is in the data), then merge and retry.

## `editor-failed`

- Message: the editor `{editor}` did not finish cleanly
- Hint: Set $EDITOR to a command that exits 0 once the file is saved.

## `adopt-not-managed`

- Message: `{dst}` is not a file that dots manages
- Hint: Run `dots status --all` to list managed files, or pass the destination as it appears there.

## `adopt-not-modified`

- Message: `{dst}` is `{state}`, not `modified`: there is nothing to adopt
- Hint: `dots adopt` takes a managed copy, render or inject file that was edited after apply. See `dots status`.

## `adopt-unsupported`

- Message: cannot adopt `{dst}`: {detail}
- Hint: Edit the source in the repo directly, or pick another layer with `--layer`.

## `adopt-base-unknown`

- Message: cannot adopt `{dst}`: the last rendered version is unavailable ({detail})
- Hint: Run `dots apply` (your version is backed up first), then make the edit in the repo.

## `adopt-conflict`

- Message: your edit to `{dst}` conflicts with {file}: {detail}
- Hint: Nothing was written. Change {file} by hand, or adopt into another layer with `--layer` or `--machine`.
- Provenance: `file`

## `adopt-ineffective`

- Message: adopting into {file} would not reproduce your version of `{dst}`: {detail}
- Hint: A later layer, a directive or a `[[files.set]]` overrides it. Nothing was written. Try `--machine` or a later `--layer`.
- Provenance: `file`

## `adopt-unknown-layer`

- Message: `{layer}` is not a layer of `{dst}` (layers: {layers})
- Hint: Pass one of the listed layers, a platform name such as `macos`, or use `--machine`.

## `bun-missing`

- Message: `dots web` needs Bun, and `bun` is not on PATH
- Hint: Install Bun 1.2 or newer from https://bun.sh, then run `dots web` again.

## `bun-too-old`

- Message: `dots web` needs Bun {required} or newer, but found Bun {found}
- Hint: Upgrade Bun (`bun upgrade`, or see https://bun.sh), then run `dots web` again.

## `web-not-built`

- Message: this dots binary was built without the web app
- Hint: Build dots with Bun installed (and without DOTS_WEB_SKIP) to include it, or install a release build.

## `web-start-failed`

- Message: could not start the web server: {detail}
- Hint: Check that `bun` runs (`bun --version`) and that the data directory is writable.

## `port-in-use`

- Message: port {port} is already in use
- Hint: Pick another port with `dots web --port <n>`, or omit `--port` to use a free one.
