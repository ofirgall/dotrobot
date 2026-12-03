//! The archive provider (and its `github-release` alias) against a fake download layer: no
//! network, no real home.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use dots_providers::archive::{ArchiveConfig, ArchiveProvider, Asset, Checksum, LockPin, Remote};
use dots_providers::{
    Availability, Ctx, Fetcher, Op, OpKind, Output, Provider, ProviderError, Result, Spec,
};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};
use sha2::{Digest, Sha256};

// ------------------------------------------------------------------ fakes

/// Canned downloads by url; counts requests.
#[derive(Debug, Default)]
struct FakeNet {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    requests: Mutex<Vec<String>>,
}

impl FakeNet {
    fn serve(&self, url: &str, body: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(url.into(), body.into());
    }
    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Fetcher for FakeNet {
    fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        self.requests.lock().unwrap().push(url.to_string());
        self.files
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| ProviderError::Other(format!("404 {url}")))
    }
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// A tar.gz of `(path, content)` files, all executable.
fn tar_gz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (path, body) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        tar.append_data(&mut h, path, body.as_bytes()).unwrap();
    }
    let raw = tar.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

fn tar_xz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (path, body) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        tar.append_data(&mut h, path, body.as_bytes()).unwrap();
    }
    let raw = tar.into_inner().unwrap();
    let mut out = Vec::new();
    lzma_rs::xz_compress(&mut std::io::Cursor::new(raw), &mut out).unwrap();
    out
}

fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, body) in files {
        z.start_file(*path, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

struct Env {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    ctx: Ctx,
    net: Arc<FakeNet>,
    rec: Arc<RecordingRunner>,
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let net = Arc::new(FakeNet::default());
        let rec = Arc::new(RecordingRunner::new());
        let ctx = Ctx {
            runner: rec.clone(),
            fetcher: net.clone(),
            home: home.clone(),
            cache_dir: tmp.path().join("cache"),
            log_dir: tmp.path().join("logs"),
            ..Ctx::default()
        };
        Env {
            _tmp: tmp,
            home,
            ctx,
            net,
            rec,
        }
    }

    fn facts(&self, os: &str, arch: &str) -> Facts {
        Facts {
            home: self.home.to_string_lossy().into_owned(),
            os: os.into(),
            arch: arch.into(),
            ..Facts::default()
        }
    }

    fn provider(&self, id: &'static str, cfg: ArchiveConfig) -> ArchiveProvider {
        ArchiveProvider::new(id, "tool", cfg, &self.facts("linux", "x86_64")).unwrap()
    }

    fn run(&self, p: &ArchiveProvider, kind: OpKind, version: Option<&str>) -> Result<bool> {
        let a = p.plan(&[op(kind, version)]).unwrap().remove(0);
        p.exec(&self.ctx, &a).map(|o| o.success)
    }

    fn bin(&self, name: &str) -> PathBuf {
        self.home.join(".local/bin").join(name)
    }
}

fn op(kind: OpKind, version: Option<&str>) -> Op {
    Op {
        kind,
        spec: Spec::new("tool"),
        version: version.map(str::to_string),
    }
}

fn url_cfg(url: &str) -> ArchiveConfig {
    ArchiveConfig {
        url: Some(url.into()),
        ..ArchiveConfig::default()
    }
}

// ------------------------------------------------------------------ conformance

conformance_test!(archive_conforms, {
    let net = Arc::new(FakeNet::default());
    net.serve(
        "https://dl.test/tool-2.0.0.tar.gz",
        tar_gz(&[("tool-2.0.0/bin/tool", "#!/bin/sh\n")]),
    );
    let fx = ConformanceFixture::new("unused", "tool")
        .single_package()
        .in_process_exec()
        .exact_version("2.0.0")
        .fetcher(net);
    let p = ArchiveProvider::new(
        "archive",
        "tool",
        ArchiveConfig {
            url: Some("https://dl.test/tool-{version}.tar.gz".into()),
            strip: 1,
            bins: vec!["bin/tool".into()],
            ..ArchiveConfig::default()
        },
        &fx.facts,
    )
    .unwrap();
    (p, fx)
});

conformance_test!(github_release_alias_conforms, {
    let net = Arc::new(FakeNet::default());
    net.serve(
        "https://api.github.com/repos/o/tool/releases/tags/v2.0.0",
        r#"{"tag_name":"v2.0.0","assets":[{"name":"tool_Linux_x86_64.tar.gz","browser_download_url":"https://gh.test/tool.tgz"}]}"#,
    );
    net.serve("https://gh.test/tool.tgz", tar_gz(&[("tool", "bin")]));
    let fx = ConformanceFixture::new("unused", "tool")
        .single_package()
        .in_process_exec()
        .exact_version("2.0.0")
        .fetcher(net);
    let mut facts = fx.facts.clone();
    facts.os = "linux".into();
    facts.arch = "x86_64".into();
    let p = ArchiveProvider::new(
        "github-release",
        "tool",
        ArchiveConfig {
            repo: Some("o/tool".into()),
            asset: Some(Asset::Pattern(r"Linux_x86_64\.tar\.gz$".into())),
            bins: vec!["tool".into()],
            ..ArchiveConfig::default()
        },
        &facts,
    )
    .unwrap();
    assert_eq!(p.id(), "github-release");
    (p, fx)
});

// ------------------------------------------------------------------ scenarios

/// "Go from go.dev": the plan shows the download and the extraction into the owned directory,
/// with no root step; `bin/go` is linked into `~/.local/bin`.
#[test]
fn go_from_go_dev() {
    let e = Env::new();
    let cfg = ArchiveConfig {
        url: Some("https://go.dev/dl/go{version}.{os}-{arch|go}.tar.gz".into()),
        latest: Some(Remote {
            url: "https://go.dev/VERSION?m=text".into(),
            parse: Some(r"regex:^go(\S+)".into()),
        }),
        strip: 1,
        to: Some("{data}/go".into()),
        bins: vec!["bin/go".into(), "bin/gofmt".into()],
        ..ArchiveConfig::default()
    };
    let p = ArchiveProvider::new("archive", "go", cfg, &e.facts("macos", "aarch64"))
        .unwrap()
        .with_dirs(
            &e.home.join(".local/share/dots"),
            &e.home.join(".cache"),
            &e.home.join(".local/bin"),
        );
    let go = Op {
        kind: OpKind::Install,
        spec: Spec::new("go"),
        version: Some("1.22.3".into()),
    };
    let plan = p.plan(std::slice::from_ref(&go)).unwrap();
    assert_eq!(plan.len(), 1);
    assert!(!plan[0].needs_root, "no root step");
    let line = plan[0].argv.join(" ");
    assert!(
        line.contains("https://go.dev/dl/go1.22.3.darwin-arm64.tar.gz")
            && line.contains(&".local/share/dots/go".replace('/', std::path::MAIN_SEPARATOR_STR)),
        "{line}"
    );
    assert!(e.net.requests().is_empty(), "plan downloads nothing");

    e.net.serve(
        "https://go.dev/VERSION?m=text",
        "go1.22.3\ntime 2024-05-01\n",
    );
    e.net.serve(
        "https://go.dev/dl/go1.22.3.darwin-arm64.tar.gz",
        tar_gz(&[
            ("go/bin/go", "GO"),
            ("go/bin/gofmt", "FMT"),
            ("go/VERSION", "go1.22.3"),
        ]),
    );
    // Without a version the `latest` document decides.
    let a = p
        .plan(&[Op {
            version: None,
            ..go
        }])
        .unwrap()
        .remove(0);
    assert!(p.exec(&e.ctx, &a).unwrap().success);
    let dest = e.home.join(".local/share/dots/go");
    assert_eq!(std::fs::read_to_string(dest.join("bin/go")).unwrap(), "GO");
    assert!(
        !dest.join("go").exists(),
        "strip = 1 drops the top directory"
    );
    let link = e.bin("go");
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "GO");
    #[cfg(unix)]
    assert_eq!(std::fs::read_link(&link).unwrap(), dest.join("bin/go"));
    assert!(e.bin("gofmt").exists());
    let m = p.installed(&e.ctx).unwrap();
    assert_eq!(m["go"].version, "1.22.3");
    assert_eq!(e.rec.count(), 0, "no command ran");
    // The bins view reports the links.
    let bins = p.bins(&e.ctx, &m).unwrap();
    assert_eq!(bins.len(), 2);
}

