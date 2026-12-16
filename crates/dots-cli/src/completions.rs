//! Shell completions: `dots completions <shell>` prints a thin script, and the script asks the
//! hidden `dots __complete -- <words>` for candidates. The candidates are computed here from
//! the clap command tree (subcommands, flags, enum values) and from the current repo (packages,
//! bundles, addresses, todo ids, setting keys, profiles, worktrees).
//!
//! Completion must never get in the way of typing: any failure (no repo, a broken manifest, a
//! missing git) yields no candidates and exit 0.

use std::io::Write;
use std::path::PathBuf;

use clap::{Arg, Command};
use dots_core::{Dirs, ExitCode, Report};

use crate::app::Context;
use crate::cli::Shell;

const BASH: &str = include_str!("completions/dots.bash");
const ZSH: &str = include_str!("completions/dots.zsh");
const FISH: &str = include_str!("completions/dots.fish");
const PWSH: &str = include_str!("completions/dots.ps1");

/// The first output line that tells the shell to complete file names itself.
pub const FILES: &str = ":files";

pub fn script(shell: Shell) -> &'static str {
    match shell {
        Shell::Bash => BASH,
        Shell::Zsh => ZSH,
        Shell::Fish => FISH,
        Shell::Pwsh => PWSH,
    }
}

/// `dots completions <shell>`: the script goes to stdout as is (it is code, not a report).
pub fn run(ctx: &Context, shell: Shell) -> Report {
    let text = script(shell);
    if ctx.opts.json {
        return Report::ok("completions", serde_json::json!({ "script": text }));
    }
    let _ = std::io::stdout().write_all(text.as_bytes());
    Report::ok("completions", serde_json::Value::Null)
}

/// `dots __complete -- <words>`: print candidates for the last word. Always exits 0.
pub fn run_hidden(words: &[String]) -> i32 {
    let flag_value = |name: &str| {
        let eq = format!("{name}=");
        words.iter().enumerate().find_map(|(i, w)| {
            if let Some(v) = w.strip_prefix(&eq) {
                Some(v.to_string())
            } else if w == name {
                words.get(i + 1).cloned()
            } else {
                None
            }
        })
    };
    let opts = dots_core::GlobalOptions {
        home: flag_value("--home").map(PathBuf::from),
        machine_config: flag_value("--machine-config").map(PathBuf::from),
        ..Default::default()
    };
    let dirs = Dirs::resolve(opts.home.as_deref(), &dots_core::ProcessEnv);
    // Completion never fails: offer what the repo has, whatever dots it asks for.
    let ctx = Context {
        opts,
        dirs,
        any_dots_version: true,
    };
    let vals = Values::for_context(&ctx);
    let mut root = crate::cli::command();
    root.build();
    // PowerShell cannot pass an empty argument to a native command, so it sends `""`.
    let words: Vec<String> = words
        .iter()
        .map(|w| {
            if w == "\"\"" {
                String::new()
            } else {
                w.clone()
            }
        })
        .collect();
    let out = candidates(&root, &words, &vals);
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::Success.code()
}

/// Where dynamic values come from: the active repo root, when there is one.
pub struct Values {
    root: Option<PathBuf>,
    main: PathBuf,
    dirs: Option<Dirs>,
}

impl Values {
    /// The root the way `load_machine` picks it, without detecting facts or loading anything.
    pub fn for_context(ctx: &Context) -> Values {
        let main = crate::context::main_root(ctx);
        let root = match std::env::var("DOTS_ROOT").ok().filter(|v| !v.is_empty()) {
            Some(r) => match r.strip_prefix("~/") {
                Some(rest) => ctx.dirs.home.join(rest),
                None => PathBuf::from(r),
            },
            None => {
                let state = dots_engine::State::load(&ctx.dirs.state_json()).0;
                match crate::roots::selected(&ctx.dirs, &state, &main) {
                    crate::roots::Selected::Use(p) => p,
                    _ => main.clone(),
                }
            }
        };
        Values {
            root: root.join("dots.toml").is_file().then_some(root),
            main,
            dirs: Some(ctx.dirs.clone()),
        }
    }

    /// Values from a fixed repo root (tests).
    #[cfg(test)]
    pub fn for_root(root: &std::path::Path) -> Values {
        Values {
            root: Some(root.to_path_buf()),
            main: root.to_path_buf(),
            dirs: None,
        }
    }

    fn entries(&self, sub: &str) -> Vec<PathBuf> {
        let Some(root) = &self.root else {
            return vec![];
        };
        let Ok(rd) = std::fs::read_dir(root.join(sub)) else {
            return vec![];
        };
        let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        v.sort();
        v
    }

