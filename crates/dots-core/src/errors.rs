//! The error-code registry: the single source for `docs/errors.md`, the JSON `errors[].code`
//! values and the hint text (design D4).

/// One registered error. Templates use `{name}` placeholders filled by [`fill`].
#[derive(Debug, Clone, Copy)]
pub struct ErrorDef {
    pub code: &'static str,
    pub message: &'static str,
    pub hint: &'static str,
    /// Provenance fields this error carries (`file`, `line`, `left`, `right`, ...).
    pub provenance: &'static [&'static str],
}

macro_rules! def {
    ($code:literal, $msg:literal, $hint:literal, [$($p:literal),*]) => {
        ErrorDef { code: $code, message: $msg, hint: $hint, provenance: &[$($p),*] }
    };
}

pub static REGISTRY: &[ErrorDef] = &[
    def!(
        "not-implemented",
        "`{command}` is not implemented yet.",
        "This command is a placeholder in this build; see the roadmap in README.md.",
        []
    ),
    def!(
        "usage-error",
        "{detail}",
        "Run `{help}` to see the accepted arguments.",
        []
    ),
    def!(
        "bad-duration",
        "`{value}` is not a duration",
        "Use a number and a unit: `90m`, `12h`, `30d` or `2w`.",
        []
    ),
    def!(
        "confirmation-required",
        "confirmation required: pass --yes",
        "Re-run with `--yes` to accept, or run interactively.",
        []
    ),
    def!(
        "schema-unknown-key",
        "unknown key `{key}` in {file}:{line}",
        "Did you mean `{suggestion}`?",
        ["file", "line"]
    ),
    def!(
        "schema-unsupported",
        "{file} uses schema {found}, which this dots does not support",
        "Use a dots version that supports schema {found}, or lower `schema` in the file.",
        ["file"]
    ),
    def!(
        "schema-name-mismatch",
        "{file} declares name `{declared}` but its location says `{expected}`",
        "Rename the file or directory, or fix `name` in {file}.",
        ["file"]
    ),
    def!(
        "poke-not-link",
        "`{package}`: `poke` on `{dst}` needs mode `link`, but the entry is `{mode}` ({file}:{line})",
        "`poke` applies only to `link` entries. Remove it, or change the entry to `mode = \"link\"`.",
        ["file", "line"]
    ),
    def!(
        "path-escapes-package",
        "path `{path}` in {file} escapes the package directory",
        "Use a path inside the package directory; `..` and absolute sources are not allowed.",
        ["file", "line"]
    ),
    def!(
        "dots-too-old",
        "this repo requires dots {required}, but this is dots {current}",
        "Upgrade dots, or lower `requires_dots` in dots.toml.",
        ["file"]
    ),
    def!(
        "version-conflict",
        "`{package}` has conflicting version requirements: {left} vs {right}",
        "No version satisfies both. Fix one of them, or override the dependent's `requires`.",
        ["left", "right"]
    ),
    def!(
        "version-unsupported",
        "`{provider}` cannot install the version `{version}` of `{package}`",
        "Use a version form the provider supports, or switch provider.",
        ["file"]
    ),
    def!(
        "version-spec-invalid",
        "`{spec}` is not a valid version spec",
        "Use one of: `latest`, an exact version (`1.2.3`), a prefix (`1` or `1.2`), a floor (`>=1.2`), or `git:<ref>`.",
        ["file", "line"]
    ),
    def!(
        "no-provider-satisfies",
        "no provider can satisfy `{package}`",
        "Install or enable one of the candidate providers, or declare another provider for `{package}`.",
        ["file"]
    ),
    def!(
        "provider-unknown",
        "package `{package}` uses provider `{provider}`, which this build of dots ({version}) does not know",
        "Upgrade dots (the repo may need a newer version than `requires_dots` says), or fix the provider name.",
        ["file"]
    ),
    def!(
        "provider-unavailable",
        "provider `{provider}` is not available on this machine",
        "Run `dots doctor`, or choose another provider with `dots migrate {package} --to <provider>`.",
        []
    ),
    def!(
        "binary-collision",
        "`{bin}` is provided by both `{left}` and `{right}`",
        "Declare `conflicts` or `replaces` on one package, or remove one of them.",
        ["left", "right"]
    ),
    def!(
        "dependency-cycle",
        "dependency cycle: {cycle}",
        "Break the cycle by removing one `requires` edge.",
        ["file"]
    ),
    def!(
        "name-collision",
        "`{name}` is defined more than once ({left}, {right})",
        "Rename one definition, or exclude one with `--exclude`.",
        ["left", "right"]
    ),
    def!(
        "unknown-tag",
        "unknown tag `{tag}`",
        "Declare it under `tags` in dots.toml; did you mean `{suggestion}`?",
        ["file", "line"]
    ),
    def!(
        "unknown-platform",
        "unknown platform `{platform}`",
        "Did you mean `{suggestion}`? Custom platforms are declared in dots.toml.",
        ["file", "line"]
    ),
    def!(
        "unknown-name",
        "unknown name `{name}` in {file}:{line}",
        "Check the spelling; run `dots config list` to see available settings.",
        ["file", "line"]
    ),
    def!(
        "setting-no-default",
        "setting `{setting}` has no default and no value",
        "Give it a default in package.toml, or run `dots config set {setting} <value>`.",
        ["file"]
    ),
    def!(
        "setting-conflict",
        "setting `{setting}` is set differently by {left} and {right}",
        "Set it explicitly with `dots config set {setting} <value> --repo`.",
        ["left", "right"]
    ),
    def!(
        "setting-ref-unresolved",
        "`{reference}` does not refer to a declared setting",
        "Declare the setting in package.toml, or fix the reference.",
        ["file", "line"]
    ),
    def!(
        "setting-invalid",
        "`{setting}` set in {origin} is invalid: {detail}",
        "Fix the value in {origin}, or run `dots config set {setting} <value>`.",
        ["origin"]
    ),
    def!(
        "setting-required",
        "`{setting}` is required and has no value",
        "dots config set {setting} <value>",
        []
    ),
    def!(
        "setting-unknown",
        "no declared setting `{setting}`.{suggestion}",
        "Run `dots config list` to see the settings.",
        []
    ),
    def!(
        "setting-key-invalid",
        "`{key}` is not a setting key",
        "Name a setting as <package>.<setting>, like `ghostty.font_size`.",
        []
    ),
    def!(
        "setting-stale",
        "`{setting}` is set in {origin} but no package declares it",
        "Remove it, or run `dots config unset {setting}` for the machine scope.",
        ["origin"]
    ),
    def!(
        "setting-inapplicable",
        "setting `{setting}` does not exist on this machine (its `when` is false)",
        "Settings with a `when` condition can only be set where it holds.",
        []
    ),
    def!(
        "setting-secret-scope",
        "`{setting}` is secret and can only be set in machine.toml, not in {origin}",
        "Use `dots config set {setting} <value>` (machine scope) and remove it from {origin}.",
        ["origin"]
    ),
    def!(
        "override-identity-field",
        "`{field}` is an identity field and cannot be overridden",
        "Use `dots eject {address}` to take ownership instead.",
        ["file"]
    ),
    def!(
        "stale-override",
        "override `{address}` refers to something that no longer exists",
        "Remove it, or run `dots override edit {address}` to update it.",
        ["file"]
    ),
    def!(
        "origin-modified",
        "`origin` of `{address}` was edited; it is an identity field",
        "Restore it, or run `dots eject {address}` to make the item your own.",
        ["file"]
    ),
    def!(
        "integrity-mismatch",
        "checksum mismatch for `{item}`: expected {expected}, got {actual}",
        "If the change is expected run `dots pull`; otherwise investigate before running anything.",
        ["file"]
    ),
    def!(
        "check-failed-after-install",
        "install of `{package}` succeeded but its check fails",
        "See the log: {log}. Fix the package's `check` or `install` command.",
        ["file"]
    ),
    def!(
        "timeout",
        "`{package}` {action} exceeded its timeout of {timeout}",
        "Raise `timeout` in the package, or investigate the hang in {log}.",
        []
    ),
    def!(
        "query-timeout",
        "the check of `{package}` did not finish within {timeout}: `{command}`",
        "Something in the command is waiting (a prompt, a dead network). Fix it, or raise the limit with DOTS_QUERY_TIMEOUT (e.g. `DOTS_QUERY_TIMEOUT=5m`). Other packages are unaffected.",
        []
    ),
    def!(
        "version-query-timeout",
        "the {what} query of `{package}` did not finish within {timeout}; its version is unknown",
        "Raise the limit with DOTS_QUERY_TIMEOUT (e.g. `DOTS_QUERY_TIMEOUT=5m`), or fix the command in the package's `{what}`.",
        []
    ),
    def!(
        "min-rev-not-reached",
        "{detail}",
        "`min_rev` is the oldest commit the repo's config works with. Push or merge a commit that contains it to the package's `branch`, commit or stash the local changes in the clone, or lower `min_rev`.",
        []
    ),
    def!(
        "min-rev-downgrade",
        "{package}: min_rev would go down from {from} to {to} ({detail})",
        "Pass --allow-downgrade to write it anyway, or pin a commit that contains {from}. Machines already past the new minimum keep their build.",
        []
    ),
    def!(
        "min-rev-incomparable",
        "{package}: cannot tell whether {to} is newer than min_rev {from} ({detail})",
        "Check the network and that {to} exists in the package's repository, or pass --allow-downgrade to write it without the check.",
        []
    ),
    def!(
        "min-rev-unchecked",
        "{package}: min_rev {min_rev} could not be checked ({reason})",
        "The package is left as it is. Check the network and the repository url, then run the command again.",
        []
    ),
    def!(
        "claude-marketplace-conflict",
        "marketplace {marketplace} is declared from {settings} in the settings of {dir}, the package declares {declared}",
        "Claude drops a marketplace whose registered source differs from the one the user settings declare. Make `extraKnownMarketplaces.{marketplace}` in that settings.json match the package's source, or remove the entry; dots never edits that key.",
        []
    ),
    def!(
        "claude-plugin-tip-not-reached",
        "{package}: {dir} is at {reached}, not at {tip}, the newest commit of its marketplace ({reason})",
        "The marketplace may not have fetched the commit yet. Run `dots upgrade {package}` again later.",
        []
    ),
    def!(
        "claude-settings-restored",
        "`{command}` changed {file}; dots restored its previous content",
        "dots changes a Claude settings.json only by a claude-plugin package's own `enabledPlugins` entry. If a running Claude session saved an edit to that file during the command, make it again.",
        []
    ),
    def!(
        "run-as-root",
        "dots is running under sudo (as root, for {user})",
        "Run `dots apply --with-sudo` without sudo: dots asks for the password itself and runs only the steps that need root as root. To run as root anyway, set DOTS_ALLOW_SUDO=1.",
        []
    ),
    def!(
        "elevated-untrusted-links",
        "this shell is elevated and cannot follow symlinks a normal shell made ({links}): Windows treats them as untrusted mount points",
        "Run dots from a normal (non-elevated) shell, and use `--with-sudo` for the steps that need admin. To go on from an elevated shell anyway, set DOTS_ALLOW_ELEVATED=1.",
        []
    ),
    def!(
        "skipped-due-to-dep",
        "`{package}` skipped because `{dependency}` failed",
        "Fix `{dependency}` and re-run `dots apply {package}`.",
        []
    ),
    def!(
        "action-failed",
        "`{package}` {action} via {provider} failed: {detail}",
        "See the log: {log}. Fix the cause, then re-run `dots apply {package}`.",
        []
    ),
    def!(
        "old-copy-taken-over",
        "`{package}`: {detail}",
        "Nothing to do: the new install now owns the {provider} package, so removing the old copy would have removed it.",
        []
    ),
    def!(
        "plan-failed",
        "cannot plan `{package}`: {detail}",
        "Run `dots why {package}` to see the provider choice, or change the package's version or provider.",
        []
    ),
    def!(
        "sudo-failed",
        "could not get root access for `{package}`",
        "Run `sudo -v` in a terminal and retry `dots apply --with-sudo`, or move the package to a provider that needs no root.",
        []
    ),
    def!(
        "sudo-unavailable",
        "no way to ask for the sudo password without a terminal, so the steps that need sudo were not applied",
        "Run `dots {command} --sudo-only` in a terminal.",
        []
    ),
    def!(
        "sudo-declined",
        "the sudo password dialog was cancelled or the password was refused, so the steps that need sudo were not applied",
        "Run `dots {command} --sudo-only` in a terminal.",
        []
    ),
    def!(
        "declined",
        "the plan was not confirmed, so nothing was changed",
        "Re-run and answer yes, or pass `--yes`.",
        []
    ),
    def!(
        "interrupted",
        "interrupted by a second signal; the run was cut short",
        "Check the state with `dots status`, then re-run the command.",
        []
    ),
    def!(
        "lock-busy",
        "another dots run holds the lock (pid {pid})",
        "Wait for it to finish, then retry.",
        []
    ),
    def!(
        "lock-conflicted",
        "dots.lock has merge-conflict markers",
        "Run `dots lock --fix` to regenerate it.",
        ["file"]
    ),
    def!(
        "lock-invalid",
        "dots.lock cannot be read: {detail}",
        "Run `dots lock --fix` to regenerate it, keeping every valid row.",
        ["file"]
    ),
    def!(
        "upgrade-blocked",
        "`{package}` cannot move to {version}: it would violate `{dependent}`'s requirement `{spec}`",
        "Relax the requirement in `{dependent}`, or upgrade `{dependent}` first.",
        ["file"]
    ),
    def!(
        "lock-write-failed",
        "could not write dots.lock: {detail}",
        "Check that the repo directory is writable.",
        ["file"]
    ),
    def!(
        "active-root-missing",
        "the active root `{name}` ({path}) no longer exists, so every link dots made through it dangles",
        "dots use main",
        []
    ),
    def!(
        "unknown-root",
        "no root called `{name}` (known: {known})",
        "`dots roots` lists the roots; pass a path to switch to another checkout.",
        []
    ),
    def!(
        "no-previous-root",
        "there is no previous root to switch back to",
        "`dots roots` lists the known roots; `dots use <name>` switches to one.",
        []
    ),
    def!(
        "root-missing",
        "the root `{name}` ({path}) does not exist any more",
        "Switch to another root with `dots use`, or recreate the worktree with `git worktree add`.",
        []
    ),
    def!(
        "bad-root-name",
        "`{name}` is not a usable trial name",
        "Use letters, digits, `.`, `_` and `-`.",
        []
    ),
    def!(
        "worktree-exists",
        "{path} already exists",
        "Pick another name, or `dots use {name}` if that directory is already a trial.",
        []
    ),
    def!(
        "not-a-git-repo",
        "{root} is not a git repository, so there is nothing to make a worktree of",
        "Run `git init` in it (and commit) first.",
        []
    ),
    def!(
        "worktree-failed",
        "git could not do that: {detail}",
        "Fix the git problem and run the command again.",
        []
    ),
    def!(
        "source-invalid",
        "`{input}` is not a source: {detail}",
        "A source is `owner/repo`, `github:owner/repo[@ref]`, `git+ssh://host/path`, `git+https://host/path` or a local path (`./dir`, `/abs/dir`, `~/dir`).",
        []
    ),
    def!(
        "source-unreachable",
        "cannot reach {source}: {detail}",
        "Check the address and your network or credentials. With a cached copy, `--offline` reads that.",
        []
    ),
    def!(
        "source-not-cached",
        "{source} has not been fetched yet, and --offline forbids fetching it",
        "Run the command once without `--offline`.",
        []
    ),
    def!(
        "source-cache-stale",
        "could not update {source} ({detail}); using the copy cached earlier",
        "Retry when the source is reachable. Nothing was changed.",
        []
    ),
    def!(
        "source-busy",
        "another dots process is updating {source}",
        "Wait for it to finish, then retry.",
        []
    ),
    def!(
        "source-git-failed",
        "git failed while reading {source}: {detail}",
        "Run `git -C {mirror} fsck`, or delete {mirror} so dots fetches it again.",
        []
    ),
    def!(
        "git-missing",
        "git is needed to read a source and was not found",
        "Install git (`brew install git`, `apt install git`, `winget install Git.Git`) and retry.",
        []
    ),
    def!(
        "ref-not-found",
        "{source} has no branch, tag or commit `{ref}`",
        "Check the spelling; `git ls-remote {source}` lists what exists.",
        []
    ),
    def!(
        "source-not-dots-repo",
        "{source} at {rev} is not a dots repository: it has no dots.toml",
        "Point at a repository whose root holds `dots.toml`, `bundles/` and `packages/`.",
        []
    ),
    def!(
        "source-entry-skipped",
        "{path} in {source} was not unpacked: {detail}",
        "dots skips entries that would land outside the checkout. Nothing from it was used.",
        []
    ),
    def!(
        "adopt-followed",
        "`{dst}` belongs to `{package}`, which is followed from {source}: adopting would edit the pinned checkout",
        "Keep the change as a patch over the upstream file with `dots adopt {dst} --as-patch`, only on this machine with `--machine`, or take the package over with `dots eject {package}`.",
        []
    ),
    def!(
        "add-wrong-kind",
        "`{name}` is a {actual} in {source}, not a {wanted}",
        "Run `dots add {actual_word} {address}`.",
        []
    ),
    def!(
        "add-item-not-found",
        "{source} has no {kind} named `{name}`{suggestion}",
        "`dots search {source}` lists what it offers.",
        []
    ),
    def!(
        "add-option-unavailable",
        "`{option}` is not available for `dots add` yet",
        "{detail}",
        []
    ),
    def!(
        "add-exclude-unknown",
        "`{name}` is not a package that {item} brings in",
        "`--exclude` takes one of: {candidates}.",
        []
    ),
    def!(
        "add-copy-blocked",
        "{item} cannot be copied: {detail}",
        "Follow it instead (`dots add` without `--copy`), or copy it from the repository that owns it.",
        []
    ),
    def!(
        "pull-target-unknown",
        "`{target}` is neither a source nor a followed or copied item{known}",
        "`dots sources` lists the sources and the copies that can be pulled.",
        []
    ),
    def!(
        "pull-stopped",
        "pulling `{source}` to {rev} was stopped: {detail}; dots.lock is unchanged",
        "Fix what is named below (or pull a different rev with `--to`), then pull again.",
        []
    ),
    def!(
        "upstream-history-rewritten",
        "`{alias}` was rewritten upstream: the pinned {pinned} is not an ancestor of {head}, and {head} is not one of the pinned's",
        "The pinned content is still unpacked here and unchanged, so nothing breaks. Review what {head} brings (`dots pull {alias} --dry-run`) before accepting it.",
        []
    ),
    def!(
        "pull-gone-upstream",
        "{item} no longer exists at `{path}` in the source at {rev}",
        "Your copy is left as it is; delete it, or keep it as a local package.",
        []
    ),
    def!(
        "pull-base-missing",
        "{item} was copied from revision {rev} of {source}, which that source no longer has",
        "Without the revision there is nothing to merge from. Re-copy the item with `dots add --copy --as <new name>` and move your edits over.",
        []
    ),
    def!(
        "pull-merge-conflicts",
        "{item} has {count} file(s) with merge conflicts: {files}",
        "Edit them to remove the `<<<<<<<` markers; the item is already recorded at the new revision.",
        []
    ),
    def!(
        "eject-target-unknown",
        "no followed item matches `{target}`{known}",
        "Use `pkg:<name>`, `bundle:<name>` or `<alias>:<name>`; `dots sources` lists what you follow.",
        []
    ),
    def!(
        "eject-not-followed",
        "{item} is not followed from a source: {detail}",
        "Only an item imported from a source can be ejected. `dots uneject` turns a copy back into a followed item.",
        []
    ),
    def!(
        "eject-through-chain",
        "{item} reaches you through the upstream of `{alias}`, not from `{alias}` itself ({detail})",
        "Eject it from the source that holds it, or add that source yourself with `dots add`.",
        []
    ),
    def!(
        "eject-changed-effective",
        "ejecting {item} would change what it resolves to ({detail}); nothing was written",
        "This is a bug in dots. Please report it with the item and its source; `dots override diff {item}` shows the effective object.",
        []
    ),
    def!(
        "uneject-target-unknown",
        "no copy matches `{target}`{known}",
        "Use `pkg:<name>` or `bundle:<name>` of an item with an `[origin]`; `dots sources` lists the copies.",
        []
    ),
    def!(
        "uneject-not-a-copy",
        "{item} is not a copy of a source: {detail}",
        "Only an item with a complete `[origin]` (made by `dots add --copy` or `dots eject`) can be followed again.",
        []
    ),
    def!(
        "uneject-not-expressible",
        "{item} has {count} edit(s) that overrides cannot express: {edits}",
        "Undo those edits to follow {item} again, or keep the copy (`dots pull` merges upstream changes into it).",
        []
    ),
    def!(
        "uneject-changed-effective",
        "following {item} again would change what it resolves to ({detail}); nothing was written",
        "Keep the copy, or pull it first (`dots pull {item}`) so it matches the pinned revision, then retry.",
        []
    ),
    def!(
        "upstream-import-invalid",
        "`{import}` in `[[upstream]]` `{alias}` is not `bundle:<name>` or `pkg:<name>`",
        "Fix the `import` list in dots.toml.",
        []
    ),
    def!(
        "upstream-item-missing",
        "`{alias}` imports the {kind} `{name}`, but {alias} at {rev} has none",
        "`dots search {alias}` lists what it offers; remove the entry from `import` in dots.toml if it is gone.",
        []
    ),
    def!(
        "upstream-alias-duplicate",
        "two `[[upstream]]` entries use the alias `{alias}`",
        "Give each upstream its own `alias` in dots.toml.",
        []
    ),
    def!(
        "upstream-not-locked",
        "`[[upstream]]` `{alias}` has no pinned rev in dots.lock",
        "Add it again with `dots add`, which pins it, or restore dots.lock from git.",
        []
    ),
    def!(
        "upstream-missing",
        "{alias} at {rev} is not on this machine and could not be fetched: {detail}",
        "Connect to the network and retry; `dots doctor` lists the missing checkouts.",
        []
    ),
    def!(
        "upstream-cycle",
        "upstreams follow each other in a circle: {cycle}",
        "Remove one `[[upstream]]` entry from the cycle.",
        []
    ),
    def!(
        "upstream-policy-invalid",
        "`{key} = \"{value}\"` on the upstream `{alias}` is not a policy dots knows",
        "`trust` is `review` (the default) or `trusted`; `scripts` is `allow` (the default) or `deny`; `skills` is `ask` (the default) or `deny`.",
        []
    ),
    def!(
        "review-required",
        "{source} has {count} piece(s) of code you have not reviewed, and there is no terminal to ask on",
        "Read them with `--dry-run` (add `--json` for the full text), then pass `--yes` to accept them.",
        []
    ),
    def!(
        "review-declined",
        "the code from {source} was not approved; nothing was changed",
        "Run the command again to review it, or set `scripts = \"deny\"` on the upstream to drop its scripts and hooks.",
        []
    ),
    def!(
        "review-plugin-unreadable",
        "could not read the plugin manifest of `{package}` ({provider}): {detail}",
        "The commands its install runs are not in the review. Check the network, or review the plugin by hand before confirming.",
        []
    ),
    def!(
        "bad-root-range",
        "`{value}` does not name two roots",
        "Write it as `<a>..<b>`, for example `dots diff main..try-zellij`.",
        []
    ),
    def!(
        "commit-failed",
        "could not commit: {detail}",
        "The files were changed but not committed. Commit them yourself, or fix the git problem and re-run with `--commit`.",
        []
    ),
    def!(
        "native-pin-failed",
        "`{provider}` could not {action} `{package}`: {detail}",
        "The version is set in the package file; apply the provider's own pin by hand if you need it.",
        ["file"]
    ),
    def!(
        "pin-unsupported",
        "`{package}` cannot be pinned: {detail}",
        "Pin a package that has a version to hold, or edit `version` in its package file.",
        ["file"]
    ),
    def!(
        "patch-does-not-apply",
        "patch layer `{patch}` for `{dst}` no longer applies: hunk {hunk} (line {line}): {detail}",
        "Fix the hunk by hand, or delete `{patch}`, apply, repeat your edit and run `dots adopt {dst} --as-patch`.",
        ["file"]
    ),
    def!(
        "method-unsupported",
        "`{method}` is not supported by `{provider}` on this platform",
        "Use a different install method, or another provider.",
        ["file"]
    ),
    def!(
        "file-unreadable",
        "cannot read {file}: {detail}",
        "Check that the file exists and is readable.",
        ["file"]
    ),
    def!(
        "schema-syntax",
        "{file}:{line} is not valid TOML: {detail}",
        "Fix the syntax error at the reported position.",
        ["file", "line"]
    ),
    def!(
        "schema-wrong-type",
        "`{key}` in {file}:{line} must be {expected}, found {found}",
        "Change the value to {expected}.",
        ["file", "line"]
    ),
    def!(
        "schema-missing-key",
        "{file} is missing the required key `{key}`",
        "Add `{key}` to {file}.",
        ["file"]
    ),
    def!(
        "schema-invalid-value",
        "invalid value for `{key}` in {file}:{line}: {detail}",
        "{hint}",
        ["file", "line"]
    ),
    def!(
        "escape-hatch-path",
        "path `{path}` in {file}:{line} uses the `//` repo-root escape hatch",
        "Move the file into the package directory; a package with a `//` path cannot be copied with `dots add --copy`.",
        ["file", "line"]
    ),
    def!(
        "target-not-active",
        "`{name}` is {detail}, so there is nothing to do for it",
        "{hint}",
        []
    ),
    def!(
        "facts-override-ignored",
        "`[facts] {key}` in machine.toml is ignored: {detail}",
        "Only `sudo`, `gui` and `wsl` can be overridden (true or false); `os`, `distro` and `arch` are always detected.",
        []
    ),
    def!(
        "manual-invalid",
        "{file}: {detail}",
        "Fix the front matter (`id`, `title`, `when`, `after`, `check`, `shell`, `requires`, `revision`, `interactive`).",
        ["file", "line"]
    ),
    def!(
        "manual-unknown",
        "no manual action `{id}`",
        "Run `dots todo` to see the ids; they look like `<package>/<id>`.",
        []
    ),
    def!(
        "manual-duplicate-id",
        "two manual actions of one package share the id `{id}` (the other is {other})",
        "Give each file under manual/ its own `id`.",
        ["file"]
    ),
    def!(
        "duplicate-name",
        "the {kind} `{name}` is defined twice: {left} and {right}",
        "A name is the only identity, whatever folder the file sits in. Rename or delete one of them.",
        ["file"]
    ),
    def!(
        "package-missing-manifest",
        "{file} has no package.toml; the directory is skipped",
        "Add a package.toml (`schema = 1` and `name`), or delete the directory.",
        ["file"]
    ),
    def!(
        "machine-profile-missing",
        "machine profile `{profile}` not found at {file}",
        "Create the profile, or fix `profile` in machine.toml.",
        ["file"]
    ),
    def!(
        "unknown-fact",
        "unknown fact `{key}` in condition",
        "Run `dots facts` to see the available facts.{suggestion}",
        ["file", "line"]
    ),
    def!(
        "condition-syntax",
        "{detail}",
        "Conditions use cfg() syntax, e.g. `all(os = \"linux\", not(tag = \"remote\"))`.",
        ["file", "line"]
    ),
    def!(
        "condition-type",
        "{detail}",
        "Compare facts to quoted values; only boolean keys can stand alone.",
        ["file", "line"]
    ),
    def!(
        "unknown-package",
        "unknown package `{name}`",
        "Check the spelling, or add it under packages/.{suggestion}",
        ["file"]
    ),
    def!(
        "unknown-bundle",
        "unknown bundle `{name}`",
        "Check the spelling, or add it under bundles/.{suggestion}",
        ["file"]
    ),
    def!(
        "package-conflict",
        "`{left}` conflicts with `{right}`, but both are selected",
        "Remove one of them from your bundles, or add it to `exclude` in machine.toml.",
        ["left", "right"]
    ),
    def!(
        "excluded-dependency",
        "`{package}` is excluded on this machine but `{required_by}` requires it",
        "Remove `{package}` from `exclude` in machine.toml, or exclude `{required_by}` too.",
        ["file"]
    ),
    def!(
        "script-no-check",
        "the script provider of `{package}` has no `check`",
        "Add a `check` command to [providers.script] in {file} so dots can tell whether the package is installed.",
        ["file"]
    ),
    def!(
        "skill-conflict",
        "skill `{skill}` for {agent} is placed by {owners}",
        "Two declarations cannot place one skill directory: drop one, or give it another `name`. Neither copy is placed until then.",
        []
    ),
    def!(
        "skill-not-accepted",
        "skill `{item}` is not accepted: {detail}",
        "{next}",
        []
    ),
    def!(
        "skill-held",
        "`{item}` is held back: {why}",
        "The rest of its package is installed. Read the skill with `{accept} --dry-run`, then accept it with `{accept}`.",
        []
    ),
    def!(
        "skill-unknown",
        "`{item}` is not a held skill ({known})",
        "Name a package (`app`), a skill (`app/fork-msg`), either with `<alias>:` in front, or an item as `dots status` shows it.",
        []
    ),
    def!(
        "agent-skill-with-provider",
        "`{package}` declares `[providers.agent-skill]` next to `[providers.{other}]`",
        "Declare the skill as a `[[skills]]` entry in {file}: `agent-skill` is for packages that only ship a skill, and is never chosen over a real installer.",
        ["file"]
    ),
    def!(
        "requires-sudo-redundant",
        "`{package}` sets `requires_sudo` on its `{provider}` provider, which already needs root",
        "Remove `requires_sudo` from {file}: a `{provider}` install is always a sudo step.",
        ["file"]
    ),
    def!(
        "script-unpinned-fetch",
        "a script of `{package}` pipes a download into a shell: `{snippet}`",
        "Declare `fetch = { url, sha256 }` in [providers.script] in {file} and run it with `install = \"sh {fetched}\"` so the installer is pinned.",
        ["file"]
    ),
    def!(
        "merge-type-mismatch",
        "`{path}` is {left_type} in {left} but {right_type} in {right}",
        "Make both layers use the same type, or delete the key in the later layer with \"__dots_delete__\".",
        ["left", "right"]
    ),
    def!(
        "layer-parse-error",
        "{file}:{line} is not valid {format}: {detail}",
        "Fix the syntax error at the reported position.",
        ["file", "line"]
    ),
    def!(
        "file-source-missing",
        "source `{src}` of a [[files]] entry in {file} {detail}",
        "Create the source file, or fix `src` (paths are relative to the package directory; `//` starts at the repo root). A submodule needs `git submodule update --init`.",
        ["file"]
    ),
    def!(
        "set-path-not-table",
        "`{path}` crosses `{at}`, which is {found}, not a table",
        "Fix the key path in `[[files.set]]`, or change the value it crosses.",
        ["file"]
    ),
    def!(
        "directive-error",
        "{file}:{line}: {detail}",
        "Fix the directive at the reported position; directives are `dots:if`, `dots:elif`, `dots:else`, `dots:end`, `dots:if!`, `dots:include` and `@dots(expr)@`.",
        ["file", "line"]
    ),
    def!(
        "fragment-collision",
        "fragments from `{left}` and `{right}` both set `{key}` at priority {priority} in {dst}",
        "Give one of the fragments a different `priority`, or drop the key from one of them.",
        ["left", "right"]
    ),
    def!(
        "include-unsupported",
        "no native include mechanism is known for `{dst}`",
        "Drop `kind = \"include\"` to concatenate the layers, or set `format` to one that has includes.",
        []
    ),
    def!(
        "write-failed",
        "cannot write {path}: {detail}",
        "Check permissions and free space. The previous content is untouched.",
        []
    ),
    def!(
        "parent-symlink",
        "not writing {path}: its parent {link} is a symlink dots does not own (to {target})",
        "Writing would change files inside the link target. Replace the link with a real directory (move what it holds there), or remove it, then run `dots apply` again.",
        []
    ),
    def!(
        "backup-not-found",
        "no backup exists for run `{run_id}`",
        "Backups are kept under the state directory in backup/<run-id>/; check the run id.",
        []
    ),
    def!(
        "restore-skipped",
        "`{path}` was changed after dots wrote it, so it was left as is",
        "Move or delete it, then run `dots restore {run_id}` again.",
        []
    ),
    def!(
        "setting-failed",
        "cannot change {setting}: {detail}",
        "Run the command shown in `dots plan` by hand to see why. Nothing else of this run was undone.",
        []
    ),
    def!(
        "restart-failed",
        "could not restart {app}: {detail}",
        "Quit and reopen {app} yourself; the setting is already written.",
        []
    ),
    def!(
        "service-failed",
        "cannot {action} the service `{service}`: {detail}",
        "Run `dots status` for its state, and the manager's own logs (`journalctl --user -u <unit>`, `brew services info`) for why.",
        []
    ),
    def!(
        "hook-failed",
        "the {event} hook of `{package}` failed: {detail} (log: {log})",
        "Fix the command in the package's `[hooks]` and run `dots apply {package}` again; a failed hook runs again until it passes.",
        []
    ),
    def!(
        "service-name-invalid",
        "the service name `{name}` of package `{package}` is not allowed",
        "A service name, and the unit or label it uses, may only contain letters, digits, `.`, `_`, `@` and `-`, and cannot start with `-`. It ends up in commands, so nothing else is accepted.",
        []
    ),
    def!(
        "not-initialized",
        "no dots repo at {root}",
        "Run `dots init` to set this machine up, or `dots init --from <source>` to clone your repo.",
        []
    ),
    def!(
        "init-machine-exists",
        "a machine config already exists at {path}",
        "`dots init` never overwrites it. Edit it, or move it aside and run `dots init` again.",
        []
    ),
    def!(
        "init-root-exists",
        "{path} already exists and is not empty",
        "Pick another location with `--root <path>`, or run `dots init` without `--from` to use the repo already there.",
        []
    ),
    def!(
        "clone-failed",
        "cannot clone {source}: {detail}",
        "Check the source, your network and your credentials, then run `dots init --from {source}` again.",
        []
    ),
    def!(
        "init-answers-needed",
        "no answer for required setting(s): {settings}",
        "Run `dots init` in a terminal to be asked, or add the values under `[settings.<pkg>]` in the repo's dots.toml, then run `dots init` again (without `--from`).",
        []
    ),
    def!(
        "bin-not-found",
        "`{bin}` is not an executable on PATH",
        "Check the spelling, or run `dots bins` to list what is on PATH. If dots installed it, run `dots doctor` to check PATH order.",
        []
    ),
    def!(
        "latest-lookup-failed",
        "could not look up the latest versions from {provider}: {detail}",
        "Run `dots outdated --refresh` again later, or `dots doctor` to check the provider.",
        []
    ),
    def!(
        "address-invalid",
        "`{address}` is not a valid address: {detail}",
        "Addresses look like `pkg:<name>`, `pkg:<name>/file:<dst>` or `bundle:<name>`.",
        []
    ),
    def!(
        "address-not-found",
        "nothing exists at `{address}`",
        "Check the address with `dots status` or `dots override list`.{suggestion}",
        []
    ),
    def!(
        "redundant-override",
        "override `{address}` sets `{path}` to the value it already has",
        "Remove the key from {file}; it changes nothing.",
        ["file", "line"]
    ),
    def!(
        "edit-unknown-target",
        "nothing to edit at `{target}`",
        "Targets are a package, `<pkg>:<relpath>`, a bundle, an override address, a todo id or `machine`.{suggestion}",
        []
    ),
    def!(
        "edit-repo-broken",
        "the repo does not load, so `{target}` cannot be resolved",
        "{detail}. Package, bundle, package-file and machine targets still work; fix the repo first for override and todo targets.",
        []
    ),
    def!(
        "edit-ambiguous-target",
        "`{target}` matches more than one thing: {matches}",
        "Pick one with `--kind {choices}`.",
        []
    ),
    def!(
        "edit-outside-target",
        "`{target}` points outside its package",
        "Use a path inside the package directory, without `..` or links that leave it.",
        []
    ),
    def!(
        "edit-followed-item",
        "`{target}` comes from a followed upstream and cannot be edited here",
        "Run `dots edit {address}` instead; an override changes it without touching the upstream.",
        []
    ),
    def!(
        "edit-not-text",
        "{target} is not valid UTF-8 text",
        "`dots edit` handles text files only; edit this one with another tool.",
        []
    ),
    def!(
        "edit-too-large",
        "{target} is larger than 1 MiB",
        "`dots edit` handles files up to 1 MiB; edit this one with another tool.",
        []
    ),
    def!(
        "edit-conflict",
        "{target} changed on disk since it was read",
        "Nothing was written. Read it again (the current sha is in the data), then merge and retry.",
        []
    ),
    def!(
        "editor-failed",
        "the editor `{editor}` did not finish cleanly",
        "Set $EDITOR to a command that exits 0 once the file is saved.",
        []
    ),
    def!(
        "adopt-not-managed",
        "`{dst}` is not a file that dots manages",
        "Run `dots status --all` to list managed files, or pass the destination as it appears there.",
        []
    ),
    def!(
        "adopt-not-modified",
        "`{dst}` is `{state}`, not `modified`: there is nothing to adopt",
        "`dots adopt` takes a managed copy, render or inject file that was edited after apply. See `dots status`.",
        []
    ),
    def!(
        "adopt-unsupported",
        "cannot adopt `{dst}`: {detail}",
        "Edit the source in the repo directly, or pick another layer with `--layer`.",
        []
    ),
    def!(
        "adopt-base-unknown",
        "cannot adopt `{dst}`: the last rendered version is unavailable ({detail})",
        "Run `dots apply` (your version is backed up first), then make the edit in the repo.",
        []
    ),
    def!(
        "adopt-conflict",
        "your edit to `{dst}` conflicts with {file}: {detail}",
        "Nothing was written. Change {file} by hand, or adopt into another layer with `--layer` or `--machine`.",
        ["file"]
    ),
    def!(
        "adopt-ineffective",
        "adopting into {file} would not reproduce your version of `{dst}`: {detail}",
        "A later layer, a directive or a `[[files.set]]` overrides it. Nothing was written. Try `--machine` or a later `--layer`.",
        ["file"]
    ),
    def!(
        "adopt-unknown-layer",
        "`{layer}` is not a layer of `{dst}` (layers: {layers})",
        "Pass one of the listed layers, a platform name such as `macos`, or use `--machine`.",
        []
    ),
    def!(
        "bun-missing",
        "`dots web` needs Bun, and `bun` is not on PATH",
        "Install Bun 1.2 or newer from https://bun.sh, then run `dots web` again.",
        []
    ),
    def!(
        "bun-too-old",
        "`dots web` needs Bun {required} or newer, but found Bun {found}",
        "Upgrade Bun (`bun upgrade`, or see https://bun.sh), then run `dots web` again.",
        []
    ),
    def!(
        "web-not-built",
        "this dots binary was built without the web app",
        "Build dots with Bun installed (and without DOTS_WEB_SKIP) to include it, or install a release build.",
        []
    ),
    def!(
        "web-start-failed",
        "could not start the web server: {detail}",
        "Check that `bun` runs (`bun --version`) and that the data directory is writable.",
        []
    ),
    def!(
        "port-in-use",
        "port {port} is already in use",
        "Pick another port with `dots web --port <n>`, or omit `--port` to use a free one.",
        []
    ),
];

pub fn lookup(code: &str) -> Option<&'static ErrorDef> {
    REGISTRY.iter().find(|d| d.code == code)
}

/// Replace `{key}` with its value; unknown placeholders are left as written.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut s = template.to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// The contents of `docs/errors.md`, generated from the registry.
pub fn render_doc() -> String {
    let mut s = String::from(
        "# Error codes\n\n<!-- Generated from crates/dots-core/src/errors.rs. Do not edit; \
         regenerate with `cargo run -p dots-core --example gen-errors-doc`. -->\n\n\
         Every error dots reports carries one of these stable codes (`errors[].code` in `--json`).\n\
         `{name}` marks a value filled in at report time.\n",
    );
    for d in REGISTRY {
        s.push_str(&format!("\n## `{}`\n\n", d.code));
        s.push_str(&format!("- Message: {}\n", d.message));
        s.push_str(&format!("- Hint: {}\n", d.hint));
        if !d.provenance.is_empty() {
            let p: Vec<String> = d.provenance.iter().map(|x| format!("`{x}`")).collect();
            s.push_str(&format!("- Provenance: {}\n", p.join(", ")));
        }
    }
    s
}
