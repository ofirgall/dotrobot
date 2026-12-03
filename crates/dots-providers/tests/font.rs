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
    assert_eq!(seen[0], (format!("{} -f", fake_tool("fc-cache")), 4));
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
    assert!(lines[0].starts_with(&format!(
        "{} add HKCU\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts /v A (TrueType) /t REG_SZ /d ",
        fake_tool("reg")
    )));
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

// ------------------------------------------------------------------ archive sources (real downloader)

mod downloads {
    use super::*;
    use dots_providers::archive::LockPin;
    use dots_providers::font::ArchiveFontDownloads;
    use dots_providers::{Fetcher, ProviderError};
    use sha2::{Digest, Sha256};

    #[derive(Debug, Default)]
    struct FakeNet(Mutex<std::collections::BTreeMap<String, Vec<u8>>>);

    impl Fetcher for FakeNet {
        fn fetch(&self, url: &str) -> Result<Vec<u8>> {
            self.0
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .ok_or_else(|| ProviderError::Other(format!("404 {url}")))
        }
    }

    fn tar_xz(files: &[(&str, &str)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (path, body) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, path, body.as_bytes()).unwrap();
        }
        let raw = tar.into_inner().unwrap();
        let mut out = Vec::new();
        lzma_rs::xz_compress(&mut std::io::Cursor::new(raw), &mut out).unwrap();
        out
    }

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }

    const RELEASE: &str = r#"{"tag_name":"v3.4.0","assets":[
        {"name":"0xProto.tar.xz","browser_download_url":"https://gh.test/0xProto.tar.xz"},
        {"name":"Hack.tar.xz","browser_download_url":"https://gh.test/Hack.tar.xz"}]}"#;

    fn setup(sb: &Sandbox, asset: &[u8]) -> Ctx {
        let net = FakeNet::default();
        {
            let mut m = net.0.lock().unwrap();
            m.insert(
                "https://api.github.com/repos/ryanoasis/nerd-fonts/releases/latest".into(),
                RELEASE.as_bytes().to_vec(),
            );
            m.insert("https://gh.test/0xProto.tar.xz".into(), asset.to_vec());
        }
        let mut ctx = sb.ctx(Arc::new(RecordingRunner::new()));
        ctx.fetcher = Arc::new(net);
        ctx
    }

    fn nerd_spec() -> Spec {
        Spec::new("0xproto-nerd-font")
            .opt("source", "github:ryanoasis/nerd-fonts")
            .opt("asset", "^0xProto\\.tar\\.xz$")
    }

    fn nerd_archive() -> Vec<u8> {
        tar_xz(&[
            ("0xProtoNerdFont-Regular.ttf", "regular"),
            ("0xProtoNerdFont-Bold.ttf", "bold"),
            ("LICENSE", "mit"),
            ("README.md", "readme"),
        ])
    }

    /// A nerd-fonts release: a `.tar.xz` asset of a GitHub release, fonts picked by glob.
    #[test]
    fn a_nerd_font_release_asset_is_installed() {
        let sb = Sandbox::new();
        let archive = nerd_archive();
        let ctx = setup(&sb, &archive);
        let dl = ArchiveFontDownloads::new().with_os("macos");
        let p = FontProvider::new()
            .with_os("macos")
            .with_archive(Box::new(dl.clone()));
        let r = run_ops(&p, &ctx, &[install(nerd_spec(), None)]);
        assert!(r[0].as_ref().unwrap().success, "{r:?}");
        let fonts = sb.home().join("Library/Fonts");
        assert_eq!(
            std::fs::read_to_string(fonts.join("0xProtoNerdFont-Regular.ttf")).unwrap(),
            "regular"
        );
        assert!(fonts.join("0xProtoNerdFont-Bold.ttf").is_file());
        assert!(!fonts.join("LICENSE").exists());
        // What the lock should record, like an archive row.
        let f = &dl.fetched()["0xproto-nerd-font"];
        assert_eq!(f.tag, "v3.4.0");
        assert_eq!(f.url, "https://gh.test/0xProto.tar.xz");
        assert_eq!(f.sha256, sha(&archive));
        // The scratch download directory is gone.
        assert!(!ctx.cache_dir.join("fonts/0xproto-nerd-font.tmp").exists());
    }

    /// `[providers.font] version` selects the release (not the latest) and is recorded.
    #[test]
    fn the_version_key_selects_the_release_to_download() {
        let sb = Sandbox::new();
        let archive = nerd_archive();
        let net = FakeNet::default();
        {
            let mut m = net.0.lock().unwrap();
            m.insert(
                "https://api.github.com/repos/ryanoasis/nerd-fonts/releases/tags/v3.3.0".into(),
                br#"{"tag_name":"v3.3.0","assets":[{"name":"0xProto.tar.xz","browser_download_url":"https://gh.test/old.tar.xz"}]}"#.to_vec(),
            );
            m.insert("https://gh.test/old.tar.xz".into(), archive);
        }
        let mut ctx = sb.ctx(Arc::new(RecordingRunner::new()));
        ctx.fetcher = Arc::new(net);
        let dl = ArchiveFontDownloads::new().with_os("macos");
        let p = FontProvider::new()
            .with_os("macos")
            .with_archive(Box::new(dl.clone()));
        let spec = nerd_spec().opt("version", "3.3.0");
        let r = run_ops(&p, &ctx, &[install(spec, None)]);
        assert!(r[0].as_ref().unwrap().success, "{r:?}");
        assert_eq!(dl.fetched()["0xproto-nerd-font"].tag, "v3.3.0");
        assert_eq!(
            p.installed(&ctx).unwrap()["0xproto-nerd-font"].version,
            "3.3.0"
        );
    }

    /// The same tag with different bytes than the lock recorded is refused, and nothing is placed.
    #[test]
    fn a_republished_font_archive_is_refused() {
        let sb = Sandbox::new();
        let ctx = setup(&sb, &nerd_archive());
        let dl = ArchiveFontDownloads::new().with_os("macos").with_lock_pin(
            "0xproto-nerd-font",
            LockPin {
                version: "v3.4.0".into(),
                sha256: "0".repeat(64),
            },
        );
        let p = FontProvider::new()
            .with_os("macos")
            .with_archive(Box::new(dl.clone()));
        let r = run_ops(&p, &ctx, &[install(nerd_spec(), None)]);
        let e = r[0].as_ref().unwrap_err();
        assert!(matches!(
            e,
            ProviderError::Coded {
                code: "integrity-mismatch",
                ..
            }
        ));
        assert!(!sb.home().join("Library/Fonts").exists());
        assert!(dl.fetched().is_empty());
    }

    /// An author `sha256` is checked too.
    #[test]
    fn a_pinned_font_hash_must_match() {
        let sb = Sandbox::new();
        let archive = nerd_archive();
        let ctx = setup(&sb, &archive);
        let p = FontProvider::new()
            .with_os("macos")
            .with_archive(Box::new(ArchiveFontDownloads::new().with_os("macos")));
        let bad = nerd_spec().opt("sha256", &"1".repeat(64));
        assert!(run_ops(&p, &ctx, &[install(bad, None)])[0].is_err());
        let good = nerd_spec().opt("sha256", &format!("sha256:{}", sha(&archive)));
        assert!(run_ops(&p, &ctx, &[install(good, None)])[0].is_ok());
    }

    /// `FontProvider::for_ctx` comes with the downloader.
    #[test]
    fn for_ctx_downloads_archives() {
        let sb = Sandbox::new();
        let ctx = setup(&sb, &nerd_archive());
        let p = FontProvider::for_ctx(&ctx).with_os("macos");
        let r = run_ops(&p, &ctx, &[install(nerd_spec(), None)]);
        assert!(r[0].as_ref().unwrap().success, "{r:?}");
        assert!(
            sb.home()
                .join("Library/Fonts/0xProtoNerdFont-Bold.ttf")
                .is_file()
        );
    }
}

