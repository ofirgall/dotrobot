//! The claude-plugin provider's actions against an in-memory `claude`: the command sequence per
//! config dir, the settings guard, the enable key and removal (change `add-claude-plugin-provider`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_providers::claude_plugin::{
    ClaudePluginProvider, ClaudeWarning, ConfigDirOptions, forget_state, scope_dir,
    take_claude_warnings,
};
use dots_providers::{Cmd, Ctx, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

const MARKET: &str = "mk";

#[derive(Debug, Default)]
struct DirReg {
    /// (kind, value) of the registered marketplace `mk`.
    market: Option<(String, String)>,
    /// id -> version.
    plugins: BTreeMap<String, String>,
}

/// A `claude` that keeps a registry per `CLAUDE_CONFIG_DIR`. With `rewrite`, an install also
/// rewrites that dir's `settings.json` the way a CLI that touches user settings would.
#[derive(Debug, Default)]
struct Fake {
    dirs: Mutex<BTreeMap<String, DirReg>>,
    rewrite: bool,
    /// The commit `plugin update` records in the registry (the marketplace's tip), if any.
    update_to: Arc<Mutex<Option<String>>>,
    /// `plugin update` changes nothing (the real CLI compares versions, so a newer commit under
    /// the same version is "already at the latest version"); an install still lands on the
    /// marketplace's commit.
    update_noop: bool,
    /// `plugin marketplace update` fails (the marketplace cannot be fetched).
    market_update_fails: bool,
}

/// `plugins/installed_plugins.json` of `dir` records `sha` for `id`.
fn set_commit(dir: &Path, id: &str, sha: &str) {
    std::fs::create_dir_all(dir.join("plugins")).unwrap();
    std::fs::write(
        dir.join("plugins/installed_plugins.json"),
        format!(
            r#"{{"version":2,"plugins":{{"{id}":[{{"scope":"user","version":"1.0.0","gitCommitSha":"{sha}"}}]}}}}"#
        ),
    )
    .unwrap();
}

impl Fake {
    fn with(self, dir: &Path, market: Option<(&str, &str)>, plugins: &[&str]) -> Self {
        self.dirs.lock().unwrap().insert(
            dir.to_string_lossy().into_owned(),
            DirReg {
                market: market.map(|(k, v)| (k.into(), v.into())),
                plugins: plugins
                    .iter()
                    .map(|p| (p.to_string(), "1.0.0".into()))
                    .collect(),
            },
        );
        self
    }
}

impl Runner for Fake {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        // Anything but `claude` (the mirror's git calls) really runs.
        if cmd.program.file_stem().is_none_or(|n| n != "claude") {
            return dots_providers::RealRunner.run(cmd);
        }
        let dir = cmd
            .env
            .get("CLAUDE_CONFIG_DIR")
            .cloned()
            .unwrap_or_default();
        let mut g = self.dirs.lock().unwrap();
        let reg = g.entry(dir.clone()).or_default();
        let a: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["plugin", "marketplace", "list", "--json"] => {
                let items: Vec<String> = reg
                    .market
                    .iter()
                    .map(|(k, v)| {
                        if k == "github" {
                            // `owner/repo#ref` is listed as `repo` plus `ref`, like the CLI.
                            let (repo, git_ref) = match v.split_once('#') {
                                Some((r, g)) => (r, format!(r#","ref":"{g}""#)),
                                None => (v.as_str(), String::new()),
                            };
                            format!(
                                r#"{{"name":"{MARKET}","source":"github","repo":"{repo}"{git_ref}}}"#
                            )
                        } else {
                            format!(
                                r#"{{"name":"{MARKET}","source":"directory","path":{}}}"#,
                                serde_json::to_string(v).unwrap()
                            )
                        }
                    })
                    .collect();
                Ok(Output::ok(&format!("[{}]", items.join(","))))
            }
            ["plugin", "list", "--json"] => {
                let items: Vec<String> = reg
                    .plugins
                    .iter()
                    .map(|(id, v)| {
                        format!(r#"{{"id":"{id}","version":"{v}","scope":"user","enabled":true}}"#)
                    })
                    .collect();
                Ok(Output::ok(&format!("[{}]", items.join(","))))
            }
            ["plugin", "marketplace", "add", src, "--scope", "local"] => {
                assert!(
                    cmd.cwd
                        .as_ref()
                        .is_some_and(|c| c.ends_with("claude-plugin/scope")),
                    "marketplace add must run from the scratch dir, ran in {:?}",
                    cmd.cwd
                );
                let kind = if Path::new(src).is_absolute() {
                    "directory"
                } else {
                    "github"
                };
                reg.market = Some((kind.into(), src.to_string()));
                Ok(Output::ok("added\n"))
            }
            ["plugin", "marketplace", "remove", name, "--scope", "local"] => {
                assert!(
                    cmd.cwd
                        .as_ref()
                        .is_some_and(|c| c.ends_with("claude-plugin/scope"))
                );
                assert_eq!(*name, MARKET);
                reg.market = None;
                Ok(Output::ok("removed\n"))
            }
            ["plugin", "install", id, "--scope", "user"] => {
                if self.rewrite {
                    std::fs::write(Path::new(&dir).join("settings.json"), "{\"rewritten\":1}\n")
                        .unwrap();
                }
                reg.plugins
                    .entry(id.to_string())
                    .or_insert_with(|| "1.0.0".into());
                // Like the real CLI, an install records the marketplace's current commit.
                if let Some(c) = self.update_to.lock().unwrap().as_ref() {
                    set_commit(Path::new(&dir), id, c);
                }
                Ok(Output::ok("installed\n"))
            }
            ["plugin", "marketplace", "update", name] => {
                assert_eq!(*name, MARKET);
                if self.market_update_fails {
                    return Ok(Output::fail(1, "fatal: unable to access the marketplace"));
                }
                Ok(Output::ok("refreshed\n"))
            }
            ["plugin", "update", _] if self.update_noop => {
                Ok(Output::ok("already at the latest version (1.0.0)\n"))
            }
            ["plugin", "update", id] => {
                if let Some(c) = self.update_to.lock().unwrap().as_ref() {
                    set_commit(Path::new(&dir), id, c);
                }
                reg.plugins.insert(id.to_string(), "2.0.0".into());
                Ok(Output::ok("updated\n"))
            }
            ["plugin", "uninstall", id] | ["plugin", "uninstall", id, "--keep-data"] => {
                reg.plugins.remove(*id);
                Ok(Output::ok("uninstalled\n"))
            }
            other => Ok(Output::fail(2, &format!("unexpected {other:?}"))),
        }
    }
}

struct World {
    _t: tempfile::TempDir,
    home: PathBuf,
    rec: Arc<RecordingRunner>,
    provider: ClaudePluginProvider,
    ctx: Ctx,
}

fn name_of(dir: &str) -> String {
    Path::new(dir)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// A home with an (empty) `claude` file and the given config dirs (names under home), each with
/// its registry state.
fn world(fake: impl FnOnce(&Path) -> Fake, dirs: &[&str]) -> World {
    let t = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(t.path()).unwrap();
    let bin = home.join(".local/bin").join(if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    });
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    for d in dirs {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(fake(&home))));
    let ctx = Ctx {
        runner: rec.clone(),
        env: BTreeMap::from([("PATH".to_string(), String::new())]),
        home: home.clone(),
        log_dir: home.join("logs"),
        state_dir: home.join("state"),
        ..Ctx::default()
    };
    let provider = ClaudePluginProvider::for_ctx(
        &ctx,
        ConfigDirOptions {
            config_dirs: dirs.iter().map(|d| format!("~/{d}")).collect(),
            discover: false,
        },
    );
    World {
        _t: t,
        home,
        rec,
        provider,
        ctx,
    }
}

fn spec(kind: &str, source: &str) -> Spec {
    Spec::new(&format!("pm@{MARKET}"))
        .opt("plugin", "pm")
        .opt("marketplace", MARKET)
        .opt("source_kind", kind)
        .opt("source", source)
}

fn op(kind: OpKind, spec: Spec) -> Op {
    Op {
        kind,
        spec,
        version: None,
    }
}

fn run(w: &World, o: Op, wanted: &[Spec]) -> dots_providers::Outcome {
    forget_state();
    let actions = w.provider.plan_with_wanted(&[o], wanted).unwrap();
    w.provider.exec(&w.ctx, &actions[0]).unwrap()
}

/// The mutating commands the run made, `<dir name>[ in scope] <args>`.
fn sequence(w: &World) -> Vec<String> {
    w.rec
        .commands()
        .iter()
        .filter(|c| c.program.file_stem().is_some_and(|n| n == "claude"))
        .filter(|c| {
            !matches!(c.args.get(1).map(String::as_str), Some("list") | None)
                && c.args.last().map(String::as_str) != Some("--json")
        })
        .map(|c| {
            let dir = name_of(c.env.get("CLAUDE_CONFIG_DIR").unwrap());
            let scope = if c.cwd.is_some() { " [scope]" } else { "" };
            format!("{dir}{scope} {}", c.args.join(" "))
        })
        .collect()
}

fn id() -> String {
    format!("pm@{MARKET}")
}

// -- conformance -----------------------------------------------------------------------------

conformance_test!(claude_plugin_conforms, {
    let fx = ConformanceFixture::new("have@mk", "missing@mk");
    let home = fx.sandbox_dir().join("home");
    let bin = home.join(".local/bin").join(if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    });
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    let fake = Fake::default().with(&home.join(".claude"), None, &["have@mk"]);
    let fx = fx.backend(Arc::new(fake));
    (
        ClaudePluginProvider::for_ctx(&fx.ctx(), ConfigDirOptions::default()),
        fx,
    )
});

