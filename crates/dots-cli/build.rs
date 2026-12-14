//! Builds the web app (`web/`, run by Bun) and packs `web/dist/` into one archive in `OUT_DIR`,
//! which `src/web_bundle.rs` embeds with `include_bytes!`.
//!
//! The bundle is built when `bun` is on PATH and `DOTS_WEB_SKIP` is unset. Otherwise (no Bun, no
//! `web/` directory as in a `cargo install` from a package, a failed build) an empty archive is
//! embedded and `--cfg web_not_built` is set, so `dots web` can say so. `DOTS_WEB_REQUIRED=1` turns
//! every one of those into a build failure; the release workflow sets it.
//!
//! Archive format: per file, in path order, `u32` LE path length, the path (UTF-8, `/` separated,
//! relative to `web/dist/`), `u64` LE content length, the content.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Paths under `web/` that make up the bundle's inputs. `node_modules/` and `dist/` are left out;
/// `app/lib/types.gen.ts` is rewritten by every build, but only when its content changes.
const WEB_INPUTS: &[&str] = &[
    "app",
    "server",
    "scripts",
    "package.json",
    "bun.lock",
    "bunfig.toml",
    "tsconfig.json",
];

fn main() {
    println!("cargo::rustc-check-cfg=cfg(web_not_built)");
    for var in ["DOTS_WEB_SKIP", "DOTS_WEB_REQUIRED", "PATH"] {
        println!("cargo::rerun-if-env-changed={var}");
    }
    println!("cargo::rerun-if-changed=build.rs");

    let manifest =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    let web = root.join("web");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let required = std::env::var("DOTS_WEB_REQUIRED").is_ok_and(|v| v == "1");

    println!("cargo::rerun-if-changed={}", root.join("schemas").display());
    for input in WEB_INPUTS {
        println!("cargo::rerun-if-changed={}", web.join(input).display());
    }

    let archive = match build(&web) {
        Ok(archive) => archive,
        Err(reason) => {
            if required {
                panic!("DOTS_WEB_REQUIRED=1 but the web bundle was not built: {reason}");
            }
            println!("cargo::rustc-cfg=web_not_built");
            // An explicit skip is no news.
            if std::env::var_os("DOTS_WEB_SKIP").is_none() {
                for line in
                    format!("web bundle not built, `dots web` will be unavailable: {reason}")
                        .lines()
                {
                    println!("cargo::warning={line}");
                }
            }
            Vec::new()
        }
    };
    fs::write(out.join("web-bundle.bin"), &archive).expect("write web-bundle.bin");
    fs::write(out.join("web-bundle.hash"), fnv1a_hex(&archive)).expect("write web-bundle.hash");
}

/// Runs the Bun build in `web/` and returns the packed `web/dist/`.
fn build(web: &Path) -> Result<Vec<u8>, String> {
    if std::env::var_os("DOTS_WEB_SKIP").is_some() {
        return Err("DOTS_WEB_SKIP is set".into());
    }
    if !web.join("package.json").is_file() {
        return Err("no web/ directory (building from a package?)".into());
    }
    if Command::new("bun").arg("--version").output().is_err() {
        return Err("bun is not on PATH".into());
    }
    bun(web, &["install", "--frozen-lockfile"])?;
    bun(web, &["run", "build"])?;
    let dist = web.join("dist");
    let mut files = Vec::new();
    collect(&dist, &dist, &mut files).map_err(|e| format!("reading {}: {e}", dist.display()))?;
    if !files.iter().any(|(path, _)| path == "server.js")
        || !files.iter().any(|(path, _)| path == "index.html")
    {
        return Err(format!("{} lacks server.js or index.html", dist.display()));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut archive = Vec::new();
    for (path, content) in files {
        archive.extend_from_slice(
            &u32::try_from(path.len())
                .expect("path length")
                .to_le_bytes(),
        );
        archive.extend_from_slice(path.as_bytes());
        archive.extend_from_slice(&(content.len() as u64).to_le_bytes());
        archive.extend_from_slice(&content);
    }
    Ok(archive)
}

/// Runs `bun <args>` in `web/` with its output captured, so a good build prints nothing; on
/// failure the error carries Bun's stderr (and stdout, where `bun run` reports script errors).
fn bun(web: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new("bun")
        .args(args)
        .current_dir(web)
        .output()
        .map_err(|e| format!("running bun: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "`bun {}` failed ({}):\n{}{}",
        args.join(" "),
        out.status,
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout),
    ))
}

fn collect(base: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(base, &path, files)?;
        } else {
            let rel = path.strip_prefix(base).expect("under base");
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            files.push((rel, fs::read(&path)?));
        }
    }
    Ok(())
}

/// A stable content hash (FNV-1a, 64 bit); it only names the unpack directory, so it needs no
/// cryptographic strength and no dependency.
fn fnv1a_hex(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}