// ---- fonts already on disk, and a changed source

fn preplace(sb: &Sandbox, f: &str, text: &str) {
    write(&sb.home().join("Library/Fonts").join(f), text);
}

fn opts_of(spec: &Spec) -> Vec<(&str, &str)> {
    spec.opts
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

#[test]
fn identical_fonts_already_in_the_font_dir_count_as_installed() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let spec = sb.pkg("hand", &["H-Regular.ttf", "H-Bold.ttf"]);
    // Copied there by hand, same bytes.
    preplace(&sb, "H-Regular.ttf", "hand/H-Regular.ttf");
    preplace(&sb, "H-Bold.ttf", "hand/H-Bold.ttf");
    let p = FontProvider::new()
        .with_os("macos")
        .package("hand", &opts_of(&spec));
    assert!(p.installed(&ctx).unwrap().contains_key("hand"));
    // Asking wrote nothing.
    assert!(!sb.root.path().join("state/fonts.json").exists());
}

#[test]
fn different_bytes_or_a_missing_file_is_not_installed_and_is_not_clobbered() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let spec = sb.pkg("mine", &["M-Regular.ttf", "M-Bold.ttf"]);
    let p = FontProvider::new()
        .with_os("macos")
        .package("mine", &opts_of(&spec));
    preplace(&sb, "M-Regular.ttf", "mine/M-Regular.ttf");
    // The second file is missing: not installed.
    assert!(!p.installed(&ctx).unwrap().contains_key("mine"));
    // Present but different bytes: not installed either, and apply keeps the user's file.
    preplace(&sb, "M-Bold.ttf", "a bold the user made");
    assert!(!p.installed(&ctx).unwrap().contains_key("mine"));
    let r = run_ops(&p, &ctx, &[install(spec, None)]);
    let err = r[0].as_ref().unwrap_err().to_string();
    assert!(err.contains("is not a font dots placed"), "{err}");
    assert_eq!(
        std::fs::read_to_string(sb.home().join("Library/Fonts/M-Bold.ttf")).unwrap(),
        "a bold the user made"
    );
}