// -- install / upgrade ------------------------------------------------------------------------

#[test]
fn source_change_and_a_missing_dir_get_their_own_sequences() {
    let target = tempfile::tempdir().unwrap();
    let target_dir = std::fs::canonicalize(target.path()).unwrap();
    let w = world(
        |h| {
            Fake::default()
                .with(&h.join(".claude"), Some(("github", "o/r")), &[&id()])
                .with(&h.join("p1"), None, &[])
        },
        &[".claude", "p1"],
    );
    // Both dirs enable it already except p1, which has no settings file.
    std::fs::write(
        w.home.join(".claude/settings.json"),
        format!(
            "{{\n  \"enabledPlugins\": {{\n    \"{}\": true\n  }}\n}}\n",
            id()
        ),
    )
    .unwrap();
    let want = spec("directory", &target_dir.to_string_lossy());
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(
        out.success,
        "{:?}",
        std::fs::read_to_string(out.log.unwrap())
    );
    let dir = target_dir.to_string_lossy();
    assert_eq!(
        sequence(&w),
        [
            format!(".claude [scope] plugin marketplace add {dir} --scope local"),
            format!(".claude plugin install {} --scope user", id()),
            format!(".claude plugin update {}", id()),
            format!("p1 [scope] plugin marketplace add {dir} --scope local"),
            format!("p1 plugin install {} --scope user", id()),
        ]
    );
    // p1's settings file did not exist: it holds the one entry now.
    let p1 = std::fs::read_to_string(w.home.join("p1/settings.json")).unwrap();
    assert_eq!(
        p1,
        format!(
            "{{\n  \"enabledPlugins\": {{\n    \"{}\": true\n  }}\n}}\n",
            id()
        )
    );
    // The scratch dir is the stable one under the state dir.
    assert_eq!(scope_dir(&w.ctx), w.home.join("state/claude-plugin/scope"));
    assert!(scope_dir(&w.ctx).is_dir());
    // Nothing is left to do.
    forget_state();
    assert!(w.provider.stale_reason(&w.ctx, &want).is_none());
}

