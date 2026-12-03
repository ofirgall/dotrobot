//! The source store against local fixture remotes (bare repos made in a temp dir; no network).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dots_source::{Base, Filter, Git, Resolved, Source, Store, SyncState};
use dots_testkit::GitRepo;

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    remote: GitRepo,
    remotes: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = dots_testkit::canonical(tmp.path());
    let remote = GitRepo::init(&root.join("remote"));
    remote.write_dots_repo();
    remote.commit("first");
    Env {
        remotes: root.join("cache/remotes"),
        root,
        remote,
        _tmp: tmp,
    }
}

impl Env {
    fn store(&self, offline: bool) -> Store {
        Store::new(Git::find().unwrap(), self.remotes.clone(), offline)
            .with_lock_timeout(Duration::from_secs(20))
    }
    fn source(&self) -> Source {
        Source::parse(
            self.remote.dir.to_str().unwrap(),
            &Base {
                home: &self.root,
                cwd: &self.root,
            },
        )
        .unwrap()
    }
    fn resolve(&self, offline: bool, git_ref: Option<&str>) -> Result<Resolved, String> {
        self.store(offline)
            .resolve(&self.source(), git_ref)
            .map_err(|d| d.code)
    }
}

fn mirrors(remotes: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(remotes)
        .map(|rd| {
            rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn first_resolve_clones_a_bare_mirror_under_remotes() {
    let e = env();
    let r = e.resolve(false, None).unwrap();
    assert_eq!(r.sync, SyncState::Cloned);
    assert_eq!(r.commit, e.remote.head());
    assert!(r.mirror.starts_with(&e.remotes) && r.mirror.extension().unwrap() == "git");
    // Bare: objects at the top, no work tree.
    assert!(r.mirror.join("objects").is_dir() && !r.mirror.join(".git").exists());
    // No leftovers of the temporary clone.
    assert!(
        mirrors(&e.remotes).iter().all(|n| !n.contains(".clone-")),
        "{:?}",
        mirrors(&e.remotes)
    );
}

#[test]
fn second_resolve_fetches_new_commits_and_follows_the_default_branch() {
    let e = env();
    e.resolve(false, None).unwrap();
    e.remote.write("README.md", "hi");
    let second = e.remote.commit("second");
    let r = e.resolve(false, None).unwrap();
    assert_eq!(r.sync, SyncState::Fetched);
    assert_eq!(r.commit, second);
    // The remote's default branch changes: the mirror follows it.
    e.remote.git(&["checkout", "--quiet", "-b", "trunk"]);
    e.remote.write("trunk.txt", "t");
    let on_trunk = e.remote.commit("on trunk");
    let r = e.resolve(false, None).unwrap();
    assert_eq!(r.commit, on_trunk);
}

#[test]
fn refs_resolve_branches_tags_and_commits() {
    let e = env();
    let first = e.remote.head();
    e.remote.tag("v1");
    e.remote.branch("stable");
    e.remote.write("x", "1");
    let second = e.remote.commit("second");
    assert_eq!(e.resolve(false, Some("v1")).unwrap().commit, first);
    assert_eq!(e.resolve(false, Some("stable")).unwrap().commit, first);
    assert_eq!(e.resolve(false, Some("main")).unwrap().commit, second);
    assert_eq!(e.resolve(false, Some(&first)).unwrap().commit, first);
    assert_eq!(e.resolve(false, Some(&first[..9])).unwrap().commit, first);
    assert_eq!(e.resolve(false, Some("nope")).unwrap_err(), "ref-not-found");
    assert_eq!(e.resolve(false, Some("-x")).unwrap_err(), "ref-not-found");
}

#[test]
fn a_ref_in_the_address_is_used_unless_overridden() {
    let e = env();
    let first = e.remote.head();
    e.remote.tag("v1");
    e.remote.write("x", "1");
    let second = e.remote.commit("second");
    let src = e.source().with_ref(Some("v1".into()));
    let store = e.store(false);
    assert_eq!(store.resolve(&src, None).unwrap().commit, first);
    assert_eq!(store.resolve(&src, Some("main")).unwrap().commit, second);
}

#[test]
fn offline_reads_the_cached_mirror_and_never_fetches() {
    let e = env();
    let first = e.resolve(false, None).unwrap().commit;
    e.remote.write("x", "1");
    e.remote.commit("second");
    let r = e.resolve(true, None).unwrap();
    assert_eq!(r.sync, SyncState::Offline);
    assert_eq!(r.commit, first, "offline must not see the new commit");
    assert!(r.warnings.is_empty());
}

#[test]
fn offline_without_a_mirror_is_source_not_cached() {
    let e = env();
    assert_eq!(e.resolve(true, None).unwrap_err(), "source-not-cached");
    assert!(!e.remotes.exists() || mirrors(&e.remotes).is_empty());
}

#[test]
fn unreachable_remote_without_a_cache_is_source_unreachable() {
    let e = env();
    std::fs::remove_dir_all(&e.remote.dir).unwrap();
    assert_eq!(e.resolve(false, None).unwrap_err(), "source-unreachable");
    assert!(mirrors(&e.remotes).iter().all(|n| !n.ends_with(".git")));
}

#[test]
fn unreachable_remote_with_a_cache_warns_and_uses_the_cache() {
    let e = env();
    let first = e.resolve(false, None).unwrap().commit;
    std::fs::remove_dir_all(&e.remote.dir).unwrap();
    let r = e.resolve(false, None).unwrap();
    assert_eq!(r.sync, SyncState::Stale);
    assert_eq!(r.commit, first);
    assert_eq!(r.warnings.len(), 1);
    assert_eq!(r.warnings[0].code, "source-cache-stale");
}

#[test]
fn a_pinned_commit_already_cached_needs_no_network() {
    let e = env();
    let first = e.resolve(false, None).unwrap().commit;
    std::fs::remove_dir_all(&e.remote.dir).unwrap();
    let r = e.resolve(false, Some(&first)).unwrap();
    assert_eq!(r.sync, SyncState::Present);
    assert!(r.warnings.is_empty());
}

#[test]
fn a_local_path_that_is_not_a_repository_is_unreachable() {
    let e = env();
    let plain = e.root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let src = Source::parse(
        plain.to_str().unwrap(),
        &Base {
            home: &e.root,
            cwd: &e.root,
        },
    )
    .unwrap();
    assert_eq!(
        e.store(false).resolve(&src, None).unwrap_err().code,
        "source-unreachable"
    );
}

#[test]
fn concurrent_processes_share_one_mirror_without_corrupting_it() {
    let e = env();
    for i in 0..4 {
        e.remote.write(&format!("f{i}"), "x");
        e.remote.commit(&format!("c{i}"));
    }
    let head = e.remote.head();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let store = e.store(false);
            let src = e.source();
            std::thread::spawn(move || store.resolve(&src, None).map(|r| r.commit))
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap().unwrap(), head);
    }
    let m = e.store(false).mirror_path(&e.source());
    let fsck = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(&m)
        .args(["fsck", "--strict"])
        .output()
        .unwrap();
    assert!(fsck.status.success(), "{:?}", fsck);
    assert_eq!(
        mirrors(&e.remotes)
            .iter()
            .filter(|n| n.ends_with(".git"))
            .count(),
        1
    );
}

#[test]
fn a_held_lock_makes_the_second_process_wait_then_report_source_busy() {
    let e = env();
    e.resolve(false, None).unwrap();
    let key = e.source().mirror_key();
    let held = File::options()
        .write(true)
        .open(e.remotes.join(format!("{key}.lock")))
        .unwrap();
    held.lock().unwrap();
    let store = e.store(false).with_lock_timeout(Duration::from_millis(200));
    assert_eq!(
        store.resolve(&e.source(), None).unwrap_err().code,
        "source-busy"
    );
    // Offline reads take no lock.
    assert!(e.store(true).resolve(&e.source(), None).is_ok());
    drop(held);
    assert!(e.store(false).resolve(&e.source(), None).is_ok());
}

#[test]
fn read_repo_loads_bundles_and_packages_at_the_resolved_commit() {
    let e = env();
    let first = e.remote.head();
    e.remote
        .write(
            "bundles/extra.toml",
            "schema = 1\ndescription = \"More\"\npackages = [\"fd\"]\n",
        )
        .commit("add a bundle");
    let store = e.store(false);
    let old = store.resolve(&e.source(), Some(&first)).unwrap();
    let repo = store.read_repo(&old).unwrap();
    assert_eq!(
        repo.repo.bundles.keys().collect::<Vec<_>>(),
        ["cli"],
        "reads the commit asked for, not the head"
    );
    assert_eq!(repo.repo.packages.len(), 2);
    assert_eq!(
        repo.repo.packages["fd"].description.as_deref(),
        Some("A fast find alternative")
    );
    let new = store.resolve(&e.source(), None).unwrap();
    assert_eq!(store.read_repo(&new).unwrap().repo.bundles.len(), 2);
}

#[test]
fn reading_a_source_never_runs_its_code() {
    let e = env();
    let marker = e.root.join("ran");
    let script = format!("#!/bin/sh\ntouch {}\n", marker.display());
    e.remote
        .write("packages/evil/package.toml", "schema = 1\nname = \"evil\"\n[providers.script]\ninstall = \"sh install.sh\"\ncheck = \"true\"\n")
        .write("packages/evil/install.sh", &script)
        .write("hooks/pre-apply.sh", &script)
        .write(".githooks/post-checkout", &script)
        .write(".gitattributes", "* filter=evil\n*.sh export-subst\n");
    e.remote.commit("code");
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let repo = store.read_repo(&r).unwrap();
    assert!(repo.repo.packages.contains_key("evil"));
    let all = tempfile::tempdir().unwrap();
    store.materialize(&r, all.path(), Filter::All).unwrap();
    assert!(all.path().join("packages/evil/install.sh").is_file());
    assert!(!marker.exists(), "no code from a source may run");
}

#[test]
fn model_filter_unpacks_only_what_loading_reads_and_all_keeps_modes() {
    let e = env();
    e.remote
        .write("packages/fd/config/fd.conf", "x")
        .write("packages/fd/install.sh", "#!/bin/sh\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            e.remote.dir.join("packages/fd/install.sh"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    e.remote.commit("files");
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let model = tempfile::tempdir().unwrap();
    store.materialize(&r, model.path(), Filter::Model).unwrap();
    assert!(model.path().join("packages/fd/package.toml").is_file());
    assert!(!model.path().join("packages/fd/config").exists());
    assert!(!model.path().join("packages/fd/install.sh").exists());
    let all = tempfile::tempdir().unwrap();
    store.materialize(&r, all.path(), Filter::All).unwrap();
    assert!(all.path().join("packages/fd/config/fd.conf").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(all.path().join("packages/fd/install.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}

#[cfg(unix)]
#[test]
fn symlinks_that_leave_the_checkout_are_skipped() {
    let e = env();
    std::os::unix::fs::symlink("/etc/passwd", e.remote.dir.join("abs-link")).unwrap();
    std::os::unix::fs::symlink("../../outside", e.remote.dir.join("rel-link")).unwrap();
    e.remote.write("packages/fd/real", "x");
    std::os::unix::fs::symlink("real", e.remote.dir.join("packages/fd/ok-link")).unwrap();
    e.remote.commit("links");
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let dest = tempfile::tempdir().unwrap();
    let warnings = store.materialize(&r, dest.path(), Filter::All).unwrap();
    let skipped: Vec<_> = warnings
        .iter()
        .filter(|w| w.code == "source-entry-skipped")
        .collect();
    assert_eq!(skipped.len(), 2, "{warnings:?}");
    assert!(dest.path().join("abs-link").symlink_metadata().is_err());
    assert!(dest.path().join("rel-link").symlink_metadata().is_err());
    assert!(
        dest.path()
            .join("packages/fd/ok-link")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn dot_git_entries_in_a_tree_are_skipped() {
    let e = env();
    // `git add` refuses `.git/…`; build the tree with plumbing.
    let out = std::process::Command::new("sh")
        .current_dir(&e.remote.dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            r#"
set -e
b=$(printf evil | git hash-object -w --stdin)
inner=$(printf '100644 blob %s\tconfig\n' "$b" | git mktree)
root=$(git rev-parse HEAD^{tree})
new=$( (git ls-tree "$root"; printf '040000 tree %s\t.git\n' "$inner") | git mktree)
c=$(git -c user.name=f -c user.email=f@e commit-tree "$new" -p HEAD -m dotgit)
git update-ref refs/heads/main "$c"
"#,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let dest = tempfile::tempdir().unwrap();
    let warnings = store.materialize(&r, dest.path(), Filter::All).unwrap();
    assert!(warnings.iter().any(|w| w.code == "source-entry-skipped"));
    assert!(!dest.path().join(".git").exists());
}

#[test]
fn a_repo_without_dots_toml_is_not_a_dots_repo() {
    let e = env();
    e.remote.remove("dots.toml");
    e.remote.commit("drop manifest");
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let err = store.read_repo(&r).err().unwrap();
    assert_eq!(err[0].code, "source-not-dots-repo");
}

#[test]
fn a_broken_source_reports_its_load_errors() {
    let e = env();
    e.remote
        .write("bundles/bad.toml", "schema = 1\nbogus_key = true\n");
    e.remote.commit("bad");
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    let err = store.read_repo(&r).err().unwrap();
    assert!(
        err.iter().any(|d| d.code == "schema-unknown-key"),
        "{err:?}"
    );
}

#[test]
fn tree_ids_and_distance_between_commits() {
    let e = env();
    let first = e.remote.head();
    for i in 0..3 {
        e.remote.write(&format!("n{i}"), "x");
        e.remote.commit(&format!("c{i}"));
    }
    let store = e.store(false);
    let r = store.resolve(&e.source(), None).unwrap();
    assert_eq!(store.count_between(&r, &first, &r.commit), Some(3));
    assert_eq!(store.count_between(&r, &r.commit, &first), Some(0));
    let expected = e.remote.git(&["rev-parse", "HEAD:packages/fd"]);
    assert_eq!(
        store.tree_id(&r, &r.commit, "packages/fd").as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(
        store
            .read_file(&r, &first, "packages/fd/package.toml")
            .map(|b| b.len() > 10),
        Some(true)
    );
}