    fn packages(&self) -> Vec<String> {
        // The tree walk reads no manifest, so a broken package still completes; categories are
        // walked, and only the bare name is offered.
        match &self.root {
            Some(root) => dots_model::index_tree(root).0.into_keys().collect(),
            None => vec![],
        }
    }

    fn stems(&self, sub: &str) -> Vec<String> {
        self.entries(sub)
            .into_iter()
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
            .filter_map(|p| p.file_stem()?.to_str().map(String::from))
            .collect()
    }

    fn bundles(&self) -> Vec<String> {
        match &self.root {
            Some(root) => dots_model::index_tree(root).1.into_keys().collect(),
            None => vec![],
        }
    }

    /// `machines/<name>.toml`: the host profiles.
    fn profiles(&self) -> Vec<String> {
        self.stems("machines")
    }

    fn repo(&self) -> Option<dots_model::Repo> {
        dots_model::Repo::load(self.root.as_deref()?)
            .ok()
            .map(|l| l.value)
    }

    fn todos(&self) -> Vec<String> {
        let Some(repo) = self.repo() else {
            return vec![];
        };
        repo.packages
            .values()
            .flat_map(|p| p.manual.iter().map(|a| a.full_id()))
            .collect()
    }

    fn settings(&self) -> Vec<String> {
        let Some(repo) = self.repo() else {
            return vec![];
        };
        repo.packages
            .iter()
            .flat_map(|(n, p)| p.settings.keys().map(move |k| format!("{n}.{k}")))
            .collect()
    }

    fn worktrees(&self) -> Vec<String> {
        let (Some(_), Some(dirs)) = (&self.root, &self.dirs) else {
            return vec![];
        };
        let state = dots_engine::State::load(&dirs.state_json()).0;
        crate::roots::known(&state, &self.main)
            .into_iter()
            .map(|k| k.name)
            .collect()
    }
}

#[derive(Debug, PartialEq)]
enum Kind {
    None,
    Files,
    Packages,
    PackagesAndBundles,
    Bundles,
    Addresses,
    /// `edit`: packages, bundles, todo ids, `machine` and override addresses.
    EditTargets,
    Todos,
    Settings,
    Worktrees,
    /// `<a>..<b>`: complete whichever side the cursor is on.
    Range,
    Hosts,
    /// `remove`'s first word: a package, or `bundle`/`pkg`.
    RemoveFirst,
    Words(&'static [&'static str]),
}

/// What a positional argument takes, by command path and position.
fn positional_kind(path: &str, idx: usize, prior: &[String]) -> Kind {
    match (path, idx) {
        ("apply" | "plan", _) => Kind::PackagesAndBundles,
        ("status" | "why" | "unpin" | "verify" | "pin" | "migrate" | "log" | "bins", 0) => {
            Kind::Packages
        }
        ("outdated" | "upgrade", _) => Kind::Packages,
        // A package is one of the forms of a skill item (`app`, `app/fork-msg`).
        ("skill accept", _) => Kind::Packages,
        ("remove", 0) => Kind::RemoveFirst,
        ("remove", 1) => match prior.first().map(String::as_str) {
            Some("bundle") => Kind::Bundles,
            Some("pkg") => Kind::Packages,
            _ => Kind::None,
        },
        ("add", 0) => Kind::Words(&["bundle", "pkg"]),
        ("show" | "eject" | "uneject" | "override edit" | "override diff", 0) => Kind::Addresses,
        ("edit", 0) => Kind::EditTargets,
        ("config get" | "config unset" | "config explain" | "config set", 0) => Kind::Settings,
        ("todo show" | "todo done" | "todo skip" | "todo reopen", 0) => Kind::Todos,
        ("use", 0) => Kind::Worktrees,
        ("diff", 0) => Kind::Range,
        ("adopt", 0) | ("import dotbot" | "import scan", _) => Kind::Files,
        _ => Kind::None,
    }
}

fn flag_kind(long: &str) -> Kind {
    match long {
        "host" => Kind::Hosts,
        "exclude" => Kind::Packages,
        "root" | "home" | "machine-config" => Kind::Files,
        _ => Kind::None,
    }
}

fn takes_value(a: &Arg) -> bool {
    a.get_action().takes_values()
}

fn possible(a: &Arg) -> Vec<String> {
    a.get_possible_values()
        .iter()
        .filter(|v| !v.is_hide_set())
        .map(|v| v.get_name().to_string())
        .collect()
}