/// Windows: a zip with an `.exe`, placed and linked by name.
#[test]
fn zip_with_exe() {
    let e = Env::new();
    e.net.serve(
        "https://dl.test/tool-1.0.zip",
        zip_of(&[("tool-1.0/tool.exe", "MZ"), ("tool-1.0/README", "r")]),
    );
    let p = e.provider(
        "archive",
        ArchiveConfig {
            strip: 1,
            bins: vec!["tool.exe".into()],
            ..url_cfg("https://dl.test/tool-{version}.zip")
        },
    );
    assert!(e.run(&p, OpKind::Install, Some("1.0")).unwrap());
    assert_eq!(std::fs::read_to_string(e.bin("tool.exe")).unwrap(), "MZ");
    let dest = e.home.join(".local/share/dots/archive/tool");
    assert!(dest.join("README").exists());
}

/// A single binary is placed under the package's name and linked.
#[test]
fn single_binary() {
    let e = Env::new();
    e.net.serve("https://dl.test/tool-linux", "BINARY");
    let p = e.provider("archive", url_cfg("https://dl.test/tool-linux"));
    assert!(e.run(&p, OpKind::Install, None).unwrap());
    let name = if cfg!(windows) { "tool.exe" } else { "tool" };
    assert_eq!(std::fs::read_to_string(e.bin(name)).unwrap(), "BINARY");
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "latest");
}

/// Upgrade replaces the directory and the links; remove takes both away.
#[test]
fn upgrade_and_remove() {
    let e = Env::new();
    e.net.serve(
        "https://dl.test/t-1.tar.gz",
        tar_gz(&[("old", "1"), ("bin/tool", "v1")]),
    );
    e.net
        .serve("https://dl.test/t-2.tar.gz", tar_gz(&[("bin/tool", "v2")]));
    let p = e.provider(
        "archive",
        ArchiveConfig {
            bins: vec!["bin/tool".into()],
            ..url_cfg("https://dl.test/t-{version}.tar.gz")
        },
    );
    assert!(e.run(&p, OpKind::Install, Some("1")).unwrap());
    let dest = e.home.join(".local/share/dots/archive/tool");
    assert!(dest.join("old").exists());
    assert!(e.run(&p, OpKind::Upgrade, Some("2")).unwrap());
    assert!(!dest.join("old").exists(), "the old tree is gone");
    assert_eq!(std::fs::read_to_string(e.bin("tool")).unwrap(), "v2");
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "2");
    assert!(e.run(&p, OpKind::Remove, None).unwrap());
    assert!(!dest.exists() && std::fs::symlink_metadata(e.bin("tool")).is_err());
    assert!(p.installed(&e.ctx).unwrap().is_empty());
}

#[test]
fn a_directory_dots_did_not_make_is_not_replaced() {
    let e = Env::new();
    e.net
        .serve("https://dl.test/t.tar.gz", tar_gz(&[("a", "1")]));
    let p = e.provider("archive", url_cfg("https://dl.test/t.tar.gz"));
    let dest = e.home.join(".local/share/dots/archive/tool");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("mine"), "precious").unwrap();
    let err = e.run(&p, OpKind::Install, None).unwrap_err().to_string();
    assert!(err.contains("did not create"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dest.join("mine")).unwrap(),
        "precious"
    );
}

#[test]
fn extract_to_must_stay_in_the_home() {
    let e = Env::new();
    let p = e.provider(
        "archive",
        ArchiveConfig {
            to: Some("/usr/local".into()),
            ..url_cfg("https://dl.test/t.tar.gz")
        },
    );
    e.net
        .serve("https://dl.test/t.tar.gz", tar_gz(&[("a", "1")]));
    let err = e.run(&p, OpKind::Install, None).unwrap_err().to_string();
    assert!(err.contains("inside your home"), "{err}");
}

// ------------------------------------------------------------------ integrity

