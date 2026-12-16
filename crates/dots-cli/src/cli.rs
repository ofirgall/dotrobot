//! Command tree and argument definitions. Signatures mirror the table in
//! `specs/cli-surface/spec.md` exactly (`override_usage` is that table's text).

use std::path::PathBuf;

use clap::{ArgAction, Args, CommandFactory, Parser, Subcommand, ValueEnum};
use dots_core::{ColorChoice, GlobalOptions};

#[derive(Parser, Debug)]
#[command(
    name = "dots",
    version,
    about = "Manage dotfiles, packages and machines from one repo.",
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Option<Cmd>,
}

#[derive(Args, Debug)]
pub struct Global {
    /// Write one JSON document to stdout
    #[arg(long, global = true)]
    json: bool,
    /// More detail (-v, -vv)
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,
    /// Errors only
    #[arg(short, long, global = true)]
    quiet: bool,
    /// When to use color
    #[arg(long, global = true, value_enum, value_name = "when")]
    color: Option<ColorArg>,
    /// Never prompt; a required confirmation fails instead
    #[arg(long, global = true)]
    no_input: bool,
    /// No network access
    #[arg(long, global = true)]
    offline: bool,
    /// Use an alternate machine.toml
    #[arg(long, global = true, value_name = "path")]
    machine_config: Option<PathBuf>,
    /// Redirect ~ and every dots directory under <dir>
    #[arg(long, global = true, value_name = "dir")]
    home: Option<PathBuf>,
}

impl Cmd {
    /// Whether this command was given `--events`.
    pub fn events(&self) -> bool {
        match self {
            Cmd::Apply { events, .. }
            | Cmd::Upgrade { events, .. }
            | Cmd::Restore { events, .. } => *events,
            Cmd::Todo {
                action: Some(TodoAction::Check { events }),
                ..
            } => *events,
            _ => false,
        }
    }
}