/// Candidates for the last of `words` (the word under the cursor, possibly empty). `root` must
/// be `build()` so global flags are present on every subcommand.
pub fn candidates(root: &Command, words: &[String], vals: &Values) -> Vec<String> {
    let Some((cur, prior)) = words.split_last() else {
        return vec![];
    };
    let mut cmd = root;
    let mut path: Vec<&str> = vec![];
    let mut positionals: Vec<String> = vec![];
    let mut pending: Option<&Arg> = None;
    let mut only_positionals = false;
    for w in prior {
        if pending.take().is_some() {
            continue;
        }
        if !only_positionals && w == "--" {
            only_positionals = true;
            continue;
        }
        if !only_positionals && w.len() > 1 && w.starts_with('-') {
            if let Some(long) = w.strip_prefix("--") {
                if !long.contains('=') {
                    pending = cmd
                        .get_arguments()
                        .find(|a| a.get_long() == Some(long))
                        .filter(|a| takes_value(a));
                }
            } else if let Some(c) = w.chars().last() {
                pending = cmd
                    .get_arguments()
                    .find(|a| a.get_short() == Some(c))
                    .filter(|a| takes_value(a));
            }
            continue;
        }
        if positionals.is_empty()
            && let Some(sub) = cmd.find_subcommand(w)
        {
            cmd = sub;
            path.push(sub.get_name());
            continue;
        }
        positionals.push(w.clone());
    }
    let cmd_path = path.join(" ");

    let kind = if let Some(a) = pending {
        let p = possible(a);
        if p.is_empty() {
            flag_kind(a.get_long().unwrap_or(""))
        } else {
            return filter(p, cur);
        }
    } else if cur.starts_with('-') && !only_positionals {
        let flags = cmd
            .get_arguments()
            .filter(|a| !a.is_hide_set())
            .filter_map(|a| a.get_long().map(|l| format!("--{l}")))
            .collect();
        return filter(flags, cur);
    } else if cmd.has_subcommands() && positionals.is_empty() {
        let subs = cmd
            .get_subcommands()
            .map(|s| s.get_name())
            .filter(|n| *n != "__complete")
            .map(String::from)
            .collect();
        return filter(subs, cur);
    } else {
        // Possible values of the positional itself (`completions <shell>`).
        let mut pos: Vec<&Arg> = cmd.get_positionals().collect();
        pos.sort_by_key(|a| a.get_index());
        let slot = pos.get(positionals.len()).or(pos
            .last()
            .filter(|a| a.get_num_args().is_some_and(|r| r.max_values() > 1)));
        match slot.map(|a| possible(a)).filter(|p| !p.is_empty()) {
            Some(p) => return filter(p, cur),
            None => positional_kind(&cmd_path, positionals.len(), &positionals),
        }
    };
    values(kind, vals, cur)
}

fn values(kind: Kind, vals: &Values, cur: &str) -> Vec<String> {
    let list = match kind {
        Kind::None => vec![],
        Kind::Files => return vec![FILES.to_string()],
        Kind::Packages => vals.packages(),
        Kind::Bundles => vals.bundles(),
        Kind::PackagesAndBundles => {
            let mut v = vals.packages();
            v.extend(vals.bundles());
            v
        }
        Kind::Addresses => {
            let mut v: Vec<String> = vals.packages().iter().map(|p| format!("pkg:{p}")).collect();
            v.extend(vals.bundles().iter().map(|b| format!("bundle:{b}")));
            v.extend(
                ["tags", "paths", "platforms", "env"]
                    .iter()
                    .map(|r| format!("repo:{r}")),
            );
            v
        }
        Kind::EditTargets => {
            let mut v = vals.packages();
            v.extend(vals.bundles());
            v.extend(vals.todos());
            v.push("machine".into());
            v.extend(vals.packages().iter().map(|p| format!("pkg:{p}")));
            v.extend(vals.bundles().iter().map(|b| format!("bundle:{b}")));
            v
        }
        Kind::Todos => vals.todos(),
        Kind::Settings => vals.settings(),
        Kind::Worktrees => {
            let mut v = vals.worktrees();
            if !v.is_empty() {
                v.push("-".into());
            }
            v
        }
        Kind::Range => {
            let names = vals.worktrees();
            return match cur.find("..") {
                Some(i) => {
                    let (a, b) = (&cur[..i + 2], &cur[i + 2..]);
                    filter(names, b)
                        .into_iter()
                        .map(|n| format!("{a}{n}"))
                        .collect()
                }
                None => filter(names, cur),
            };
        }
        Kind::Hosts => vals.profiles(),
        Kind::RemoveFirst => {
            let mut v = vals.packages();
            v.extend(["bundle", "pkg"].map(String::from));
            v
        }
        Kind::Words(w) => w.iter().map(|s| s.to_string()).collect(),
    };
    filter(list, cur)
}