/// "Republished asset": the asset for tag v1.2 hashes differently from the lock's hash.
#[test]
fn republished_asset_fails_with_integrity_mismatch() {
    let e = Env::new();
    let original = tar_gz(&[("bin/tool", "original")]);
    let tampered = tar_gz(&[("bin/tool", "tampered")]);
    let release = |name: &str| {
        format!(
            r#"{{"tag_name":"v1.2","assets":[{{"name":"{name}","browser_download_url":"https://gh.test/{name}"}}]}}"#
        )
    };
    let cfg = ArchiveConfig {
        repo: Some("o/tool".into()),
        asset: Some(Asset::Pattern(r"\.tar\.gz$".into())),
        bins: vec!["bin/tool".into()],
        ..ArchiveConfig::default()
    };
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/tags/v1.2",
        release("tool.tar.gz"),
    );
    e.net.serve("https://gh.test/tool.tar.gz", original.clone());

    // First install: nothing published, so trust on first use: the hash is recorded.
    let first = e.provider("archive", cfg.clone());
    assert!(e.run(&first, OpKind::Install, Some("1.2")).unwrap());
    let fetched = first.fetched().expect("the first install records its hash");
    assert_eq!(fetched.sha256, sha(&original));
    assert_eq!(
        (fetched.version.as_str(), fetched.tag.as_str()),
        ("1.2", "v1.2")
    );

    // The lock now pins it. The asset of the same tag changes.
    let pin = LockPin {
        version: fetched.tag.clone(),
        sha256: fetched.sha256.clone(),
    };
    e.net.serve("https://gh.test/tool.tar.gz", tampered.clone());
    let again = e
        .provider("archive", cfg.clone())
        .with_lock_pin(Some(pin.clone()));
    // Fresh directory: prove nothing gets installed.
    assert!(e.run(&again, OpKind::Remove, None).unwrap());
    let err = e.run(&again, OpKind::Install, Some("1.2")).unwrap_err();
    assert!(
        matches!(&err, ProviderError::Coded { code: "integrity-mismatch", message, .. }
            if message.contains(&sha(&original)) && message.contains(&sha(&tampered))),
        "{err}"
    );
    assert!(
        !e.home.join(".local/share/dots/archive/tool").exists(),
        "nothing extracted"
    );
    assert!(again.fetched().is_none());

    // The same bytes under the pin are fine; a new tag is a new release, not a republish.
    e.net.serve("https://gh.test/tool.tar.gz", original);
    assert!(e.run(&again, OpKind::Install, Some("1.2")).unwrap());
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/tags/v1.3",
        release("tool.tar.gz").replace("v1.2", "v1.3"),
    );
    e.net.serve("https://gh.test/tool.tar.gz", tampered);
    assert!(e.run(&again, OpKind::Upgrade, Some("1.3")).unwrap());
    assert_eq!(again.fetched().unwrap().tag, "v1.3");
}

#[test]
fn a_published_checksum_is_verified() {
    let e = Env::new();
    let body = tar_gz(&[("tool", "x")]);
    e.net.serve("https://dl.test/tool-1.tar.gz", body.clone());
    let mut cfg = ArchiveConfig {
        sha256: Some(Checksum::Literal(sha(&body))),
        ..url_cfg("https://dl.test/tool-{version}.tar.gz")
    };
    let p = e.provider("archive", cfg.clone());
    assert!(e.run(&p, OpKind::Install, Some("1")).unwrap());
    // A wrong pin is refused before anything is extracted.
    std::fs::remove_dir_all(e.home.join(".local/share")).unwrap();
    cfg.sha256 = Some(Checksum::Literal("a".repeat(64)));
    let bad = e.provider("archive", cfg);
    let err = e.run(&bad, OpKind::Install, Some("1")).unwrap_err();
    assert!(matches!(
        err,
        ProviderError::Coded {
            code: "integrity-mismatch",
            ..
        }
    ));
    assert!(!e.home.join(".local/share/dots/archive/tool").exists());
}