impl Global {
    pub fn to_options(&self) -> GlobalOptions {
        GlobalOptions {
            json: self.json,
            verbose: self.verbose.min(2),
            quiet: self.quiet,
            events: false,
            color: self.color.map(|c| match c {
                ColorArg::Auto => ColorChoice::Auto,
                ColorArg::Always => ColorChoice::Always,
                ColorArg::Never => ColorChoice::Never,
            }),
            no_input: self.no_input,
            offline: self.offline,
            machine_config: self.machine_config.clone(),
            home: self.home.clone(),
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum ColorArg {
    Auto,
    Always,
    Never,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Create a dots repo, or bootstrap from a source
    #[command(override_usage = "dots init [--from <source>] [--root <path>] [--defaults]")]
    Init {
        #[arg(long, value_name = "source")]
        from: Option<String>,
        #[arg(long, value_name = "path")]
        root: Option<PathBuf>,
        #[arg(long)]
        defaults: bool,
    },
    /// Make this machine match the repo
    #[command(
        override_usage = "dots apply [<pkg|bundle>...] [--files-only|--packages-only] [--with-sudo|--sudo-only] [--yes] [--dry-run] [--allow-downgrade] [--root <path>] [--home <dir>] [--events]"
    )]
    Apply {
        #[arg(value_name = "pkg|bundle")]
        targets: Vec<String>,
        #[arg(long, conflicts_with = "packages_only")]
        files_only: bool,
        #[arg(long)]
        packages_only: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        allow_downgrade: bool,
        #[arg(long, value_name = "path")]
        root: Option<PathBuf>,
        /// Also run the steps that need sudo, asking for the password once
        #[arg(long, conflicts_with = "sudo_only")]
        with_sudo: bool,
        /// Run only the steps that need sudo (and their hooks), asking for the password once
        #[arg(long)]
        sudo_only: bool,
        /// Write the run as newline-delimited JSON events (see `dots/events@1`)
        #[arg(long, conflicts_with = "json")]
        events: bool,
    },
    /// Show what apply would do
    #[command(
        override_usage = "dots plan [<pkg|bundle>...] [--files-only|--packages-only] [--check]"
    )]
    Plan {
        #[arg(value_name = "pkg|bundle")]
        targets: Vec<String>,
        #[arg(long, conflicts_with = "packages_only")]
        files_only: bool,
        #[arg(long)]
        packages_only: bool,
        #[arg(long)]
        check: bool,
    },
    /// Show what is healthy and what needs attention
    #[command(override_usage = "dots status [<pkg>] [--all] [--strict] [--refresh]")]
    Status {
        pkg: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        strict: bool,
        /// Ask providers again, ignoring the cache TTLs
        #[arg(long)]
        refresh: bool,
    },
    /// List packages with newer versions available
    #[command(override_usage = "dots outdated [<pkg>...] [--refresh]")]
    Outdated {
        pkgs: Vec<String>,
        #[arg(long)]
        refresh: bool,
    },
    /// Explain why a package is on this machine
    #[command(override_usage = "dots why <pkg>")]
    Why { pkg: String },
    /// Say which package provides an executable
    #[command(override_usage = "dots which <bin> [--refresh]")]
    Which {
        bin: String,
        /// Ask providers again, ignoring the cache TTLs
        #[arg(long)]
        refresh: bool,
    },
    /// List executables and who owns them
    #[command(
        override_usage = "dots bins [<pkg|provider>] [--managed|--unmanaged|--unknown|--shadowed] [--refresh]"
    )]
    Bins {
        #[arg(value_name = "pkg|provider")]
        target: Option<String>,
        #[arg(long, group = "bins_filter")]
        managed: bool,
        #[arg(long, group = "bins_filter")]
        unmanaged: bool,
        #[arg(long, group = "bins_filter")]
        unknown: bool,
        #[arg(long, group = "bins_filter")]
        shadowed: bool,
        /// Ask providers again, ignoring the cache TTLs
        #[arg(long)]
        refresh: bool,
    },
    /// Check the dots setup itself
    #[command(override_usage = "dots doctor [--refresh]")]
    Doctor {
        /// Ask providers again, ignoring the cache TTLs
        #[arg(long)]
        refresh: bool,
    },
    /// Show what dots detected about this machine
    #[command(override_usage = "dots facts")]
    Facts,
    /// Browse and act on everything in a full-screen view
    #[command(override_usage = "dots ui [--no-mouse]")]
    Ui {
        /// Leave the mouse to the terminal (text selection works without Shift)
        #[arg(long)]
        no_mouse: bool,
    },
    /// Browse and act on everything in a browser
    #[command(override_usage = "dots web [--port <n>] [--no-open]")]
    Web {
        /// Listen on this port (default: a free one)
        #[arg(long, value_name = "n")]
        port: Option<u16>,
        /// Print the address without opening a browser
        #[arg(long)]
        no_open: bool,
    },
    /// Upgrade packages
    #[command(
        override_usage = "dots upgrade [<pkg>...|--all] [--provider <id>] [--commit] [--with-sudo|--sudo-only] [--events]"
    )]
    Upgrade {
        #[arg(conflicts_with = "all")]
        pkgs: Vec<String>,
        #[arg(long)]
        all: bool,
        #[arg(long, value_name = "id")]
        provider: Option<String>,
        #[arg(long)]
        commit: bool,
        /// Also run the steps that need sudo, asking for the password once
        #[arg(long, conflicts_with = "sudo_only")]
        with_sudo: bool,
        /// Run only the steps that need sudo (and their hooks), asking for the password once
        #[arg(long)]
        sudo_only: bool,
        /// Write the run as newline-delimited JSON events (see `dots/events@1`)
        #[arg(long, conflicts_with = "json")]
        events: bool,
    },
    /// Pin a package to a version, or raise its min_rev
    #[command(
        override_usage = "dots pin <pkg> [<version>|<commit>] [--allow-downgrade] [--commit]\n       dots pin --from-build [<pkg>...] [--staged]"
    )]
    Pin {
        /// `<pkg> [<version>|<commit>]`, or with `--from-build` the packages to raise
        #[arg(
            required_unless_present = "from_build",
            value_name = "pkg | version|commit"
        )]
        args: Vec<String>,
        /// Raise min_rev of the `pin_on_commit` packages (or the named ones) to the built commit
        #[arg(long, conflicts_with_all = ["commit", "allow_downgrade"])]
        from_build: bool,
        /// With --from-build: write the change into the git index too (for a pre-commit hook)
        #[arg(long, requires = "from_build")]
        staged: bool,
        /// Let min_rev go down
        #[arg(long)]
        allow_downgrade: bool,
        #[arg(long)]
        commit: bool,
    },
    /// Remove a pin
    #[command(override_usage = "dots unpin <pkg> [--commit]")]
    Unpin {
        pkg: String,
        #[arg(long)]
        commit: bool,
    },
    /// Remove a package or an entry from the repo
    #[command(
        override_usage = "dots remove <pkg> [--commit]\n       dots remove bundle|pkg <item> [--commit]"
    )]
    Remove {
        #[arg(num_args = 1..=2, required = true, value_name = "pkg | bundle|pkg <item>")]
        target: Vec<String>,
        #[arg(long)]
        commit: bool,
    },
    /// Move a package to another provider
    #[command(override_usage = "dots migrate <pkg> --to <provider> [--from <provider>] [--yes]")]
    Migrate {
        pkg: String,
        #[arg(long, required = true, value_name = "provider")]
        to: String,
        /// Remove this provider's copy (also when the package no longer lists it)
        #[arg(long, value_name = "provider")]
        from: Option<String>,
        /// Do not ask before removing the `--from` copy
        #[arg(long)]
        yes: bool,
    },
    /// Add a bundle or package from a source
    #[command(
        override_usage = "dots add bundle|pkg <source>:<name> [--copy] [--as <name>] [--category <path>] [--no-deps] [--dry-run] [--yes] [--accept-skills] [--exclude <pkg>...] [--commit]\n       dots add bundle|pkg <name> [--copy] [--as <name>] [--category <path>] [--no-deps] [--dry-run] [--yes] [--exclude <pkg>...] [--commit]"
    )]
    Add {
        #[arg(num_args = 2, required = true, value_names = ["bundle|pkg", "source:name | name"])]
        target: Vec<String>,
        #[arg(long)]
        copy: bool,
        #[arg(long = "as", value_name = "name")]
        as_name: Option<String>,
        /// Folder under packages/ or bundles/ for a new copy (default: flat)
        #[arg(long, value_name = "path", value_parser = parse_category)]
        category: Option<String>,
        #[arg(long)]
        no_deps: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        yes: bool,
        /// Accept the agent skills shown (never answers any other question)
        #[arg(long)]
        accept_skills: bool,
        #[arg(long, num_args = 1.., value_name = "pkg")]
        exclude: Vec<String>,
        #[arg(long)]
        commit: bool,
    },
    /// Search a source for bundles and packages
    #[command(override_usage = "dots search <source> [<query>]")]
    Search {
        source: String,
        query: Option<String>,
    },
    /// List configured sources
    #[command(override_usage = "dots sources [--refresh]")]
    Sources {
        /// Fetch every source now instead of reading what was fetched last
        #[arg(long)]
        refresh: bool,
    },
    /// Update followed sources
    #[command(
        override_usage = "dots pull [<source|item>] [--dry-run] [--to <rev>] [--yes] [--accept-skills] [--commit]"
    )]
    Pull {
        #[arg(value_name = "source|item")]
        target: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, value_name = "rev")]
        to: Option<String>,
        /// Accept the code review and the confirmation
        #[arg(long)]
        yes: bool,
        /// Accept the agent skills shown (never answers any other question)
        #[arg(long)]
        accept_skills: bool,
        #[arg(long)]
        commit: bool,
    },
    /// Take ownership of a followed item
    #[command(override_usage = "dots eject <address> [--category <path>] [--dry-run] [--commit]")]
    Eject {
        address: String,
        /// Folder under packages/ or bundles/ for the new copy (default: flat)
        #[arg(long, value_name = "path", value_parser = parse_category)]
        category: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        commit: bool,
    },
    /// Follow the source again
    #[command(override_usage = "dots uneject <address> [--dry-run] [--commit]")]
    Uneject {
        address: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        commit: bool,
    },
    /// List and complete manual actions
    #[command(
        override_usage = "dots todo [--refresh] [show <id>|done <id> [--note <text>]|skip <id>|check [--events]]"
    )]
    Todo {
        /// Ask providers again, ignoring the cache TTLs (the list only)
        #[arg(long)]
        refresh: bool,
        #[command(subcommand)]
        action: Option<TodoAction>,
    },
    /// Bring a changed file back into the repo
    #[command(override_usage = "dots adopt <dst> [--layer <layer>] [--as-patch] [--machine]")]
    Adopt {
        dst: String,
        #[arg(long, value_name = "layer")]
        layer: Option<String>,
        #[arg(long)]
        as_patch: bool,
        #[arg(long)]
        machine: bool,
    },
    /// Try a package or branch in a scratch worktree
    #[command(override_usage = "dots try <name> [--from <ref>] [--accept-skills]")]
    Try {
        name: String,
        /// A git ref to branch the trial from, or a source (`owner/repo`, an alias, a path):
        /// then `<name>` is a package of that source, followed in the trial only
        #[arg(long, value_name = "ref|source")]
        from: Option<String>,
        /// Accept the code review of a package from a source
        #[arg(long)]
        yes: bool,
        /// Accept the agent skills of a package from a source (never answers any other question)
        #[arg(long)]
        accept_skills: bool,
        /// What to do with packages the old root installed and this one does not declare
        #[arg(long, value_name = "remove|keep|adopt")]
        packages: Option<String>,
    },
    /// Switch the active root
    #[command(override_usage = "dots use <name|path|->")]
    Use {
        #[arg(value_name = "name|path|-", allow_hyphen_values = true)]
        root: String,
        /// What to do with packages the old root installed and the new one does not declare
        #[arg(long, value_name = "remove|keep|adopt")]
        packages: Option<String>,
    },
    /// List known roots
    #[command(override_usage = "dots roots")]
    Roots,
    /// Compare two roots
    #[command(override_usage = "dots diff <a>..<b>")]
    Diff {
        #[arg(value_name = "a>..<b")]
        range: String,
    },
    /// Show the history of changes
    #[command(override_usage = "dots log [<pkg>] [--since <duration>] [--host <name>]")]
    Log {
        pkg: Option<String>,
        #[arg(long, value_name = "duration")]
        since: Option<String>,
        #[arg(long, value_name = "name")]
        host: Option<String>,
    },
    /// Recompute checksums and report drift
    #[command(override_usage = "dots verify [<item>]")]
    Verify { item: Option<String> },
    /// Poke links when their source changes
    #[command(override_usage = "dots watch [--list]")]
    Watch {
        /// Print the watch set and exit
        #[arg(long)]
        list: bool,
    },
    /// Put back files replaced by a run
    #[command(override_usage = "dots restore <run-id> [--events]")]
    Restore {
        run_id: String,
        /// Write the run as newline-delimited JSON events (see `dots/events@1`)
        #[arg(long, conflicts_with = "json")]
        events: bool,
    },
    /// Read and change package settings
    #[command(
        override_usage = "dots config list | get <pkg>.<key> | set <pkg>.<key> <value> [--repo [--commit]|--machine] | unset <pkg>.<key> | explain <pkg>.<key>"
    )]
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// List unanswered settings as structured questions
    #[command(override_usage = "dots questions")]
    Questions,
    /// Show a package, bundle or file
    #[command(override_usage = "dots show <address> [--effective]")]
    Show {
        address: String,
        #[arg(long)]
        effective: bool,
    },
    /// Manage overrides
    #[command(override_usage = "dots override list | edit <address> [--machine] | diff <address>")]
    Override {
        #[command(subcommand)]
        action: OverrideAction,
    },
    /// Edit a package, bundle, package file, override, manual action or the machine file
    #[command(
        override_usage = "dots edit <target> [--kind <kind>] [--machine] [--write --expect <sha|none>]"
    )]
    Edit {
        /// A package, `<pkg>:<relpath>`, a bundle, an override address, `<pkg>/<id>` or `machine`
        #[arg(value_name = "target", allow_hyphen_values = true)]
        target: String,
        /// Settle a target that could mean more than one thing
        #[arg(long, value_enum, value_name = "kind")]
        kind: Option<EditKind>,
        /// Use the machine scope for an override
        #[arg(long)]
        machine: bool,
        /// Replace the file with the content on stdin
        #[arg(long, requires = "expect")]
        write: bool,
        /// The sha the file had when read, or `none` if it must not exist yet
        #[arg(long, value_name = "sha|none", requires = "write")]
        expect: Option<String>,
    },
    /// Install the dots skill for coding agents
    #[command(
        override_usage = "dots skill install [<name>...] [--agent <id>...] | list | accept [<item>...] [--accept-skills] [--dry-run]"
    )]
    Skill {
        #[command(subcommand)]
        action: SkillAction,
    },
    /// Check the repo for mistakes
    #[command(override_usage = "dots lint")]
    Lint,
    /// Repair dots.lock
    #[command(override_usage = "dots lock --fix")]
    Lock {
        #[arg(long, required = true)]
        fix: bool,
    },
    /// Print a shell completion script
    #[command(override_usage = "dots completions <bash|zsh|fish|pwsh>")]
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
    /// Candidates for the shell completion scripts
    #[command(name = "__complete", hide = true)]
    Complete {
        #[arg(num_args = 0.., trailing_var_arg = true, allow_hyphen_values = true)]
        words: Vec<String>,
    },
}

