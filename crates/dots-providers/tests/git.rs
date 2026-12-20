use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use dots_providers::git::GitProvider;
use dots_providers::{Availability, Ctx, Op, OpKind, Provider, RealRunner, Spec};
use dots_testkit::RecordingRunner;
use dots_testkit::{ConformanceFixture, conformance_test};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(git_path().expect("git"))
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A local bare repo with two commits on `main`, the first tagged `v1.0`. Returns (bare path,
/// first commit sha, second commit sha).
fn bare_repo(root: &Path) -> (PathBuf, String, String) {
    let bare = root.join("origin.git");
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(root, &["init", "--bare", "-q", bare.to_str().unwrap()]);
    git(&work, &["init", "-q"]);
    git(&work, &["checkout", "-q", "-b", "main"]);
    std::fs::write(work.join("f"), "1").unwrap();
    git(&work, &["add", "f"]);
    git(&work, &["commit", "-q", "-m", "one"]);
    git(&work, &["tag", "v1.0"]);
    let first = git(&work, &["rev-parse", "HEAD"]);
    std::fs::write(work.join("f"), "2").unwrap();
    git(&work, &["commit", "-q", "-am", "two"]);
    let second = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", "-q", bare.to_str().unwrap(), "main", "--tags"],
    );
    (bare, first, second)
}

/// The real git these tests drive: `/usr/bin/git`, or Git for Windows.
fn git_path() -> Option<PathBuf> {
    #[cfg(unix)]
    let cands = vec![PathBuf::from("/usr/bin/git")];
    #[cfg(windows)]
    let cands: Vec<PathBuf> = ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|d| {
            let d = PathBuf::from(d);
            [
                d.join("Git").join("cmd").join("git.exe"),
                d.join("Programs").join("Git").join("cmd").join("git.exe"),
            ]
        })
        .collect();
    cands.into_iter().find(|p| p.is_file())
}

fn have_git() -> bool {
    git_path().is_some()
}

conformance_test!(git_conforms, {
    let fx = ConformanceFixture::new("present", "absent")
        .exact_version("v1.0")
        .backend(Arc::new(RealRunner));
    let root = fx.sandbox_dir().to_path_buf();
    let (bare, _, _) = bare_repo(&root);
    let url = bare.to_str().unwrap();
    git(
        &root,
        &[
            "clone",
            "-q",
            "--branch",
            "v1.0",
            url,
            root.join("present").to_str().unwrap(),
        ],
    );
    let p = GitProvider::for_ctx(&fx.ctx())
        .repo("present", url, root.join("present"))
        .repo("absent", url, root.join("absent"));
    (p, fx)
});

#[test]
fn install_at_commit_and_upgrade_to_branch() {
    if !have_git() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (bare, first, second) = bare_repo(tmp.path());
    let dest = tmp.path().join("clone");
    let ctx = Ctx {
        runner: Arc::new(RealRunner),
        home: tmp.path().join("home"),
        log_dir: tmp.path().join("logs"),
        ..Ctx::default()
    };
    let p = GitProvider::for_ctx(&ctx).repo("r", bare.to_str().unwrap(), &dest);
    let run = |kind, rev: &str| {
        let op = Op {
            kind,
            spec: Spec::new("r"),
            version: Some(rev.to_string()),
        };
        for a in p.plan(&[op]).unwrap() {
            assert!(p.exec(&ctx, &a).unwrap().success, "{:?}", a.argv);
        }
    };
    run(OpKind::Install, &first);
    assert_eq!(p.installed(&ctx).unwrap()["r"].version, "v1.0");
    assert_eq!(
        p.installed(&ctx).unwrap()["r"].source.as_deref(),
        Some(first.as_str())
    );
    run(OpKind::Upgrade, "main");
    assert_eq!(
        p.installed(&ctx).unwrap()["r"].source.as_deref(),
        Some(second.as_str())
    );
    run(OpKind::Upgrade, "v1.0");
    assert_eq!(p.installed(&ctx).unwrap()["r"].version, "v1.0");
}

