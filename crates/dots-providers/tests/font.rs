//! The font provider in a sandbox: tempdir home and state, a recording runner as the fake
//! `fc-cache` and `reg`. Nothing touches the real home or registry.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_providers::font::{ArchiveFonts, FontProvider, LIST_SEP};
use dots_providers::{Cmd, Ctx, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn install(spec: Spec, version: Option<&str>) -> Op {
    Op {
        kind: OpKind::Install,
        spec,
        version: version.map(str::to_string),
    }
}

struct Sandbox {
    root: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Sandbox {
            root: tempfile::tempdir().unwrap(),
        }
    }
    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }
    fn pkg(&self, name: &str, files: &[&str]) -> Spec {
        let dir = self.root.path().join("pkgs").join(name);
        for f in files {
            write(&dir.join("fonts").join(f), &format!("{name}/{f}"));
        }
        Spec::new(name)
            .opt("src", "fonts")
            .opt("pkg_dir", &dir.to_string_lossy())
    }
    fn ctx(&self, runner: Arc<dyn Runner>) -> Ctx {
        let mut ctx = Ctx {
            runner,
            home: self.home(),
            state_dir: self.root.path().join("state"),
            log_dir: self.root.path().join("state/logs/run-1"),
            cache_dir: self.root.path().join("cache"),
            ..Ctx::default()
        };
        ctx.env
            .insert("DOTS_SYSTEM_TOOLS".into(), "/fake-tools".into());
        ctx
    }
}

fn run_ops(p: &FontProvider, ctx: &Ctx, ops: &[Op]) -> Vec<Result<dots_providers::Outcome>> {
    p.plan(ops)
        .unwrap()
        .iter()
        .map(|a| p.exec(ctx, a))
        .collect()
}

/// Records commands and, for each, how many font files existed when it ran.
#[derive(Debug)]
struct Probe {
    dir: PathBuf,
    seen: Mutex<Vec<(String, usize)>>,
}

fn count_files(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() { count_files(&p) } else { 1 }
        })
        .sum()
}

impl Runner for Probe {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        self.seen
            .lock()
            .unwrap()
            .push((cmd.line(), count_files(&self.dir)));
        Ok(Output::ok(""))
    }
}

#[test]
fn three_fonts_run_fc_cache_once_after_the_last_file() {
    let sb = Sandbox::new();
    let probe = Arc::new(Probe {
        dir: sb.home().join(".local/share/fonts/dots"),
        seen: Mutex::default(),
    });
    let ctx = sb.ctx(probe.clone());
    let p = FontProvider::new().with_os("linux");
    let ops = vec![
        install(
            sb.pkg("font-a", &["A-Regular.ttf", "A-Bold.ttf"]),
            Some("1.0"),
        ),
        install(sb.pkg("font-b", &["B.otf"]), Some("2.0")),
        install(sb.pkg("font-c", &["C.ttf", "notes.txt"]), None),
    ];
    let actions = p.plan(&ops).unwrap();
    assert_eq!(actions.len(), 1, "three installs are one batched action");
    for r in run_ops(&p, &ctx, &ops) {
        assert!(r.unwrap().success);
    }
    let seen = probe.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0], ("/fake-tools/fc-cache -f".to_string(), 4));
    // Files are owned under fonts/dots/<pkg>/; the txt did not match the default globs.
    assert!(
        sb.home()
            .join(".local/share/fonts/dots/font-a/A-Bold.ttf")
            .is_file()
    );
    assert!(
        !sb.home()
            .join(".local/share/fonts/dots/font-c/notes.txt")
            .exists()
    );
    let inst = p.installed(&ctx).unwrap();
    assert_eq!(inst["font-a"].version, "1.0");
    assert_eq!(inst.len(), 3);
}

#[test]
fn a_font_file_deleted_by_hand_is_missing_without_any_process() {
    let sb = Sandbox::new();
    let rec = Arc::new(RecordingRunner::new());
    let ctx = sb.ctx(rec.clone());
    let p = FontProvider::new().with_os("linux");
    let ops = [install(sb.pkg("font-a", &["A.ttf", "B.ttf"]), Some("1"))];
    run_ops(&p, &ctx, &ops);
    assert!(p.installed(&ctx).unwrap().contains_key("font-a"));
    rec.clear();
    std::fs::remove_file(sb.home().join(".local/share/fonts/dots/font-a/B.ttf")).unwrap();
    let inst = p.installed(&ctx).unwrap();
    assert!(!inst.contains_key("font-a"));
    assert_eq!(rec.count(), 0, "installed() ran {:?}", rec.lines());
}

#[test]
fn macos_places_files_in_library_fonts_without_a_cache_refresh() {
    let sb = Sandbox::new();
    let rec = Arc::new(RecordingRunner::new());
    let ctx = sb.ctx(rec.clone());
    let p = FontProvider::new().with_os("macos");
    run_ops(&p, &ctx, &[install(sb.pkg("font-a", &["A.ttf"]), None)]);
    assert!(sb.home().join("Library/Fonts/A.ttf").is_file());
    assert_eq!(rec.count(), 0);
    // Remove deletes exactly what was placed, and leaves the user's own fonts.
    write(&sb.home().join("Library/Fonts/Mine.ttf"), "mine");
    let rm = Op {
        kind: OpKind::Remove,
        spec: Spec::new("font-a"),
        version: None,
    };
    run_ops(&p, &ctx, &[rm]);
    assert!(!sb.home().join("Library/Fonts/A.ttf").exists());
    assert!(sb.home().join("Library/Fonts/Mine.ttf").is_file());
    assert!(p.installed(&ctx).unwrap().is_empty());
}