/// `--category <path>`: one or more `/`-separated folder names, none empty, `.`, `..` or
/// starting with `.`, and not absolute.
fn parse_category(s: &str) -> Result<String, String> {
    let bad = |why: &str| format!("`{s}` is not a category path: {why}");
    if s.is_empty() {
        return Err(bad("it is empty"));
    }
    if s.starts_with('/') || s.contains('\\') {
        return Err(bad(
            "write folder names separated by `/`, without a leading `/`",
        ));
    }
    for seg in s.split('/') {
        if seg.is_empty() {
            return Err(bad("a folder name is empty"));
        }
        if seg.starts_with('.') {
            return Err(bad("a folder name may not be `.`, `..` or start with `.`"));
        }
    }
    Ok(s.to_string())
}

impl Cmd {
    /// The top-level command name, as in `dots/<name>@1`.
    pub fn name(&self) -> &'static str {
        match self {
            Cmd::Init { .. } => "init",
            Cmd::Apply { .. } => "apply",
            Cmd::Plan { .. } => "plan",
            Cmd::Status { .. } => "status",
            Cmd::Outdated { .. } => "outdated",
            Cmd::Why { .. } => "why",
            Cmd::Which { .. } => "which",
            Cmd::Bins { .. } => "bins",
            Cmd::Doctor { .. } => "doctor",
            Cmd::Facts => "facts",
            Cmd::Ui { .. } => "ui",
            Cmd::Web { .. } => "web",
            Cmd::Upgrade { .. } => "upgrade",
            Cmd::Pin { .. } => "pin",
            Cmd::Unpin { .. } => "unpin",
            Cmd::Remove { .. } => "remove",
            Cmd::Migrate { .. } => "migrate",
            Cmd::Add { .. } => "add",
            Cmd::Search { .. } => "search",
            Cmd::Sources { .. } => "sources",
            Cmd::Pull { .. } => "pull",
            Cmd::Eject { .. } => "eject",
            Cmd::Uneject { .. } => "uneject",
            Cmd::Todo { .. } => "todo",
            Cmd::Adopt { .. } => "adopt",
            Cmd::Try { .. } => "try",
            Cmd::Use { .. } => "use",
            Cmd::Roots => "roots",
            Cmd::Diff { .. } => "diff",
            Cmd::Log { .. } => "log",
            Cmd::Verify { .. } => "verify",
            Cmd::Watch { .. } => "watch",
            Cmd::Restore { .. } => "restore",
            Cmd::Config { .. } => "config",
            Cmd::Questions => "questions",
            Cmd::Show { .. } => "show",
            Cmd::Override { .. } => "override",
            Cmd::Edit { .. } => "edit",
            Cmd::Skill { .. } => "skill",
            Cmd::Lint => "lint",
            Cmd::Lock { .. } => "lock",
            Cmd::Completions { .. } => "completions",
            Cmd::Complete { .. } => "__complete",
        }
    }
}