#[test]
fn a_clean_package_runs_no_command() {
    let w = world(
        |h| Fake::default().with(&h.join(".claude"), Some(("github", "o/r")), &[&id()]),
        &[".claude"],
    );
    std::fs::write(
        w.home.join(".claude/settings.json"),
        format!("{{\"enabledPlugins\": {{\"{}\": true}}}}", id()),
    )
    .unwrap();
    let before = std::fs::read(w.home.join(".claude/settings.json")).unwrap();
    let want = spec("github", "o/r");
    let out = run(&w, op(OpKind::Upgrade, want), &[]);
    assert!(out.success);
    assert!(sequence(&w).is_empty(), "{:?}", sequence(&w));
    assert_eq!(
        std::fs::read(w.home.join(".claude/settings.json")).unwrap(),
        before
    );
}

#[test]
fn a_github_ref_goes_after_a_hash() {
    let w = world(|_| Fake::default(), &[".claude"]);
    let want = spec("github", "o/r").opt("ref", "dev");
    run(&w, op(OpKind::Install, want.clone()), &[want]);
    assert_eq!(
        sequence(&w)[0],
        ".claude [scope] plugin marketplace add o/r#dev --scope local"
    );
}

// -- the settings guard -----------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a_cli_that_rewrites_settings_is_undone_and_warned_about() {
    let w = world(
        |_| Fake {
            rewrite: true,
            ..Fake::default()
        },
        &[".claude"],
    );
    // The repo's file enables the plugin; ~/.claude/settings.json links to it.
    let repo = w.home.join("repo-settings.json");
    let original = format!(
        "{{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {{\n    \"{}\": true\n  }}\n}}\n",
        id()
    );
    std::fs::write(&repo, &original).unwrap();
    std::os::unix::fs::symlink(&repo, w.home.join(".claude/settings.json")).unwrap();
    let _ = take_claude_warnings();
    let want = spec("github", "o/r");
    let out = run(
        &w,
        op(OpKind::Install, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    // The CLI's rewrite is gone, the link is still a link, and nothing else changed.
    assert_eq!(std::fs::read_to_string(&repo).unwrap(), original);
    assert!(
        std::fs::symlink_metadata(w.home.join(".claude/settings.json"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let warnings = take_claude_warnings();
    let restored: Vec<&ClaudeWarning> = warnings
        .iter()
        .filter(|w| matches!(w, ClaudeWarning::SettingsRestored { .. }))
        .collect();
    assert_eq!(restored.len(), 1, "{warnings:?}");
    let ClaudeWarning::SettingsRestored { command, file } = restored[0] else {
        unreachable!()
    };
    assert_eq!(
        command,
        &format!("claude plugin install {} --scope user", id())
    );
    assert!(file.ends_with("repo-settings.json"), "{file}");
}

// -- the enable key ---------------------------------------------------------------------------

#[test]
fn not_enabled_gains_exactly_one_line() {
    let w = world(
        |h| Fake::default().with(&h.join(".claude"), Some(("github", "o/r")), &[&id()]),
        &[".claude"],
    );
    let before = "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"other@x\": true\n  },\n  \"hooks\": {}\n}\n";
    let file = w.home.join(".claude/settings.json");
    std::fs::write(&file, before).unwrap();
    let want = spec("github", "o/r");
    assert_eq!(
        w.provider.stale_reason(&w.ctx, &want).as_deref(),
        Some("not enabled in ~/.claude")
    );
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        after,
        format!(
            "{{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {{\n    \"other@x\": true,\n    \"{}\": true\n  }},\n  \"hooks\": {{}}\n}}\n",
            id()
        )
    );
    // No claude command was needed for it.
    assert!(sequence(&w).is_empty());
}

#[cfg(unix)]
#[test]
fn three_dirs_linking_one_settings_file_write_it_once() {
    let w = world(
        |h| {
            Fake::default()
                .with(&h.join(".claude"), Some(("github", "o/r")), &[&id()])
                .with(&h.join("p1"), Some(("github", "o/r")), &[&id()])
                .with(&h.join("p2"), Some(("github", "o/r")), &[&id()])
        },
        &[".claude", "p1", "p2"],
    );
    let repo = w.home.join("repo/packages/claude/settings.json");
    std::fs::create_dir_all(repo.parent().unwrap()).unwrap();
    let before = "{\n  \"enabledPlugins\": {\n    \"other@x\": true\n  }\n}\n";
    std::fs::write(&repo, before).unwrap();
    for d in [".claude", "p1", "p2"] {
        std::os::unix::fs::symlink(&repo, w.home.join(d).join("settings.json")).unwrap();
    }
    let want = spec("github", "o/r");
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    let after = std::fs::read_to_string(&repo).unwrap();
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    // One line added (the previous last entry gains a comma), nothing else touched.
    assert_eq!(new.len(), old.len() + 1, "{after}");
    assert_eq!(after.matches(&id()).count(), 1);
    let log = std::fs::read_to_string(out.log.unwrap()).unwrap();
    assert_eq!(log.matches("# enabledPlugins.").count(), 1, "{log}");
    for d in [".claude", "p1", "p2"] {
        assert!(
            std::fs::symlink_metadata(w.home.join(d).join("settings.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}

// -- removal ----------------------------------------------------------------------------------

fn removal_world() -> World {
    let w = world(
        |h| {
            Fake::default()
                .with(&h.join(".claude"), Some(("github", "o/r")), &[&id()])
                .with(&h.join("p1"), Some(("github", "o/r")), &[&id()])
        },
        &[".claude", "p1"],
    );
    for d in [".claude", "p1"] {
        std::fs::write(
            w.home.join(d).join("settings.json"),
            format!(
                "{{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {{\n    \"{}\": true,\n    \"keep@x\": true\n  }}\n}}\n",
                id()
            ),
        )
        .unwrap();
    }
    w
}

#[test]
fn the_last_plugin_of_a_marketplace_takes_the_registration_with_it() {
    let w = removal_world();
    let want = spec("github", "o/r");
    let out = run(&w, op(OpKind::Remove, want), &[]);
    assert!(
        out.success,
        "{}",
        std::fs::read_to_string(out.log.unwrap()).unwrap()
    );
    assert_eq!(
        sequence(&w),
        [
            format!(".claude plugin uninstall {}", id()),
            format!("p1 plugin uninstall {}", id()),
            format!(".claude [scope] plugin marketplace remove {MARKET} --scope local"),
            format!("p1 [scope] plugin marketplace remove {MARKET} --scope local"),
        ]
    );
    for d in [".claude", "p1"] {
        assert_eq!(
            std::fs::read_to_string(w.home.join(d).join("settings.json")).unwrap(),
            "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"keep@x\": true\n  }\n}\n"
        );
    }
}

#[test]
fn a_marketplace_another_package_declares_stays_registered() {
    let w = removal_world();
    let removed = spec("github", "o/r");
    let other = Spec::new("second@mk")
        .opt("plugin", "second")
        .opt("marketplace", MARKET)
        .opt("source_kind", "github")
        .opt("source", "o/r");
    let out = run(&w, op(OpKind::Remove, removed), &[other]);
    assert!(out.success);
    assert_eq!(
        sequence(&w),
        [
            format!(".claude plugin uninstall {}", id()),
            format!("p1 plugin uninstall {}", id()),
        ]
    );
}

// -- minimum commit -----------------------------------------------------------------------------

/// Tests that take the process-wide `min_rev` warnings serialize here.
static UNCHECKED: Mutex<()> = Mutex::new(());

struct Origin {
    repo: dots_testkit::GitRepo,
    /// Commits of `main`, oldest first.
    ids: Vec<String>,
}

/// A git repo at `<home>/gh/o/r` with commits `one <- two <- three`, the stand-in for
/// `https://github.com/o/r`.
fn origin(w: &mut World) -> Origin {
    let base = w.home.join("gh");
    let repo = dots_testkit::GitRepo::init(&base.join("o/r"));
    let ids = ["one", "two", "three"]
        .iter()
        .map(|n| {
            repo.write(n, n);
            repo.commit(n)
        })
        .collect();
    w.ctx.env.insert(
        "DOTS_GITHUB_URL".into(),
        base.to_string_lossy().into_owned(),
    );
    w.ctx.env.insert(
        "GIT_CONFIG_GLOBAL".into(),
        if cfg!(windows) { "NUL" } else { "/dev/null" }.into(),
    );
    w.ctx.env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
    w.ctx.cache_dir = w.home.join("cache");
    Origin { repo, ids }
}

fn c7(id: &str) -> &str {
    &id[..7]
}

/// A `github` package for plugin `plugin` with `min_rev`.
fn min_spec(plugin: &str, min_rev: &str) -> Spec {
    Spec::new(&format!("{plugin}@{MARKET}"))
        .opt("plugin", plugin)
        .opt("marketplace", MARKET)
        .opt("source_kind", "github")
        .opt("source", "o/r")
        .opt("min_rev", min_rev)
}

/// `~/.claude` (`and` the others) registers `o/r`, has the plugin installed at `commit` and
/// enables it.
fn install_at(w: &World, dirs: &[(&str, &str)], plugin: &str) {
    for (d, commit) in dirs {
        let dir = w.home.join(d);
        set_commit(&dir, &format!("{plugin}@{MARKET}"), commit);
        std::fs::write(
            dir.join("settings.json"),
            format!("{{\"enabledPlugins\": {{\"{plugin}@{MARKET}\": true}}}}"),
        )
        .unwrap();
    }
}

fn behind_world(plugin: &str, fake: Fake) -> (World, Origin) {
    let pid = format!("{plugin}@{MARKET}");
    let mut w = world(
        |h| {
            fake.with(&h.join(".claude"), Some(("github", "o/r")), &[&pid])
                .with(&h.join("p1"), Some(("github", "o/r")), &[&pid])
        },
        &[".claude", "p1"],
    );
    let o = origin(&mut w);
    (w, o)
}

#[test]
fn plugin_behind_its_minimum_is_an_upgrade_naming_the_dir() {
    let (w, o) = behind_world("behind", Fake::default());
    // ~/.claude is at `one`, p1 at the minimum itself.
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[1])], "behind");
    let want = min_spec("behind", c7(&o.ids[1]));
    forget_state();
    assert_eq!(
        w.provider.stale_reason(&w.ctx, &want),
        Some(format!(
            "built {} is older than min_rev {} (~/.claude)",
            c7(&o.ids[0]),
            c7(&o.ids[1])
        ))
    );
    assert_eq!(
        w.provider.step_note(&w.ctx, &want).as_deref(),
        Some("changes ~/.claude")
    );
    // At or past the minimum: nothing to do.
    let ok = min_spec("behind", c7(&o.ids[0]));
    assert_eq!(w.provider.stale_reason(&w.ctx, &ok), None);
}

#[test]
fn a_commit_the_mirror_does_not_have_is_unknown_not_stale() {
    let _g = UNCHECKED.lock().unwrap();
    let (w, o) = behind_world("unknown", Fake::default());
    install_at(&w, &[(".claude", "deadbee"), ("p1", &o.ids[2])], "unknown");
    let want = min_spec("unknown", c7(&o.ids[1]));
    let _ = dots_providers::take_min_rev_unchecked();
    forget_state();
    assert_eq!(w.provider.stale_reason(&w.ctx, &want), None);
    let warned = dots_providers::take_min_rev_unchecked();
    assert!(
        warned.iter().any(|u| u.package == "unknown@mk"),
        "{warned:?}"
    );
}

/// A world whose fake `plugin update` lands on the commit stored in the returned handle.
fn upgrade_world(plugin: &str, fails: bool) -> (World, Origin, Arc<Mutex<Option<String>>>) {
    let handle = Arc::new(Mutex::new(None));
    let (w, o) = behind_world(
        plugin,
        Fake {
            update_to: handle.clone(),
            market_update_fails: fails,
            ..Fake::default()
        },
    );
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[2])], plugin);
    (w, o, handle)
}

#[test]
fn upgrade_refreshes_the_marketplace_then_updates_the_plugin() {
    let (w, o, tip) = upgrade_world("reached", false);
    *tip.lock().unwrap() = Some(o.ids[2].clone());
    let want = min_spec("reached", c7(&o.ids[1]));
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(
        out.success,
        "{:?}",
        std::fs::read_to_string(out.log.unwrap())
    );
    // Only the dir that was behind is touched, and only by the two update calls.
    assert_eq!(
        sequence(&w),
        [
            ".claude plugin marketplace update mk",
            ".claude plugin update reached@mk"
        ]
    );
    forget_state();
    assert_eq!(w.provider.stale_reason(&w.ctx, &want), None);
}

#[test]
fn upgrade_reinstalls_when_update_keeps_the_commit() {
    // `plugin update` sees the same version and does nothing; the marketplace's tip is newer.
    let handle = Arc::new(Mutex::new(None));
    let (w, o) = behind_world(
        "samever",
        Fake {
            update_to: handle.clone(),
            update_noop: true,
            ..Fake::default()
        },
    );
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[2])], "samever");
    *handle.lock().unwrap() = Some(o.ids[2].clone());
    let want = min_spec("samever", c7(&o.ids[1]));
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(
        out.success,
        "{:?}",
        std::fs::read_to_string(out.log.unwrap())
    );
    assert_eq!(
        sequence(&w),
        [
            ".claude plugin marketplace update mk",
            ".claude plugin update samever@mk",
            ".claude plugin uninstall samever@mk --keep-data",
            ".claude plugin install samever@mk --scope user"
        ]
    );
    forget_state();
    assert_eq!(w.provider.stale_reason(&w.ctx, &want), None);
}