fn filter(mut list: Vec<String>, cur: &str) -> Vec<String> {
    list.retain(|c| c.starts_with(cur));
    list.dedup();
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::write(r.join("dots.toml"), "").unwrap();
        for p in ["ghostty", "git", "fd"] {
            std::fs::create_dir_all(r.join("packages").join(p)).unwrap();
            std::fs::write(r.join("packages").join(p).join("package.toml"), "").unwrap();
        }
        std::fs::create_dir_all(r.join("packages/placeholder")).unwrap();
        std::fs::create_dir_all(r.join("bundles")).unwrap();
        std::fs::write(r.join("bundles/terminal.toml"), "").unwrap();
        std::fs::create_dir_all(r.join("machines")).unwrap();
        std::fs::write(r.join("machines/laptop.toml"), "").unwrap();
        d
    }

    fn complete(vals: &Values, words: &[&str]) -> Vec<String> {
        let mut root = crate::cli::command();
        root.build();
        let words: Vec<String> = words.iter().map(|s| s.to_string()).collect();
        candidates(&root, &words, vals)
    }

    #[test]
    fn package_names_for_why() {
        let d = repo();
        let v = Values::for_root(d.path());
        assert_eq!(complete(&v, &["why", "g"]), ["ghostty", "git"]);
        assert_eq!(complete(&v, &["why", "gh"]), ["ghostty"]);
        assert_eq!(complete(&v, &["why", ""]), ["fd", "ghostty", "git"]);
    }

    #[test]
    fn nested_packages_and_bundles_complete_by_bare_name() {
        let d = repo();
        let r = d.path();
        for p in ["dev/rust/nextest", "mac/aerospace"] {
            std::fs::create_dir_all(r.join("packages").join(p)).unwrap();
            std::fs::write(r.join("packages").join(p).join("package.toml"), "").unwrap();
        }
        std::fs::create_dir_all(r.join("bundles/desktop")).unwrap();
        std::fs::write(r.join("bundles/desktop/mac.toml"), "").unwrap();
        let v = Values::for_root(r);
        assert_eq!(complete(&v, &["why", "ae"]), ["aerospace"]);
        assert_eq!(complete(&v, &["why", "ne"]), ["nextest"]);
        assert!(!complete(&v, &["why", ""]).iter().any(|c| c.contains('/')));
        assert_eq!(complete(&v, &["show", "bundle:m"]), ["bundle:mac"]);
        assert!(complete(&v, &["apply", ""]).contains(&"mac".to_string()));
    }

    #[test]
    fn bundles_hosts_and_addresses() {
        let d = repo();
        let v = Values::for_root(d.path());
        assert!(complete(&v, &["apply", "te"]).contains(&"terminal".to_string()));
        assert_eq!(complete(&v, &["log", "--host", ""]), ["laptop"]);
        assert_eq!(complete(&v, &["show", "pkg:gh"]), ["pkg:ghostty"]);
        assert_eq!(complete(&v, &["show", "bundle:"]), ["bundle:terminal"]);
        assert_eq!(complete(&v, &["remove", "bundle", ""]), ["terminal"]);
    }

    #[test]
    fn commands_flags_and_enums() {
        let d = repo();
        let v = Values::for_root(d.path());
        let subs = complete(&v, &["wh"]);
        assert_eq!(subs, ["why", "which"]);
        assert!(!complete(&v, &[""]).contains(&"__complete".to_string()));
        assert!(complete(&v, &["apply", "--dry"]).contains(&"--dry-run".to_string()));
        for cmd in [
            &["apply"][..],
            &["upgrade"],
            &["restore", "r-1"],
            &["todo", "check"],
        ] {
            let mut w = cmd.to_vec();
            w.push("--ev");
            assert!(
                complete(&v, &w).contains(&"--events".to_string()),
                "{cmd:?} offers --events"
            );
        }
        assert!(!complete(&v, &["status", "--ev"]).contains(&"--events".to_string()));
        assert_eq!(
            complete(&v, &["completions", ""]),
            ["bash", "zsh", "fish", "pwsh"]
        );
        assert_eq!(complete(&v, &["--color", "al"]), ["always"]);
        assert_eq!(complete(&v, &["todo", "s"]), ["show", "skip"]);
        assert_eq!(complete(&v, &["adopt", ""]), [FILES]);
    }

    #[test]
    fn no_repo_means_no_values() {
        let d = tempfile::tempdir().unwrap();
        let v = Values {
            root: None,
            main: d.path().to_path_buf(),
            dirs: None,
        };
        assert!(complete(&v, &["why", ""]).is_empty());
        assert!(complete(&v, &["todo", "show", ""]).is_empty());
        assert!(complete(&v, &["use", ""]).is_empty());
    }

    #[test]
    fn broken_repo_never_panics() {
        let d = repo();
        std::fs::write(d.path().join("packages/fd/package.toml"), "= = =").unwrap();
        let v = Values::for_root(d.path());
        assert!(complete(&v, &["todo", "show", ""]).is_empty());
        assert!(complete(&v, &["config", "get", ""]).is_empty());
        assert_eq!(complete(&v, &["why", "gh"]), ["ghostty"]);
    }
}