/// Command groups for `dots --help`, by purpose.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "Set up and change this machine",
        &[
            "init", "apply", "plan", "upgrade", "pin", "unpin", "remove", "migrate",
        ],
    ),
    (
        "Inspect",
        &[
            "status", "outdated", "why", "which", "bins", "doctor", "facts", "show", "log",
            "verify", "diff", "ui", "web",
        ],
    ),
    (
        "Share and reuse",
        &["add", "search", "sources", "pull", "eject", "uneject"],
    ),
    (
        "Files and settings",
        &[
            "adopt",
            "watch",
            "restore",
            "config",
            "questions",
            "override",
            "edit",
            "lint",
            "lock",
        ],
    ),
    ("Tasks and roots", &["todo", "try", "use", "roots"]),
    ("Other", &["skill", "completions"]),
];

/// The clap command, with subcommands listed by group in `--help`.
pub fn command() -> clap::Command {
    let mut cmd = Cli::command().color(clap::ColorChoice::Never);
    let mut listing = String::new();
    for (title, names) in GROUPS {
        listing.push_str(&format!("{title}:\n"));
        for name in *names {
            let about = cmd
                .find_subcommand(name)
                .and_then(|s| s.get_about())
                .map(|a| a.to_string())
                .unwrap_or_default();
            listing.push_str(&format!("  {name:<12} {about}\n"));
        }
        listing.push('\n');
    }
    let names: Vec<String> = cmd
        .get_subcommands()
        .map(|s| s.get_name().to_string())
        .collect();
    for n in names {
        cmd = cmd.mut_subcommand(n, |s| s.hide(true));
    }
    cmd.help_template(format!(
        "{{about}}\n\nUsage: {{usage}}\n\n{listing}{{all-args}}\n\nRun `dots <command> --help` for a command's arguments."
    ))
    .override_usage("dots [OPTIONS] [COMMAND]")
}