#[test]
fn a_checksum_document_is_read_with_its_parse() {
    let e = Env::new();
    let body = tar_gz(&[("tool", "x")]);
    e.net.serve("https://dl.test/tool-1.tar.gz", body.clone());
    e.net.serve(
        "https://dl.test/tool-1.sums",
        format!("{}  tool-1.tar.gz\n{}  other\n", sha(&body), "b".repeat(64)),
    );
    let cfg = ArchiveConfig {
        sha256: Some(Checksum::Remote(Remote {
            url: "https://dl.test/tool-{version}.sums".into(),
            parse: Some("sums".into()),
        })),
        ..url_cfg("https://dl.test/tool-{version}.tar.gz")
    };
    let p = e.provider("archive", cfg);
    assert!(e.run(&p, OpKind::Install, Some("1")).unwrap());
    // The document had a different hash: refused.
    e.net.serve(
        "https://dl.test/tool-1.sums",
        format!("{}  tool-1.tar.gz\n", "c".repeat(64)),
    );
    let err = e.run(&p, OpKind::Install, Some("1")).unwrap_err();
    assert!(matches!(
        err,
        ProviderError::Coded {
            code: "integrity-mismatch",
            ..
        }
    ));
}

// ------------------------------------------------------------------ GitHub

fn gh_release(assets: &[(&str, Option<&str>)]) -> String {
    let a: Vec<String> = assets
        .iter()
        .map(|(n, d)| {
            let digest = d.map_or(String::new(), |d| format!(r#","digest":"sha256:{d}""#));
            format!(r#"{{"name":"{n}","browser_download_url":"https://gh.test/{n}"{digest}}}"#)
        })
        .collect();
    format!(r#"{{"tag_name":"v3.1.0","assets":[{}]}}"#, a.join(","))
}

#[test]
fn github_picks_the_asset_for_this_platform_and_verifies_its_digest() {
    let e = Env::new();
    let linux = tar_gz(&[("tool", "linux")]);
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/latest",
        gh_release(&[
            ("tool_Linux_x86_64.tar.gz", Some(&sha(&linux))),
            ("tool_Darwin_arm64.tar.gz", None),
        ]),
    );
    e.net
        .serve("https://gh.test/tool_Linux_x86_64.tar.gz", linux);
    let cfg = ArchiveConfig {
        repo: Some("o/tool".into()),
        asset: Some(Asset::PerPlatform(BTreeMap::from([
            ("linux-x86_64".into(), "Linux_x86_64".into()),
            ("macos-aarch64".into(), "Darwin_arm64".into()),
        ]))),
        bins: vec!["tool".into()],
        ..ArchiveConfig::default()
    };
    let p = e.provider("github-release", cfg.clone());
    let l = p.latest(&e.ctx, &[Spec::new("tool")]).unwrap();
    assert_eq!(l["tool"].version, "3.1.0");
    assert!(e.run(&p, OpKind::Install, None).unwrap());
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "3.1.0");
    assert_eq!(std::fs::read_to_string(e.bin("tool")).unwrap(), "linux");

    // A digest that does not match the file is refused.
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/latest",
        gh_release(&[("tool_Linux_x86_64.tar.gz", Some(&"0".repeat(64)))]),
    );
    let err = e.run(&p, OpKind::Upgrade, None).unwrap_err();
    assert!(
        matches!(
            err,
            ProviderError::Coded {
                code: "integrity-mismatch",
                ..
            }
        ),
        "{err}"
    );

    // No asset for this platform.
    let mac = ArchiveProvider::new("archive", "tool", cfg, &e.facts("windows", "x86_64")).unwrap();
    let err = mac.exec(&e.ctx, &mac.plan(&[op(OpKind::Install, None)]).unwrap()[0]);
    assert!(
        err.unwrap_err()
            .to_string()
            .contains("no `asset` for windows-x86_64")
    );
}

#[test]
fn github_checksum_file_in_the_release_is_used() {
    let e = Env::new();
    let body = tar_gz(&[("tool", "x")]);
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/latest",
        gh_release(&[("tool.tar.gz", None), ("checksums.txt", None)]),
    );
    e.net.serve("https://gh.test/tool.tar.gz", body.clone());
    e.net.serve(
        "https://gh.test/checksums.txt",
        format!("{}  tool.tar.gz\n", "d".repeat(64)),
    );
    let p = e.provider(
        "archive",
        ArchiveConfig {
            repo: Some("o/tool".into()),
            asset: Some(Asset::Pattern(r"tool\.tar\.gz$".into())),
            bins: vec!["tool".into()],
            ..ArchiveConfig::default()
        },
    );
    let err = e.run(&p, OpKind::Install, None).unwrap_err();
    assert!(
        matches!(
            err,
            ProviderError::Coded {
                code: "integrity-mismatch",
                ..
            }
        ),
        "{err}"
    );
    e.net.serve(
        "https://gh.test/checksums.txt",
        format!("{}  tool.tar.gz\n", sha(&body)),
    );
    assert!(e.run(&p, OpKind::Install, None).unwrap());
}

