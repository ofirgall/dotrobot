//! `install.sh` against fake release assets served from a temp dir over file://
//! (task 8.1, onboarding "Checksum failure"). Only temp install dirs are used.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TARGET: &str = "x86_64-unknown-linux-musl";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh")
}

fn sh(cmd: &str, args: &[&str]) -> Output {
    Command::new(cmd).args(args).output().unwrap()
}

fn sha256(path: &Path) -> String {
    let p = path.to_str().unwrap();
    let out = if Command::new("sha256sum").arg("--version").output().is_ok() {
        sh("sha256sum", &[p])
    } else {
        sh("shasum", &["-a", "256", p])
    };
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

struct Release {
    tmp: tempfile::TempDir,
}

impl Release {
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("release")
    }
    fn install_dir(&self) -> PathBuf {
        self.tmp.path().join("bin")
    }
}

/// Build `dots-<target>.tar.gz` holding a fake `dots`, plus `SHA256SUMS`.
fn release() -> Release {
    let tmp = tempfile::tempdir().unwrap();
    let rel = tmp.path().join("release");
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(&rel).unwrap();
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::write(stage.join("dots"), "#!/bin/sh\necho fake-dots 1.2.3\n").unwrap();
    let asset = format!("dots-{TARGET}.tar.gz");
    let o = sh(
        "tar",
        &[
            "-czf",
            rel.join(&asset).to_str().unwrap(),
            "-C",
            stage.to_str().unwrap(),
            "dots",
        ],
    );
    assert!(o.status.success());
    let sum = sha256(&rel.join(&asset));
    std::fs::write(
        rel.join("SHA256SUMS"),
        format!("{sum}  {asset}\n{sum}  dots-other.tar.gz\n"),
    )
    .unwrap();
    Release { tmp }
}

fn install(r: &Release, extra: &[(&str, &str)]) -> Output {
    let home = r.tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let mut c = Command::new("/bin/sh");
    c.arg(script())
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap())
        .env("HOME", &home)
        .env("DOTS_TARGET", TARGET)
        .env(
            "DOTS_DOWNLOAD_BASE",
            format!("file://{}", r.dir().display()),
        )
        .env("DOTS_INSTALL_DIR", r.install_dir());
    for (k, v) in extra {
        c.env(k, v);
    }
    c.output().unwrap()
}

#[test]
fn installs_with_a_correct_checksum() {
    let r = release();
    let o = install(&r, &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    let bin = r.install_dir().join("dots");
    let run = sh(bin.to_str().unwrap(), &[]);
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "fake-dots 1.2.3"
    );
    // The install dir is not on PATH, so the installer says how to add it.
    assert!(String::from_utf8_lossy(&o.stdout).contains("export PATH="));
    // Nothing was written into the temp HOME.
    assert_eq!(
        std::fs::read_dir(r.tmp.path().join("home"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn checksum_failure_installs_nothing() {
    let r = release();
    // Tamper with the published binary after the checksum was written.
    let asset = r.dir().join(format!("dots-{TARGET}.tar.gz"));
    let mut bytes = std::fs::read(&asset).unwrap();
    bytes.extend_from_slice(b"tampered");
    std::fs::write(&asset, bytes).unwrap();

    let o = install(&r, &[]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("checksum mismatch"), "{err}");
    assert!(!r.install_dir().join("dots").exists());
    assert!(!r.install_dir().join("dots.new").exists());
}

#[test]
fn an_asset_missing_from_the_checksum_file_is_refused() {
    let r = release();
    std::fs::write(r.dir().join("SHA256SUMS"), "").unwrap();
    let o = install(&r, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not listed in SHA256SUMS"));
    assert!(!r.install_dir().join("dots").exists());
}

#[test]
fn a_missing_download_fails_cleanly() {
    let r = release();
    std::fs::remove_file(r.dir().join(format!("dots-{TARGET}.tar.gz"))).unwrap();
    let o = install(&r, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("download failed"));
    assert!(!r.install_dir().join("dots").exists());
}

#[test]
fn no_path_hint_when_the_dir_is_on_path() {
    let r = release();
    let path = format!(
        "{}:{}",
        r.install_dir().display(),
        std::env::var("PATH").unwrap()
    );
    let o = install(&r, &[("PATH", &path)]);
    assert!(o.status.success());
    assert!(!String::from_utf8_lossy(&o.stdout).contains("export PATH="));
}