#[derive(Subcommand, Debug)]
pub enum TodoAction {
    /// Show one manual action
    Show { id: String },
    /// Mark a manual action done
    Done {
        id: String,
        #[arg(long, value_name = "text")]
        note: Option<String>,
    },
    /// Skip a manual action
    Skip { id: String },
    /// Make a done, skipped or closed manual action pending again
    Reopen { id: String },
    /// Re-run the automatic checks
    Check {
        /// Write the checks as newline-delimited JSON events (see `dots/events@1`)
        #[arg(long, conflicts_with = "json")]
        events: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// List all settings
    List,
    /// Print one setting
    Get {
        #[arg(value_name = "pkg>.<key")]
        key: String,
    },
    /// Set a setting
    Set {
        #[arg(value_name = "pkg>.<key")]
        key: String,
        value: String,
        #[arg(long, conflicts_with = "machine")]
        repo: bool,
        #[arg(long, requires = "repo")]
        commit: bool,
        #[arg(long)]
        machine: bool,
    },
    /// Remove a setting value
    Unset {
        #[arg(value_name = "pkg>.<key")]
        key: String,
    },
    /// Explain where a setting's value comes from
    Explain {
        #[arg(value_name = "pkg>.<key")]
        key: String,
    },
}

/// What kind of thing `dots edit <target>` resolves to.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Package,
    File,
    Bundle,
    Override,
    Todo,
    Machine,
}