#[test]
fn apply_adopts_identical_files_into_the_ledger_without_rewriting_or_fc_cache() {
    let sb = Sandbox::new();
    let runner = Arc::new(RecordingRunner::new());
    let ctx = sb.ctx(runner.clone());
    let spec = sb.pkg("lin", &["L.ttf"]);
    // The file is already there with the same bytes (ledger lost).
    write(
        &sb.home().join(".local/share/fonts/dots/lin/L.ttf"),
        "lin/L.ttf",
    );
    let p = FontProvider::new().with_os("linux");
    let r = run_ops(&p, &ctx, &[install(spec, None)]);
    assert!(r[0].as_ref().unwrap().success);
    assert!(p.installed(&ctx).unwrap().contains_key("lin"));
    assert!(
        runner.lines().iter().all(|l| !l.contains("fc-cache")),
        "nothing was copied, so no cache refresh"
    );
}

#[derive(Debug, Default)]
struct VersionedArchive(Mutex<Vec<Option<String>>>);

#[derive(Debug)]
struct Shared(Arc<VersionedArchive>);

impl ArchiveFonts for Shared {
    fn fetch(&self, _ctx: &Ctx, spec: &Spec, dest: &Path) -> Result<()> {
        self.0
            .0
            .lock()
            .unwrap()
            .push(spec.get("version").map(str::to_string));
        write(&dest.join("Z.ttf"), spec.get("url").unwrap_or(""));
        Ok(())
    }
}

#[test]
fn a_changed_url_or_version_makes_an_installed_font_stale_and_the_version_reaches_the_download() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let seen = Arc::new(VersionedArchive::default());
    let p = FontProvider::new()
        .with_os("macos")
        .with_archive(Box::new(Shared(seen.clone())));
    let v1 = Spec::new("z")
        .opt("url", "https://example.com/{version}/z.zip")
        .opt("version", "1.0");
    for r in run_ops(&p, &ctx, &[install(v1.clone(), None)]) {
        r.unwrap();
    }
    assert_eq!(
        seen.0.lock().unwrap().clone(),
        vec![Some("1.0".to_string())]
    );
    assert_eq!(p.installed(&ctx).unwrap()["z"].version, "1.0");
    assert_eq!(p.stale_reason(&ctx, &v1), None);
    // The version key moved.
    let v2 = Spec::new("z")
        .opt("url", "https://example.com/{version}/z.zip")
        .opt("version", "2.0");
    assert_eq!(
        p.stale_reason(&ctx, &v2).as_deref(),
        Some("font source changed")
    );
    // So did the url.
    let moved = Spec::new("z")
        .opt("url", "https://example.org/z.zip")
        .opt("version", "1.0");
    assert!(p.stale_reason(&ctx, &moved).is_some());
    // The package's own version is passed through when the table has none.
    let bare = Spec::new("y").opt("url", "https://example.com/y.zip");
    for r in run_ops(&p, &ctx, &[install(bare, Some("3.1"))]) {
        r.unwrap();
    }
    assert_eq!(
        seen.0.lock().unwrap().last().unwrap().as_deref(),
        Some("3.1")
    );
}

/// Where `DOTS_SYSTEM_TOOLS=/fake-tools` puts a tool, with the host's separator.
fn fake_tool(name: &str) -> String {
    std::path::Path::new("/fake-tools")
        .join(name)
        .to_string_lossy()
        .into_owned()
}