#[test]
fn plan_shapes_and_unknown_repo() {
    let p = GitProvider::with_bin("/g/git").repo("r", "https://x/y.git", "/d");
    let o = |kind, v: Option<&str>| Op {
        kind,
        spec: Spec::new("r"),
        version: v.map(str::to_string),
    };
    assert_eq!(
        p.plan(&[o(OpKind::Install, None)]).unwrap()[0].argv,
        ["/g/git", "clone", "https://x/y.git", "/d"]
    );
    assert_eq!(
        p.plan(&[o(OpKind::Install, Some("v2"))]).unwrap()[0].argv,
        ["/g/git", "clone", "--branch", "v2", "https://x/y.git", "/d"]
    );
    assert_eq!(
        p.plan(&[o(OpKind::Install, Some("0123abc"))]).unwrap()[0].argv[0],
        dots_providers::script::platform_shell()
            .0
            .to_string_lossy()
            .as_ref()
    );
    assert!(
        p.plan(&[Op {
            kind: OpKind::Install,
            spec: Spec::new("unknown"),
            version: None
        }])
        .is_err()
    );
    assert!(
        p.plan(&[o(OpKind::Remove, None)])
            .unwrap_err()
            .to_string()
            .contains("cannot uninstall")
    );
}

#[test]
fn availability_resolves_own_binary() {
    let ctx = Ctx {
        home: PathBuf::from("/nonexistent-home"),
        ..Ctx::default()
    };
    let a = GitProvider::new().availability_in(&ctx, &Default::default());
    assert_eq!(
        matches!(a, Availability::Ready { .. }),
        have_git()
            || Path::new("/opt/homebrew/bin/git").exists()
            || Path::new("/usr/local/bin/git").exists()
    );
}

#[test]
fn installed_reads_annotated_packed_tag_without_processes() {
    if !have_git() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (bare, _, second) = bare_repo(tmp.path());
    git(
        &tmp.path().join("work"),
        &["tag", "-a", "v2.0", "-m", "two"],
    );
    git(
        &tmp.path().join("work"),
        &["push", "-q", bare.to_str().unwrap(), "v2.0"],
    );
    let dest = tmp.path().join("clone");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            dest.to_str().unwrap(),
        ],
    );
    let rec = Arc::new(RecordingRunner::new());
    let ctx = Ctx {
        runner: rec.clone(),
        ..Ctx::default()
    };
    let p = GitProvider::new().repo("r", bare.to_str().unwrap(), &dest);
    let m = p.installed(&ctx).unwrap();
    assert_eq!(rec.count(), 0);
    assert_eq!(m["r"].version, "v2.0");
    assert_eq!(m["r"].source.as_deref(), Some(second.as_str()));
    // Detached HEAD at the first commit: the lightweight tag.
    git(&dest, &["checkout", "-q", "--detach", "v1.0"]);
    assert_eq!(p.installed(&ctx).unwrap()["r"].version, "v1.0");
    // A clone that does not exist is simply absent.
    let q = GitProvider::new().repo("n", "x", tmp.path().join("nope"));
    assert!(q.installed(&ctx).unwrap().is_empty());
}