#[derive(Subcommand, Debug)]
pub enum OverrideAction {
    /// List overrides
    List,
    /// Edit an override
    Edit {
        address: String,
        #[arg(long)]
        machine: bool,
    },
    /// Show an override's effect
    Diff { address: String },
}

#[derive(Subcommand, Debug)]
pub enum SkillAction {
    /// Install bundled skills (all of them without a name) for coding agents
    Install {
        /// Bundled skills to install (default: all; see `dots skill list`)
        #[arg(value_name = "name")]
        names: Vec<String>,
        /// Agents to install for (default: every agent found on this machine)
        #[arg(long, num_args = 1.., value_name = "id")]
        agent: Vec<String>,
    },
    /// List bundled skills and where they are installed
    List,
    /// Accept held skills from followed sources (writes dots.lock, places nothing)
    Accept {
        /// A package, `<package>/<skill>`, optionally with `<alias>:` in front, or an item as
        /// `dots status` prints it (default: every held skill)
        #[arg(value_name = "item")]
        items: Vec<String>,
        /// Accept the skills shown without asking (never answers any other question)
        #[arg(long)]
        accept_skills: bool,
        #[arg(long)]
        dry_run: bool,
        /// Does nothing: `--yes` never accepts a skill
        #[arg(long, hide = true)]
        yes: bool,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Pwsh,
}