#[test]
fn ambiguous_or_missing_assets_are_explained() {
    let e = Env::new();
    e.net.serve(
        "https://api.github.com/repos/o/tool/releases/latest",
        gh_release(&[("a.tar.gz", None), ("b.tar.gz", None)]),
    );
    let cfg = |re: &str| ArchiveConfig {
        repo: Some("o/tool".into()),
        asset: Some(Asset::Pattern(re.into())),
        ..ArchiveConfig::default()
    };
    let err = e.run(
        &e.provider("archive", cfg(r"\.tar\.gz")),
        OpKind::Install,
        None,
    );
    assert!(err.unwrap_err().to_string().contains("matches 2 assets"));
    let err = e.run(&e.provider("archive", cfg("zip$")), OpKind::Install, None);
    assert!(err.unwrap_err().to_string().contains("no asset"));
    assert!(
        ArchiveProvider::new(
            "archive",
            "t",
            ArchiveConfig {
                repo: Some("o/t".into()),
                ..Default::default()
            },
            &e.facts("linux", "x86_64")
        )
        .is_err()
    );
    assert!(
        ArchiveProvider::new(
            "archive",
            "t",
            ArchiveConfig::default(),
            &e.facts("linux", "x86_64")
        )
        .is_err()
    );
}

#[test]
fn offline_downloads_nothing() {
    let e = Env::new();
    let p = e.provider("archive", url_cfg("https://dl.test/t.tar.gz"));
    let ctx = Ctx {
        offline: true,
        ..e.ctx.clone()
    };
    let a = p.plan(&[op(OpKind::Install, None)]).unwrap().remove(0);
    assert!(
        p.exec(&ctx, &a)
            .unwrap_err()
            .to_string()
            .contains("offline")
    );
    assert!(p.latest(&ctx, &[Spec::new("tool")]).unwrap().is_empty());
    assert!(e.net.requests().is_empty());
}

// ------------------------------------------------------------------ deb

/// "Deb asset needs root": `dpkg -i` as a root action; the download is verified first.
#[test]
fn deb_is_a_root_dpkg_step() {
    let e = Env::new();
    let dpkg = e.home.join("dpkg");
    let deb = b"!<arch>\ndebian-binary".to_vec();
    e.net
        .serve("https://dl.test/tool_1.0_amd64.deb", deb.clone());
    let p = e
        .provider(
            "archive",
            url_cfg("https://dl.test/tool_{version}_amd64.deb"),
        )
        .with_dpkg(&dpkg)
        .with_dirs(
            &e.home.join(".local/share/dots"),
            &e.ctx.cache_dir,
            &e.home.join(".local/bin"),
        );
    assert!(p.caps().needs_root);
    let a = p
        .plan(&[op(OpKind::Install, Some("1.0"))])
        .unwrap()
        .remove(0);
    assert!(a.needs_root);
    assert_eq!(&a.argv[..2], [dpkg.to_string_lossy().as_ref(), "-i"]);
    let deb_path = PathBuf::from(&a.argv[2]);
    assert!(deb_path.starts_with(&e.ctx.cache_dir));
    assert_eq!(
        p.plan(&[op(OpKind::Remove, None)]).unwrap()[0].argv,
        [dpkg.to_string_lossy().as_ref(), "-r", "tool"]
    );
    // Not available without dpkg.
    std::fs::write(&dpkg, "").unwrap();
    assert!(matches!(
        p.availability_in(&e.ctx, &e.facts("linux", "x86_64")),
        Availability::Ready { .. }
    ));
    let out = p.exec(&e.ctx, &a).unwrap();
    assert!(out.success);
    assert_eq!(
        e.rec.lines(),
        [a.argv.join(" ")],
        "dpkg ran, with the planned argv"
    );
    assert_eq!(std::fs::read(&deb_path).unwrap(), deb);
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "1.0");
}