#[test]
fn upgrade_that_stays_behind_fails_naming_the_dir_and_the_commit() {
    // The marketplace's tip is still `one`.
    let (w, o, tip) = upgrade_world("stuck", false);
    *tip.lock().unwrap() = Some(o.ids[0].clone());
    let want = min_spec("stuck", c7(&o.ids[1]));
    forget_state();
    let actions = w
        .provider
        .plan_with_wanted(
            &[op(OpKind::Upgrade, want.clone())],
            std::slice::from_ref(&want),
        )
        .unwrap();
    let err = w.provider.exec(&w.ctx, &actions[0]).unwrap_err();
    match err {
        dots_providers::ProviderError::Coded { code, message, .. } => {
            assert_eq!(code, "min-rev-not-reached");
            assert!(message.contains("~/.claude"), "{message}");
            assert!(message.contains(c7(&o.ids[0])), "{message}");
            assert!(message.contains(c7(&o.ids[1])), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn upgrade_whose_fetch_fails_is_a_warning_not_a_pass() {
    let _g = UNCHECKED.lock().unwrap();
    let (w, o, _) = upgrade_world("nofetch", true);
    let want = min_spec("nofetch", c7(&o.ids[1]));
    let _ = dots_providers::take_min_rev_unchecked();
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    assert_eq!(
        sequence(&w),
        [".claude plugin marketplace update mk".to_string()]
    );
    let warned = dots_providers::take_min_rev_unchecked();
    let w1 = warned
        .iter()
        .find(|u| u.package == "nofetch@mk")
        .unwrap_or_else(|| panic!("{warned:?}"));
    assert!(w1.reason.contains("marketplace update"), "{w1:?}");
}

#[test]
fn an_updated_commit_the_mirror_lacks_is_unknown_after_the_update() {
    let _g = UNCHECKED.lock().unwrap();
    let (w, o, tip) = upgrade_world("lacks", false);
    *tip.lock().unwrap() = Some("abcdef1234567".to_string());
    let want = min_spec("lacks", c7(&o.ids[1]));
    let _ = dots_providers::take_min_rev_unchecked();
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    let warned = dots_providers::take_min_rev_unchecked();
    assert!(warned.iter().any(|u| u.package == "lacks@mk"), "{warned:?}");
}

#[test]
fn from_build_reads_the_default_dir_else_the_first_and_asks_the_mirror() {
    // ~/.claude is listed second but is the one read.
    let pid = format!("bc@{MARKET}");
    let mut w = world(
        |h| {
            Fake::default()
                .with(&h.join("p1"), Some(("github", "o/r")), &[&pid])
                .with(&h.join(".claude"), Some(("github", "o/r")), &[&pid])
        },
        &["p1", ".claude"],
    );
    let o = origin(&mut w);
    install_at(&w, &[("p1", &o.ids[0]), (".claude", &o.ids[2])], "bc");
    let spec = min_spec("bc", c7(&o.ids[0]));
    // A commit on a side branch, made before the mirror is first fetched.
    let main = o.repo.git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    o.repo.branch("side");
    o.repo.checkout("side");
    o.repo.write("side", "x");
    let side = o.repo.commit("side");
    o.repo.checkout(main.trim());
    forget_state();
    let built = w.provider.built_commit(&w.ctx, &spec).unwrap();
    assert_eq!(built.commit, o.ids[2]);
    assert!(!built.dirty);
    use dots_providers::Containment;
    assert_eq!(
        w.provider
            .commit_contains(&w.ctx, &spec, &o.ids[0], &o.ids[2]),
        Containment::Yes
    );
    // Default branch (no ref): `main` holds all three; a commit on a side branch is not on it.
    assert_eq!(
        w.provider.commit_on_remote(&w.ctx, &spec, &o.ids[2], ""),
        Some(true)
    );
    assert_eq!(
        w.provider
            .commit_on_remote(&w.ctx, &spec, &side, main.trim()),
        Some(false)
    );
    // Without `~/.claude` among the dirs, the first one is read.
    let w3 = world(
        |h| Fake::default().with(&h.join("p1"), Some(("github", "o/r")), &[&pid]),
        &["p1", "p2"],
    );
    install_at(&w3, &[("p1", &o.ids[1])], "bc");
    forget_state();
    assert_eq!(
        w3.provider.built_commit(&w3.ctx, &spec).unwrap().commit,
        o.ids[1]
    );
    // Nothing installed: a reason, not a panic.
    forget_state();
    let none = min_spec("absent", "abcdef1");
    assert!(w3.provider.built_commit(&w3.ctx, &none).is_err());
}

// -- dots upgrade: the marketplace's newest commit -----------------------------------------------

/// `spec` as the op of `dots upgrade`, which names the commit to move to.
fn to_tip(spec: Spec, tip: &str) -> Spec {
    spec.opt(dots_providers::claude_plugin::UPGRADE_TO, tip)
}

fn commit_of(w: &World, dir: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(w.home.join(dir).join("plugins/installed_plugins.json")).unwrap(),
    )
    .unwrap();
    v["plugins"]["tip@mk"][0]["gitCommitSha"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn latest_of_a_github_plugin_is_the_tip_of_the_default_branch() {
    let (w, o) = behind_world("tip", Fake::default());
    let github = min_spec("tip", c7(&o.ids[0]));
    let dir = spec("directory", w.home.to_str().unwrap());
    let missing_ref = min_spec("tip", c7(&o.ids[0])).opt("ref", "no-such-branch");
    let got = w
        .provider
        .latest(&w.ctx, &[github, dir, missing_ref])
        .unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got["tip@mk"].version, o.ids[2]);
    // Offline: nothing.
    let mut off = w.ctx.clone();
    off.offline = true;
    assert!(
        w.provider
            .latest(&off, &[min_spec("tip", c7(&o.ids[0]))])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn upgrade_moves_every_dir_that_is_not_at_the_tip() {
    let handle = Arc::new(Mutex::new(None));
    let (w, o) = behind_world(
        "tip",
        Fake {
            update_to: handle.clone(),
            update_noop: true,
            ..Fake::default()
        },
    );
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[1])], "tip");
    *handle.lock().unwrap() = Some(o.ids[2].clone());
    let want = to_tip(
        Spec::new("tip@mk")
            .opt("plugin", "tip")
            .opt("marketplace", MARKET)
            .opt("source_kind", "github")
            .opt("source", "o/r"),
        &o.ids[2],
    );
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(
        out.success,
        "{:?}",
        std::fs::read_to_string(out.log.unwrap())
    );
    assert_eq!(commit_of(&w, ".claude"), o.ids[2]);
    assert_eq!(commit_of(&w, "p1"), o.ids[2]);
    for d in [".claude", "p1"] {
        assert!(
            sequence(&w).contains(&format!("{d} plugin install tip@mk --scope user")),
            "{:?}",
            sequence(&w)
        );
    }
    // A second run finds nothing to move.
    let before = sequence(&w).len();
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    assert_eq!(sequence(&w).len(), before);
}

#[test]
fn upgrade_leaves_a_dir_at_the_tip_alone_and_apply_never_chases_it() {
    let handle = Arc::new(Mutex::new(None));
    let (w, o) = behind_world(
        "tip",
        Fake {
            update_to: handle.clone(),
            ..Fake::default()
        },
    );
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[2])], "tip");
    *handle.lock().unwrap() = Some(o.ids[2].clone());
    let plain = Spec::new("tip@mk")
        .opt("plugin", "tip")
        .opt("marketplace", MARKET)
        .opt("source_kind", "github")
        .opt("source", "o/r");
    // Without the upgrade marker an install of a clean package runs nothing.
    let out = run(
        &w,
        op(OpKind::Install, plain.clone()),
        std::slice::from_ref(&plain),
    );
    assert!(out.success);
    assert!(sequence(&w).is_empty(), "{:?}", sequence(&w));
    let want = to_tip(plain, &o.ids[2]);
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    assert_eq!(
        sequence(&w),
        [
            ".claude plugin marketplace update mk",
            ".claude plugin update tip@mk"
        ]
    );
    assert_eq!(commit_of(&w, ".claude"), o.ids[2]);
}