/// A plan made with `new()` (bare `git`) still executes through the resolved binary, in both
/// the direct and the `/bin/sh -c` forms.
#[test]
fn exec_resolves_bare_program() {
    if !have_git() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let rec = Arc::new(RecordingRunner::new());
    let ctx = Ctx {
        runner: rec.clone(),
        home: tmp.path().into(),
        log_dir: tmp.path().join("logs"),
        ..Ctx::default()
    };
    let p = GitProvider::new().repo("r", "https://x/y.git", tmp.path().join("d"));
    let o = |v: Option<&str>| Op {
        kind: OpKind::Install,
        spec: Spec::new("r"),
        version: v.map(str::to_string),
    };
    let direct = p.plan(&[o(None)]).unwrap().remove(0);
    assert_eq!(direct.argv[0], "git");
    assert!(p.exec(&ctx, &direct).unwrap().success);
    assert!(rec.commands()[0].program.is_absolute());
    rec.clear();
    let sh = p.plan(&[o(Some("0123abc"))]).unwrap().remove(0);
    assert!(p.exec(&ctx, &sh).unwrap().success);
    let c = &rec.commands()[0];
    assert_eq!(c.program, dots_providers::script::platform_shell().0);
    #[cfg(unix)]
    assert!(Path::new(&c.args[2]).is_absolute(), "{:?}", c.args);
    // On Windows the resolved git is quoted into the PowerShell text.
    #[cfg(windows)]
    assert!(!c.args.last().unwrap().contains("& 'git'"), "{:?}", c.args);
}

// ---------------------------------------------------------------- working copies and builds

mod working_copy {
    use super::*;
    use dots_providers::git::GitOpts;
    use dots_providers::script::ScriptEnv;
    use dots_providers::{Outcome, ProviderError};

    struct Fx {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        bare: PathBuf,
        dst: PathBuf,
        marker: PathBuf,
        ctx: Ctx,
        second: String,
    }

    impl Fx {
        fn new() -> Fx {
            let tmp = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(tmp.path()).unwrap();
            let (bare, _, second) = bare_repo(&root);
            let ctx = Ctx {
                runner: Arc::new(RealRunner),
                home: root.join("home"),
                state_dir: root.join("state"),
                log_dir: root.join("state/logs/r1"),
                ..Ctx::default()
            };
            Fx {
                dst: root.join("clone"),
                marker: root.join("marker"),
                _tmp: tmp,
                root,
                bare,
                ctx,
                second,
            }
        }

        fn url(&self) -> &str {
            self.bare.to_str().unwrap()
        }

        /// `build` appends a line to the marker; `check` needs the marker.
        fn opts(&self) -> GitOpts {
            GitOpts {
                branch: Some("main".into()),
                build: Some(format!("echo built >> '{}'", self.marker.display())),
                check: Some(format!("test -f '{}'", self.marker.display())),
                shell: Some("sh".into()),
                ..GitOpts::default()
            }
        }

        fn provider(&self, o: GitOpts) -> GitProvider {
            GitProvider::for_ctx(&self.ctx)
                .repo("app", self.url(), &self.dst)
                .working_copy("app", o)
                .with_script_env(
                    ScriptEnv {
                        pkg_dir: self.root.clone(),
                        ..ScriptEnv::default()
                    },
                    &Default::default(),
                )
        }

        fn spec(&self, o: &GitOpts) -> Spec {
            let mut s = Spec::new("app");
            for (k, v) in [
                ("branch", &o.branch),
                ("build", &o.build),
                ("check", &o.check),
                ("shell", &o.shell),
            ] {
                if let Some(v) = v {
                    s = s.opt(k, v);
                }
            }
            s
        }

        fn run(
            &self,
            p: &GitProvider,
            kind: OpKind,
            o: &GitOpts,
        ) -> Result<Outcome, ProviderError> {
            let op = Op {
                kind,
                spec: self.spec(o),
                version: None,
            };
            let a = p.plan(&[op]).unwrap().remove(0);
            p.exec(&self.ctx, &a)
        }

        fn builds(&self) -> usize {
            std::fs::read_to_string(&self.marker).map_or(0, |t| t.lines().count())
        }

        fn head(&self) -> String {
            git(&self.dst, &["rev-parse", "HEAD"])
        }

        /// Push a new commit to the remote `main`.
        fn remote_moves(&self) -> String {
            let work = self.root.join("work");
            std::fs::write(work.join("g"), "remote").unwrap();
            git(&work, &["add", "g"]);
            git(&work, &["commit", "-q", "-m", "three"]);
            git(&work, &["push", "-q", self.url(), "main"]);
            git(&work, &["rev-parse", "HEAD"])
        }