/// A `.vsix` asset is downloaded, verified, then installed by the vscode-ext provider with the
/// editor CLI the package names (`bin`), not extracted.
#[test]
fn vsix_is_handed_to_vscode_ext() {
    let e = Env::new();
    let cli = e.home.join(".local/bin").join(if cfg!(windows) {
        "cursor.cmd"
    } else {
        "cursor"
    });
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "").unwrap();
    let vsix = b"PK-not-really-a-zip".to_vec();
    e.net
        .serve("https://dl.test/codelldb-1.0.vsix", vsix.clone());
    let p = e
        .provider(
            "archive",
            ArchiveConfig {
                editor_bin: Some("cursor".into()),
                ..url_cfg("https://dl.test/codelldb-1.0.vsix")
            },
        )
        .with_dirs(
            &e.home.join(".local/share/dots"),
            &e.ctx.cache_dir,
            &e.home.join(".local/bin"),
        );
    assert!(e.run(&p, OpKind::Install, None).unwrap());
    let calls = e.rec.lines();
    let call = calls.last().unwrap();
    assert!(call.contains("cursor"), "{call}");
    assert!(
        call.contains("--install-extension") && call.contains("codelldb-1.0.vsix"),
        "{call}"
    );
    assert!(call.ends_with("--force"), "{call}");
    // The installed file is the verified download, and the install is recorded.
    let kept = e.ctx.cache_dir.join("archive/tool/codelldb-1.0.vsix");
    assert_eq!(std::fs::read(&kept).unwrap(), vsix);
    assert_eq!(p.fetched().unwrap().sha256, sha(&vsix));
    assert!(p.installed(&e.ctx).unwrap().contains_key("tool"));
}

/// A republished `.vsix` is refused before the editor sees it.
#[test]
fn a_changed_vsix_is_refused() {
    let e = Env::new();
    e.net.serve("https://dl.test/x.vsix", "zip");
    let p = e
        .provider("archive", url_cfg("https://dl.test/x.vsix"))
        .with_lock_pin(Some(LockPin {
            version: "latest".into(),
            sha256: "0".repeat(64),
        }));
    let err = e.run(&p, OpKind::Install, None).unwrap_err();
    assert!(
        matches!(
            err,
            ProviderError::Coded {
                code: "integrity-mismatch",
                ..
            }
        ),
        "{err}"
    );
    assert!(e.rec.lines().is_empty(), "nothing ran");
}

#[test]
fn unsupported_archive_types_say_so() {
    let e = Env::new();
    e.net.serve("https://dl.test/x.tar.bz2", "bz");
    let p = e.provider("archive", url_cfg("https://dl.test/x.tar.bz2"));
    let err = e.run(&p, OpKind::Install, None).unwrap_err().to_string();
    assert!(err.contains("not a supported archive type"), "{err}");
}

/// A `.tar.xz` release asset (nerd-fonts, many Linux tools) is decompressed in process.
#[test]
fn tar_xz_is_extracted() {
    let e = Env::new();
    e.net.serve(
        "https://dl.test/tool-1.0.tar.xz",
        tar_xz(&[("tool-1.0/bin/tool", "#!/bin/sh\n")]),
    );
    let p = e.provider(
        "archive",
        ArchiveConfig {
            strip: 1,
            bins: vec!["bin/tool".into()],
            ..url_cfg("https://dl.test/tool-{version}.tar.xz")
        },
    );
    assert!(e.run(&p, OpKind::Install, Some("1.0")).unwrap());
    assert_eq!(
        std::fs::read_to_string(e.bin("tool")).unwrap(),
        "#!/bin/sh\n"
    );
}

/// A corrupt `.xz` is an error, not a panic.
#[test]
fn a_broken_xz_is_an_error() {
    let e = Env::new();
    e.net.serve("https://dl.test/x.tar.xz", "not xz at all");
    let p = e.provider("archive", url_cfg("https://dl.test/x.tar.xz"));
    let err = e.run(&p, OpKind::Install, None).unwrap_err().to_string();
    assert!(err.contains("xz"), "{err}");
}

#[allow(dead_code)]
fn _unused(_: &Path, _: Output) {}

// ------------------------------------------------------------------ pre-existing installs, `version`