#[test]
fn macos_refuses_to_overwrite_a_foreign_font() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = FontProvider::new().with_os("macos");
    write(&sb.home().join("Library/Fonts/A.ttf"), "someone else's");
    let r = run_ops(&p, &ctx, &[install(sb.pkg("font-a", &["A.ttf"]), None)]);
    assert!(r[0].is_err());
    assert_eq!(
        std::fs::read_to_string(sb.home().join("Library/Fonts/A.ttf")).unwrap(),
        "someone else's"
    );
}

#[test]
fn windows_writes_and_removes_owned_registry_values() {
    let sb = Sandbox::new();
    let rec = Arc::new(RecordingRunner::new());
    let mut ctx = sb.ctx(rec.clone());
    let local = sb.root.path().join("local");
    ctx.env
        .insert("LOCALAPPDATA".into(), local.to_string_lossy().into_owned());
    let p = FontProvider::new().with_os("windows");
    run_ops(
        &p,
        &ctx,
        &[install(sb.pkg("font-a", &["A.ttf", "B.otf"]), Some("1"))],
    );
    let dir = local.join("Microsoft/Windows/Fonts");
    assert!(dir.join("A.ttf").is_file() && dir.join("B.otf").is_file());
    let lines = rec.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("/fake-tools/reg add HKCU\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts /v A (TrueType) /t REG_SZ /d "));
    assert!(lines[1].contains("/v B (OpenType)"));
    rec.clear();
    let rm = Op {
        kind: OpKind::Remove,
        spec: Spec::new("font-a"),
        version: None,
    };
    run_ops(&p, &ctx, &[rm]);
    let lines = rec.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| l.contains("reg delete")));
    assert!(!dir.join("A.ttf").exists());
}

#[test]
fn exclude_and_files_globs_select_fonts() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = FontProvider::new().with_os("macos");
    let spec = sb
        .pkg(
            "cc",
            &[
                "CaskaydiaCove-Regular.ttf",
                "CaskaydiaCove-Italic.ttf",
                "x/Other.otf",
            ],
        )
        .opt("files", &format!("*.ttf{LIST_SEP}*.otf"))
        .opt("exclude", "*Italic*");
    run_ops(&p, &ctx, &[install(spec, None)]);
    let fonts = sb.home().join("Library/Fonts");
    assert!(fonts.join("CaskaydiaCove-Regular.ttf").is_file());
    assert!(fonts.join("Other.otf").is_file());
    assert!(!fonts.join("CaskaydiaCove-Italic.ttf").exists());
}

#[test]
fn upgrade_drops_files_the_new_version_no_longer_ships() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = FontProvider::new().with_os("linux");
    let spec = sb.pkg("f", &["A.ttf", "B.ttf"]);
    run_ops(&p, &ctx, &[install(spec.clone(), Some("1"))]);
    let src_dir = sb.root.path().join("pkgs/f/fonts");
    // The package changed on disk: stale until upgraded.
    assert_eq!(p.stale_reason(&ctx, &spec), None);
    std::fs::remove_file(src_dir.join("B.ttf")).unwrap();
    write(&src_dir.join("C.ttf"), "c");
    assert_eq!(
        p.stale_reason(&ctx, &spec).as_deref(),
        Some("font files changed")
    );
    let up = Op {
        kind: OpKind::Upgrade,
        spec,
        version: Some("2".into()),
    };
    run_ops(&p, &ctx, &[up]);
    let d = sb.home().join(".local/share/fonts/dots/f");
    assert!(d.join("A.ttf").is_file() && d.join("C.ttf").is_file());
    assert!(!d.join("B.ttf").exists());
    assert_eq!(p.installed(&ctx).unwrap()["f"].version, "2");
}

#[derive(Debug)]
struct FakeArchive;

impl ArchiveFonts for FakeArchive {
    fn fetch(&self, _ctx: &Ctx, _spec: &Spec, dest: &Path) -> Result<()> {
        write(&dest.join("sub/Z.ttf"), "z");
        write(&dest.join("README.md"), "r");
        Ok(())
    }
}

#[test]
fn archive_sources_go_through_the_seam() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let spec = Spec::new("z").opt("url", "https://example.com/z.zip");
    // Without the archive provider the failure says what to do.
    let p = FontProvider::new().with_os("macos");
    let r = run_ops(&p, &ctx, &[install(spec.clone(), None)]);
    assert!(r[0].as_ref().unwrap_err().to_string().contains("archive"));
    let p = FontProvider::new()
        .with_os("macos")
        .with_archive(Box::new(FakeArchive));
    run_ops(&p, &ctx, &[install(spec, None)]);
    assert!(sb.home().join("Library/Fonts/Z.ttf").is_file());
}

#[test]
fn dry_run_places_nothing() {
    let sb = Sandbox::new();
    let mut ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    ctx.dry_run = true;
    let p = FontProvider::new().with_os("macos");
    run_ops(&p, &ctx, &[install(sb.pkg("a", &["A.ttf"]), None)]);
    assert!(!sb.home().join("Library/Fonts").exists());
}

conformance_test!(font_conforms, {
    let fx = ConformanceFixture::new("present", "absent")
        .exact_version("2.0.0")
        .in_process_exec();
    let root = fx.sandbox_dir().to_path_buf();
    for n in ["present", "absent"] {
        write(&root.join(format!("src/{n}/{n}.ttf")), n);
    }
    let src = |n: &str| root.join(format!("src/{n}")).to_string_lossy().into_owned();
    let p = FontProvider::new()
        .package("present", &[("src", &src("present"))])
        .package("absent", &[("src", &src("absent"))]);
    let ctx = fx.ctx();
    for a in p
        .plan(&[install(Spec::new("present"), Some("1.0.0"))])
        .unwrap()
    {
        assert!(p.exec(&ctx, &a).unwrap().success);
    }
    (p, fx)
});