        /// Back on `main`, push a new tip.
        fn remote_moves_on_main(&self) -> String {
            let work = self.root.join("work");
            git(&work, &["checkout", "-q", "main"]);
            self.remote_moves()
        }

        fn log_text(&self) -> String {
            std::fs::read_to_string(self.ctx.log_dir.join("app.build.log")).unwrap_or_default()
        }

        fn receipt(&self) -> String {
            std::fs::read_to_string(self.root.join("state/git-builds.json")).unwrap_or_default()
        }
    }

    #[test]
    fn app_built_after_clone_and_recorded() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(p.installed(&f.ctx).unwrap().is_empty());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        assert_eq!(f.builds(), 1);
        let i = &p.installed(&f.ctx).unwrap()["app"];
        assert_eq!(i.version, f.second[..7]);
        assert_eq!(i.source.as_deref(), Some(f.second.as_str()));
        assert!(f.receipt().contains(&f.second));
        assert!(f.ctx.log_dir.join("app.build.log").is_file());
    }

    #[test]
    fn plan_shows_the_clone_and_the_build_in_one_action() {
        let f = Fx::new();
        let o = f.opts();
        let p = GitProvider::with_bin("/g/git")
            .repo("app", "git@github.com:me/app.git", "/home/me/workspace/app")
            .working_copy("app", o.clone());
        let mut spec = f.spec(&o);
        spec.opts.remove("check");
        let plan = |kind| {
            p.plan(&[Op {
                kind,
                spec: spec.clone(),
                version: None,
            }])
            .unwrap()
        };
        let install = plan(OpKind::Install);
        assert_eq!(install.len(), 1);
        let text = install[0].argv.join(" ");
        assert!(
            text.contains(
                "/g/git clone --branch main git@github.com:me/app.git /home/me/workspace/app"
            ),
            "{text}"
        );
        assert!(text.contains("echo built"), "{text}");
        let up = plan(OpKind::Upgrade);
        let text = up[0].argv.join(" ");
        assert!(text.contains("pull --ff-only origin main"), "{text}");
        assert!(text.contains("building it as is"), "{text}");
        assert!(text.contains("echo built"), "{text}");
    }

    #[test]
    fn clean_clone_follows_its_branch() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        let third = f.remote_moves();
        assert!(f.run(&p, OpKind::Upgrade, &o).unwrap().success);
        assert_eq!(f.head(), third);
        assert_eq!(f.builds(), 2);
        assert_eq!(p.installed(&f.ctx).unwrap()["app"].version, third[..7]);
    }

    #[test]
    fn local_edits_are_kept_and_built_as_they_are() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        std::fs::write(f.dst.join("f"), "my edit").unwrap();
        f.remote_moves();
        let out = f.run(&p, OpKind::Upgrade, &o).unwrap();
        assert!(out.success);
        assert_eq!(f.head(), f.second);
        assert_eq!(std::fs::read_to_string(f.dst.join("f")).unwrap(), "my edit");
        assert!(
            f.log_text().contains(&format!(
                "dots: {} has local changes (or is on main); building it as is",
                f.dst.display()
            )),
            "{}",
            f.log_text()
        );
        assert_eq!(f.builds(), 2);
        let v = &p.installed(&f.ctx).unwrap()["app"].version;
        assert_eq!(v, &format!("{}-dirty", &f.second[..7]));
        // The label a plan shows before confirming, and no remote-outdated answer.
        let spec = f.spec(&o);
        assert_eq!(
            p.step_note(&f.ctx, &spec).as_deref(),
            Some("local changes, not pulled")
        );
        let lat = p.latest(&f.ctx, std::slice::from_ref(&spec)).unwrap();
        assert!(lat.is_empty(), "{lat:?}");
        // Built as it is: nothing new since the build, so nothing stale.
        assert_eq!(p.stale_reason(&f.ctx, &spec), None);
        // More edits since the build make it stale.
        std::fs::write(f.dst.join("f"), "my edit again").unwrap();
        assert!(
            p.stale_reason(&f.ctx, &spec)
                .unwrap()
                .starts_with("uncommitted changes since the build")
        );
    }

    #[test]
    fn a_clone_on_another_branch_is_built_as_it_is() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        git(&f.dst, &["checkout", "-q", "-b", "feature"]);
        f.remote_moves();
        assert!(f.run(&p, OpKind::Upgrade, &o).unwrap().success);
        assert_eq!(git(&f.dst, &["branch", "--show-current"]), "feature");
        assert_eq!(f.head(), f.second);
        assert!(f.log_text().contains("is on feature"), "{}", f.log_text());
        assert_eq!(
            p.step_note(&f.ctx, &f.spec(&o)).as_deref(),
            Some("on branch feature, not pulled")
        );
    }

    #[test]
    fn diverged_branch_fails_and_leaves_the_clone_unchanged() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        std::fs::write(f.dst.join("local"), "x").unwrap();
        git(&f.dst, &["add", "local"]);
        git(&f.dst, &["commit", "-q", "-m", "mine"]);
        let mine = f.head();
        f.remote_moves();
        let receipt = f.receipt();
        let out = f.run(&p, OpKind::Upgrade, &o).unwrap();
        assert!(!out.success);
        assert!(out.log.is_some());
        assert_eq!(f.head(), mine);
        assert_eq!(f.builds(), 1);
        assert_eq!(f.receipt(), receipt);
        assert!(f.log_text().contains("ff"), "{}", f.log_text());
    }

    #[test]
    fn local_commit_makes_it_stale_and_rebuilds_without_pulling() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        let spec = f.spec(&o);
        assert_eq!(p.stale_reason(&f.ctx, &spec), None);
        std::fs::write(f.dst.join("local"), "x").unwrap();
        git(&f.dst, &["add", "local"]);
        git(&f.dst, &["commit", "-q", "-m", "mine"]);
        let mine = f.head();
        let why = p.stale_reason(&f.ctx, &spec).unwrap();
        assert_eq!(
            why,
            format!("HEAD {} differs from built {}", &mine[..7], &f.second[..7])
        );
        // Remote moved too: the clone is clean on its branch, so it would be pulled (and the
        // diverged pull fails); with only the local commit the rebuild records the new HEAD.
        assert!(f.run(&p, OpKind::Upgrade, &o).unwrap().success);
        assert_eq!(p.installed(&f.ctx).unwrap()["app"].version, mine[..7]);
        assert_eq!(p.stale_reason(&f.ctx, &spec), None);
    }

    #[test]
    fn remote_moved_is_outdated_only_when_the_clone_would_be_pulled() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        let third = f.remote_moves();
        let lat = p.latest(&f.ctx, std::slice::from_ref(&f.spec(&o))).unwrap();
        assert_eq!(lat["app"].version, third);
        let offline = Ctx {
            offline: true,
            ..f.ctx.clone()
        };
        assert!(p.latest(&offline, &[f.spec(&o)]).unwrap().is_empty());
    }

    #[test]
    fn latest_asks_ls_remote_for_the_branch_head() {
        let rec = Arc::new(RecordingRunner::new());
        rec.on(
            &["/g/git", "ls-remote"],
            dots_providers::Output::ok(
                "7b6249b0000000000000000000000000000000aa\trefs/heads/master\n",
            ),
        );
        let ctx = Ctx {
            runner: rec.clone(),
            ..Ctx::default()
        };
        let p = GitProvider::with_bin("/g/git")
            .repo("app", "https://x/app.git", "/nowhere")
            .working_copy(
                "app",
                GitOpts {
                    branch: Some("master".into()),
                    ..GitOpts::default()
                },
            );
        let lat = p.latest(&ctx, &[Spec::new("app")]).unwrap();
        assert!(lat["app"].version.starts_with("7b6249b"));
        assert_eq!(
            rec.lines(),
            ["/g/git ls-remote https://x/app.git refs/heads/master"]
        );
    }

    #[test]
    fn build_failure_links_the_log_and_keeps_the_receipt() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        let receipt = f.receipt();
        f.remote_moves();
        let broken = GitOpts {
            build: Some("echo nope >&2; exit 3".into()),
            ..o.clone()
        };
        let p2 = f.provider(broken.clone());
        let out = f.run(&p2, OpKind::Upgrade, &broken).unwrap();
        assert!(!out.success);
        assert!(out.log.unwrap().ends_with("app.build.log"));
        assert!(f.log_text().contains("nope"));
        assert_eq!(f.receipt(), receipt);
        assert_eq!(p.installed(&f.ctx).unwrap()["app"].version, f.second[..7]);
    }

    #[test]
    fn failed_check_leaves_no_receipt() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = GitOpts {
            check: Some("false".into()),
            ..f.opts()
        };
        let p = f.provider(o.clone());
        let err = f.run(&p, OpKind::Install, &o).unwrap_err();
        assert!(
            matches!(
                &err,
                ProviderError::Coded {
                    code: "check-failed-after-install",
                    ..
                }
            ),
            "{err}"
        );
        assert_eq!(f.receipt(), "");
        assert!(p.installed(&f.ctx).unwrap().is_empty());
    }

    #[test]
    fn existing_clone_of_the_url_is_adopted_and_only_built() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        git(&f.root, &["clone", "-q", f.url(), f.dst.to_str().unwrap()]);
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        assert_eq!(f.builds(), 1);
        assert_eq!(f.head(), f.second);
        assert!(f.log_text().contains("already a clone"));
        assert_eq!(p.installed(&f.ctx).unwrap()["app"].version, f.second[..7]);
    }

    #[test]
    fn existing_clone_behind_its_branch_is_pulled_before_the_build() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        git(&f.root, &["clone", "-q", f.url(), f.dst.to_str().unwrap()]);
        let third = f.remote_moves();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        assert_eq!(f.head(), third);
        assert_eq!(f.builds(), 1);
        assert_eq!(p.installed(&f.ctx).unwrap()["app"].version, third[..7]);
    }

    #[test]
    fn existing_clone_with_local_edits_is_built_as_it_is() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        git(&f.root, &["clone", "-q", f.url(), f.dst.to_str().unwrap()]);
        std::fs::write(f.dst.join("f"), "my edit").unwrap();
        f.remote_moves();
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        assert_eq!(f.head(), f.second);
        assert_eq!(std::fs::read_to_string(f.dst.join("f")).unwrap(), "my edit");
        assert!(
            f.log_text().contains("building it as is"),
            "{}",
            f.log_text()
        );
        assert_eq!(f.builds(), 1);
    }

    #[test]
    fn folder_holding_something_else_is_refused_untouched() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        // A clone of another repository.
        let other = f.root.join("other.git");
        git(&f.root, &["init", "--bare", "-q", other.to_str().unwrap()]);
        git(
            &f.root,
            &[
                "clone",
                "-q",
                other.to_str().unwrap(),
                f.dst.to_str().unwrap(),
            ],
        );
        std::fs::write(f.dst.join("mine"), "keep").unwrap();
        let o = f.opts();
        let p = f.provider(o.clone());
        let err = f.run(&p, OpKind::Install, &o).unwrap_err().to_string();
        assert!(err.contains(f.dst.to_str().unwrap()), "{err}");
        assert!(err.contains("other.git"), "{err}");
        assert_eq!(f.builds(), 0);
        assert_eq!(std::fs::read_to_string(f.dst.join("mine")).unwrap(), "keep");
        // A plain folder is refused the same way; the plain clone path too.
        let plain = f.root.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(plain.join("x"), "x").unwrap();
        let q = GitProvider::for_ctx(&f.ctx).repo("app", f.url(), &plain);
        let op = Op {
            kind: OpKind::Install,
            spec: Spec::new("app"),
            version: None,
        };
        let a = q.plan(&[op]).unwrap().remove(0);
        let err = q.exec(&f.ctx, &a).unwrap_err().to_string();
        assert!(err.contains(plain.to_str().unwrap()), "{err}");
        assert!(plain.join("x").is_file());
    }

    #[test]
    fn uninstall_runs_the_declared_command_and_keeps_the_clone() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = GitOpts {
            uninstall: Some(format!("rm -f '{}'", f.marker.display())),
            ..f.opts()
        };
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        assert!(f.marker.is_file());
        let mut spec = f.spec(&o);
        spec = spec.opt("uninstall", o.uninstall.as_deref().unwrap());
        let a = p
            .plan(&[Op {
                kind: OpKind::Remove,
                spec,
                version: None,
            }])
            .unwrap()
            .remove(0);
        assert!(p.exec(&f.ctx, &a).unwrap().success);
        assert!(!f.marker.exists());
        assert!(f.dst.join(".git").exists(), "the clone stays");
        assert!(p.installed(&f.ctx).unwrap().is_empty());
        // Without `uninstall` the old error stays.
        let q = f.provider(f.opts());
        let err = q
            .plan(&[Op {
                kind: OpKind::Remove,
                spec: f.spec(&f.opts()),
                version: None,
            }])
            .unwrap_err();
        assert!(err.to_string().contains("cannot uninstall"));
    }

    #[test]
    fn a_locked_rev_is_never_checked_out_into_a_working_copy() {
        let f = Fx::new();
        let o = f.opts();
        let p = GitProvider::with_bin("/g/git")
            .repo("app", "https://x/app.git", "/d")
            .working_copy("app", o.clone());
        let a = p
            .plan(&[Op {
                kind: OpKind::Install,
                spec: f.spec(&o),
                version: Some("4f67db6".into()),
            }])
            .unwrap();
        let text = a[0].argv.join(" ");
        assert!(
            !text.contains("4f67db6") && !text.contains("checkout --detach"),
            "{text}"
        );
    }

    // ---------------------------------------------------------------- min_rev

    /// An installed build at `second`, and a provider that declares `min_rev`.
    fn with_min_rev(f: &Fx, min_rev: &str) -> (GitProvider, GitOpts) {
        let o = f.opts();
        let p = f.provider(o.clone());
        assert!(f.run(&p, OpKind::Install, &o).unwrap().success);
        let o = GitOpts {
            min_rev: Some(min_rev.to_string()),
            ..o
        };
        (f.provider(o.clone()), o)
    }

    #[test]
    fn min_rev_build_is_behind() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        assert!(
            f.run(&f.provider(o.clone()), OpKind::Install, &o)
                .unwrap()
                .success
        );
        let third = f.remote_moves();
        let o = GitOpts {
            min_rev: Some(third[..7].to_string()),
            ..o
        };
        let p = f.provider(o.clone());
        // The clone does not have `third` yet: the plan fetches before deciding.
        assert_eq!(
            p.stale_reason(&f.ctx, &f.spec(&o)).unwrap(),
            format!(
                "built {} is older than min_rev {}",
                &f.second[..7],
                &third[..7]
            )
        );
        // Clean and on its branch: the upgrade fast-forwards and builds.
        assert!(f.run(&p, OpKind::Upgrade, &o).unwrap().success);
        assert_eq!(f.head(), third);
        assert_eq!(f.builds(), 2);
        assert_eq!(
            p.installed(&f.ctx).unwrap()["app"].source.as_deref(),
            Some(third.as_str())
        );
        assert_eq!(p.stale_reason(&f.ctx, &f.spec(&o)), None);
    }

    #[test]
    fn min_rev_build_is_ahead() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let first = git(&f.root.join("work"), &["rev-parse", "HEAD~1"]);
        let (p, o) = with_min_rev(&f, &first[..7]);
        assert_eq!(p.stale_reason(&f.ctx, &f.spec(&o)), None);
        // Equal counts as satisfied too.
        let (p, o) = (
            f.provider(GitOpts {
                min_rev: Some(f.second.clone()),
                ..o
            }),
            f.opts(),
        );
        assert_eq!(p.stale_reason(&f.ctx, &f.spec(&o)), None);
    }

    #[test]
    fn min_rev_behind_with_local_changes_fails_and_leaves_the_clone() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        assert!(
            f.run(&f.provider(o.clone()), OpKind::Install, &o)
                .unwrap()
                .success
        );
        let third = f.remote_moves();
        let o = GitOpts {
            min_rev: Some(third[..7].to_string()),
            ..o
        };
        let p = f.provider(o.clone());
        std::fs::write(f.dst.join("f"), "my edit").unwrap();
        assert_eq!(
            p.stale_reason(&f.ctx, &f.spec(&o)).unwrap(),
            format!(
                "built {} is older than min_rev {}; local changes, not pulled",
                &f.second[..7],
                &third[..7]
            )
        );
        match f.run(&p, OpKind::Upgrade, &o) {
            Err(ProviderError::Coded { code, message, .. }) => {
                assert_eq!(code, "min-rev-not-reached");
                assert!(message.starts_with("app: "), "{message}");
                assert!(message.contains(&third[..7]), "{message}");
                assert!(message.contains("local changes, not pulled"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(f.head(), f.second);
        assert_eq!(std::fs::read_to_string(f.dst.join("f")).unwrap(), "my edit");
        assert_eq!(f.builds(), 1, "the clone must not be built");
    }

    #[test]
    fn min_rev_branch_tip_does_not_contain_the_minimum() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let o = f.opts();
        assert!(
            f.run(&f.provider(o.clone()), OpKind::Install, &o)
                .unwrap()
                .success
        );
        // A commit on another branch: `main` never contains it.
        let work = f.root.join("work");
        git(&work, &["checkout", "-q", "-b", "side", "HEAD~1"]);
        std::fs::write(work.join("s"), "side").unwrap();
        git(&work, &["add", "s"]);
        git(&work, &["commit", "-q", "-m", "side"]);
        let side = git(&work, &["rev-parse", "HEAD"]);
        git(&work, &["push", "-q", f.url(), "side"]);
        f.remote_moves_on_main();
        let o = GitOpts {
            min_rev: Some(side[..7].to_string()),
            ..o
        };
        let p = f.provider(o.clone());
        assert_eq!(
            p.stale_reason(&f.ctx, &f.spec(&o)).unwrap(),
            format!(
                "built {} has diverged from min_rev {}",
                &f.second[..7],
                &side[..7]
            )
        );
        match f.run(&p, OpKind::Upgrade, &o) {
            Err(ProviderError::Coded { code, message, .. }) => {
                assert_eq!(code, "min-rev-not-reached");
                let tip = f.head();
                assert_eq!(
                    message,
                    format!(
                        "app: reached {}, which does not contain min_rev {}",
                        &tip[..7],
                        &side[..7]
                    )
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn min_rev_unknown_commit_warns_and_changes_nothing() {
        if !have_git() {
            return;
        }
        let f = Fx::new();
        let (p, o) = with_min_rev(&f, "1234567");
        git(
            &f.dst,
            &[
                "remote",
                "set-url",
                "origin",
                f.root.join("gone").to_str().unwrap(),
            ],
        );
        assert_eq!(p.stale_reason(&f.ctx, &f.spec(&o)), None);
        let w = dots_providers::take_min_rev_unchecked();
        let w = w
            .iter()
            .find(|w| w.package == "app" && w.min_rev == "1234567")
            .unwrap_or_else(|| panic!("{w:?}"));
        assert!(w.reason.contains("fetch failed"), "{w:?}");
        assert_eq!(f.builds(), 1);
    }
}