fn to_cfg(to: &str) -> ArchiveConfig {
    ArchiveConfig {
        url: Some("https://dl.test/tool-{version}.tar.gz".into()),
        strip: 1,
        to: Some(to.into()),
        bins: vec!["bin/tool".into()],
        ..ArchiveConfig::default()
    }
}

#[test]
fn an_install_outside_dots_with_the_expected_bins_is_adopted_not_refused() {
    let e = Env::new();
    let dest = e.home.join("tools").join("tool");
    std::fs::create_dir_all(dest.join("bin")).unwrap();
    std::fs::write(dest.join("bin/tool"), "#!/bin/sh\n").unwrap();
    let p = e.provider("archive", to_cfg("{home}/tools/tool"));
    let inst = p.installed(&e.ctx).unwrap();
    assert_eq!(inst["tool"].version, "unknown");
    assert_eq!(inst["tool"].source.as_deref(), Some(dest.to_str().unwrap()));
    // Asking changed nothing and downloaded nothing.
    assert!(e.net.requests().is_empty());
    assert!(dest.join("bin/tool").is_file());
}

#[test]
fn a_target_that_is_not_the_package_is_a_conflict_in_the_plan_and_in_apply() {
    let e = Env::new();
    let dest = e.home.join("tools").join("tool");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("README"), "somebody else\n").unwrap();
    let p = e.provider("archive", to_cfg("{home}/tools/tool"));
    // Not recognisable: the declared bin is missing.
    assert!(p.installed(&e.ctx).unwrap().is_empty());
    let plan = p.plan(&[op(OpKind::Install, Some("1.0.0"))]).unwrap();
    let line = plan[0].argv.join(" ");
    assert!(
        line.contains("[conflict:") && line.contains("dots did not create it"),
        "{line}"
    );
    e.net.serve(
        "https://dl.test/tool-1.0.0.tar.gz",
        tar_gz(&[("t/bin/tool", "x")]),
    );
    let err = p.exec(&e.ctx, &plan[0]).unwrap_err().to_string();
    assert!(
        err.contains("already exists and dots did not create it"),
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("README")).unwrap(),
        "somebody else\n"
    );
}

#[test]
fn a_clean_target_plans_without_a_conflict_and_a_receipt_makes_it_ours() {
    let e = Env::new();
    let p = e.provider("archive", to_cfg("{home}/tools/tool"));
    let plan = p.plan(&[op(OpKind::Install, Some("1.0.0"))]).unwrap();
    assert!(!plan[0].argv.join(" ").contains("conflict"));
    e.net.serve(
        "https://dl.test/tool-1.0.0.tar.gz",
        tar_gz(&[("t/bin/tool", "x")]),
    );
    e.run(&p, OpKind::Install, Some("1.0.0")).unwrap();
    // Installed by dots: its version is known, and the next plan is no conflict.
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "1.0.0");
    let again = p.plan(&[op(OpKind::Upgrade, Some("1.1.0"))]).unwrap();
    assert!(!again[0].argv.join(" ").contains("conflict"));
}

#[test]
fn the_version_key_is_what_gets_installed_and_what_latest_reports() {
    let e = Env::new();
    let mut cfg = to_cfg("{home}/tools/tool");
    cfg.version = Some("v2.5.0".into());
    let p = e.provider("archive", cfg);
    e.net.serve(
        "https://dl.test/tool-2.5.0.tar.gz",
        tar_gz(&[("t/bin/tool", "x")]),
    );
    // The plan shows the pinned release, and latest() answers it without any lookup.
    let plan = p.plan(&[op(OpKind::Install, None)]).unwrap();
    assert!(plan[0].argv.join(" ").contains("tool-2.5.0.tar.gz"));
    let latest = p.latest(&e.ctx, &[Spec::new("tool")]).unwrap();
    assert_eq!(latest["tool"].version, "2.5.0");
    e.run(&p, OpKind::Install, None).unwrap();
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "2.5.0");
    // The package's own version still wins over the table's.
    e.net.serve(
        "https://dl.test/tool-3.0.0.tar.gz",
        tar_gz(&[("t/bin/tool", "y")]),
    );
    e.run(&p, OpKind::Upgrade, Some("3.0.0")).unwrap();
    assert_eq!(p.installed(&e.ctx).unwrap()["tool"].version, "3.0.0");
}