#[test]
fn upgrade_that_the_marketplace_has_not_fetched_yet_warns() {
    let _g = UNCHECKED.lock().unwrap();
    let handle = Arc::new(Mutex::new(None));
    let (w, o) = behind_world(
        "tip",
        Fake {
            update_to: handle.clone(),
            ..Fake::default()
        },
    );
    install_at(&w, &[(".claude", &o.ids[0]), ("p1", &o.ids[0])], "tip");
    // The marketplace still serves `two`; the upgrade was after `three`.
    *handle.lock().unwrap() = Some(o.ids[1].clone());
    let want = to_tip(
        Spec::new("tip@mk")
            .opt("plugin", "tip")
            .opt("marketplace", MARKET)
            .opt("source_kind", "github")
            .opt("source", "o/r"),
        &o.ids[2],
    );
    let _ = take_claude_warnings();
    let out = run(
        &w,
        op(OpKind::Upgrade, want.clone()),
        std::slice::from_ref(&want),
    );
    assert!(out.success);
    let warned: Vec<ClaudeWarning> = take_claude_warnings()
        .into_iter()
        .filter(
            |w| matches!(w, ClaudeWarning::TipNotReached { package, .. } if package == "tip@mk"),
        )
        .collect();
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(matches!(
        &warned[0],
        ClaudeWarning::TipNotReached { reached, tip, .. }
            if reached == c7(&o.ids[1]) && tip == c7(&o.ids[2])
    ));
}
