//! The `font` provider: font files placed as owned files in the per-user font directory.
//!
//! * Directories: macOS `~/Library/Fonts`, Linux `~/.local/share/fonts/dots/<pkg>/`, Windows
//!   `%LOCALAPPDATA%\Microsoft\Windows\Fonts` (the Windows files are also registered as values
//!   under `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts`, through `reg`).
//! * Per-package options (`Spec::opts`, from `[providers.font]`): `src` (a file or directory,
//!   relative to the package directory, whose path arrives as `pkg_dir`), `files` (globs inside
//!   it, default `*.ttf`, `*.otf`; joined with [`LIST_SEP`]), `exclude` (globs to drop, same
//!   format). A glob without a `/` matches the file name at any depth.
//! * Archive sources (`url`, `source`, `asset`, `sha256`) go through [`ArchiveFonts`], the seam
//!   the `archive` provider fills ([`ArchiveFontDownloads`], wired in by [`FontProvider::for_ctx`]):
//!   `url`, or `source = "github:owner/repo"` + `asset` (a regex), with the archive provider's
//!   template, checksum and `dots.lock` rules; `.tar.xz` assets (nerd-fonts) work. A
//!   `FontProvider::new()` has no downloader and says so.
//! * Ownership ledger: `<state>/fonts.json` records, per package, its version, the files
//!   placed and the registry values written. `installed()` reads it and checks that the files
//!   still exist: it runs no process. A font file deleted by hand makes the package missing.
//! * `batch_install`: the packages of one batch are one action, so Linux runs `fc-cache -f`
//!   exactly once, after the last file of the action is placed.
//!
//! Placement is plain file copying, so `exec` runs no process except `fc-cache` (Linux) and
//! `reg` (Windows). The action's `argv` is descriptive (`font install <pkg>...`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::archive::{ArchiveConfig, ArchiveProvider, Fetched, LockPin};
use crate::cargo::{command_env, first_file};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// Joins a list in a [`Spec`] option (`files`, `exclude`).
pub const LIST_SEP: char = '\u{1f}';

const DEFAULT_FILES: &[&str] = &["*.ttf", "*.otf"];
const REG_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts";

/// Fetches and extracts a font package's archive source.
///
/// This is the seam for the `archive` provider: it downloads `spec`'s archive (`url`, or
/// `source` + `asset`, checked against `sha256`) and extracts it into the empty directory
/// `dest`. Font files are then picked from `dest` with the package's `files` globs.
pub trait ArchiveFonts: Send + Sync + std::fmt::Debug {
    fn fetch(&self, ctx: &Ctx, spec: &Spec, dest: &Path) -> Result<()>;
}

/// Stands in when no downloader is plugged in (`FontProvider::new`).
#[derive(Debug, Default)]
pub struct NoArchive;

impl ArchiveFonts for NoArchive {
    fn fetch(&self, _ctx: &Ctx, spec: &Spec, _dest: &Path) -> Result<()> {
        Err(ProviderError::Other(format!(
            "font `{}`: archive sources need a downloader, and this provider has none; \
             use `src` (local font files in the package) instead",
            spec.name
        )))
    }
}

/// The real [`ArchiveFonts`]: the `archive` provider's download, verification and extraction.
///
/// Clones share what was downloaded, so the caller keeps a handle, runs the plan, then reads
/// [`ArchiveFontDownloads::fetched`] to record the rows in `dots.lock` (item `archive:<pkg>`,
/// `rev` = the release tag, like an `archive` package). `pins` are the rows already there: a
/// changed hash under the same tag is `integrity-mismatch`.
#[derive(Debug, Clone, Default)]
pub struct ArchiveFontDownloads {
    os: Option<String>,
    pins: BTreeMap<String, LockPin>,
    fetched: Arc<Mutex<BTreeMap<String, Fetched>>>,
}

impl ArchiveFontDownloads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Act as `os` for `{os}` and per-platform `asset` tables (default: the host).
    pub fn with_os(mut self, os: &str) -> Self {
        self.os = Some(os.to_string());
        self
    }

    /// The hash `dots.lock` recorded for `pkg`'s download.
    pub fn with_lock_pin(mut self, pkg: &str, pin: LockPin) -> Self {
        self.pins.insert(pkg.to_string(), pin);
        self
    }

    /// The downloads that passed verification, by package.
    pub fn fetched(&self) -> BTreeMap<String, Fetched> {
        self.fetched.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl ArchiveFonts for ArchiveFontDownloads {
    fn fetch(&self, ctx: &Ctx, spec: &Spec, dest: &Path) -> Result<()> {
        let cfg = ArchiveConfig::from_options(&|k| {
            spec.get(k)
                .map(str::to_string)
                .or_else(|| (k == "source").then(|| spec.source.clone()).flatten())
        });
        let facts = Facts {
            home: ctx.home.to_string_lossy().into_owned(),
            os: self
                .os
                .clone()
                .unwrap_or_else(|| std::env::consts::OS.to_string()),
            arch: std::env::consts::ARCH.to_string(),
            ..Facts::default()
        };
        let p = ArchiveProvider::new("archive", &spec.name, cfg, &facts)
            .map_err(|e| ProviderError::Other(format!("font `{}`: {e}", spec.name)))?
            .with_dirs(
                &ctx.home.join(".local/share/dots"),
                &ctx.cache_dir,
                &ctx.home.join(".local/bin"),
            )
            .with_lock_pin(self.pins.get(&spec.name).cloned());
        let f = p.fetch_into(ctx, dest)?;
        if let Ok(mut g) = self.fetched.lock() {
            g.insert(spec.name.clone(), f);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct FontProvider {
    /// Overrides the host OS (`macos`, `linux`, `windows`).
    os: Option<String>,
    archive: Box<dyn ArchiveFonts>,
    /// Packages registered ahead of time, used when an op's spec carries no source options.
    packages: BTreeMap<String, Vec<(String, String)>>,
}

impl Default for FontProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl FontProvider {
    pub fn new() -> Self {
        FontProvider {
            os: None,
            archive: Box::new(NoArchive),
            packages: BTreeMap::new(),
        }
    }

    /// A provider whose archive sources are downloaded by [`ArchiveFontDownloads`].
    pub fn for_ctx(_ctx: &Ctx) -> Self {
        Self::new().with_archive(Box::new(ArchiveFontDownloads::new()))
    }

    /// Act as `os` (`macos`, `linux`, `windows`) instead of the host.
    pub fn with_os(mut self, os: &str) -> Self {
        self.os = Some(os.to_string());
        self
    }

    /// Plug in the archive downloader.
    pub fn with_archive(mut self, a: Box<dyn ArchiveFonts>) -> Self {
        self.archive = a;
        self
    }

    /// Register a package's options (`src`, `files`, ...) so a spec without them (a bare
    /// `Spec::new(name)`) still resolves.
    pub fn package(mut self, name: &str, opts: &[(&str, &str)]) -> Self {
        self.packages.insert(
            name.to_string(),
            opts.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        );
        self
    }

    fn os(&self) -> &str {
        self.os.as_deref().unwrap_or(std::env::consts::OS)
    }

    fn opt<'a>(&'a self, spec: &'a Spec, key: &str) -> Option<&'a str> {
        spec.get(key).or_else(|| {
            self.packages
                .get(&spec.name)?
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        })
    }

    fn dir_for(&self, home: &Path, env: &BTreeMap<String, String>, pkg: &str) -> PathBuf {
        font_dir(self.os(), home, env, pkg)
    }

    /// The spec as the package declares it: `spec` plus the options registered with
    /// [`FontProvider::package`].
    fn full_spec(&self, spec: &Spec) -> Spec {
        let mut s = spec.clone();
        for (k, v) in self.packages.get(&spec.name).into_iter().flatten() {
            if s.get(k).is_none() {
                s = s.opt(k, v);
            }
        }
        s
    }

    /// The package's local font files (`src`) are all in the font directory with identical
    /// bytes. Returns the content hash. `None` for an archive source (nothing to compare
    /// against without downloading), a missing file or different bytes.
    fn on_disk(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        self.opt(spec, "src")?;
        let spec = self.full_spec(spec);
        let (files, _g) = self.sources(ctx, &spec).ok()?;
        let dir = self.dir_for(&ctx.home, &ctx.env, &spec.name);
        for (src, fname) in &files {
            let dst = dir.join(fname);
            if !dst.is_file() || sha256_file(&dst).ok()? != sha256_file(src).ok()? {
                return None;
            }
        }
        content_hash(&files).ok()
    }

    /// The font files a spec resolves to: (source file, destination file name).
    fn sources(&self, ctx: &Ctx, spec: &Spec) -> Result<(Sources, Option<TempGuard>)> {
        let files = list_opt(self.opt(spec, "files"))
            .unwrap_or_else(|| DEFAULT_FILES.iter().map(|s| s.to_string()).collect());
        let exclude = list_opt(self.opt(spec, "exclude")).unwrap_or_default();
        let (root, guard) = if let Some(src) = self.opt(spec, "src") {
            let p = Path::new(src);
            let p = match self.opt(spec, "pkg_dir") {
                Some(base) if p.is_relative() => Path::new(base).join(p),
                _ => p.to_path_buf(),
            };
            (p, None)
        } else if ["url", "source", "asset"]
            .iter()
            .any(|k| self.opt(spec, k).is_some())
        {
            let tmp = TempGuard::new(&ctx.cache_dir, &spec.name)?;
            self.archive.fetch(ctx, spec, tmp.path())?;
            (tmp.path().to_path_buf(), Some(tmp))
        } else {
            return Err(ProviderError::Other(format!(
                "font `{}` declares no `src` (local font files) or archive source",
                spec.name
            )));
        };
        let mut found: Vec<(PathBuf, String)> = Vec::new();
        if root.is_file() {
            let name = file_name(&root);
            found.push((root.clone(), name));
        } else if root.is_dir() {
            let mut all = Vec::new();
            walk(&root, &root, &mut all)?;
            for (path, rel) in all {
                let name = file_name(&path);
                let hit = |pats: &[String]| pats.iter().any(|g| glob_match(g, &rel, &name));
                if hit(&files) && !hit(&exclude) {
                    found.push((path, name));
                }
            }
        } else {
            return Err(ProviderError::Other(format!(
                "font `{}`: source {} does not exist",
                spec.name,
                root.display()
            )));
        }
        found.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        for w in found.windows(2) {
            if w[0].1 == w[1].1 {
                return Err(ProviderError::Other(format!(
                    "font `{}`: two files named `{}` ({} and {}); narrow `files` or add `exclude`",
                    spec.name,
                    w[0].1,
                    w[0].0.display(),
                    w[1].0.display()
                )));
            }
        }
        if found.is_empty() {
            return Err(ProviderError::Other(format!(
                "font `{}`: no font files match {:?} in {}",
                spec.name,
                files,
                root.display()
            )));
        }
        Ok((found, guard))
    }
}

/// A scratch directory removed on drop.
/// The font files a spec resolves to: (source file, destination name).
type Sources = Vec<(PathBuf, String)>;

#[derive(Debug)]
pub struct TempGuard(PathBuf);

impl TempGuard {
    fn new(cache: &Path, pkg: &str) -> Result<Self> {
        let dir = cache.join("fonts").join(format!("{pkg}.tmp"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        Ok(TempGuard(dir))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn io_err(p: &Path) -> impl Fn(std::io::Error) -> ProviderError + '_ {
    move |e| ProviderError::Other(format!("{}: {e}", p.display()))
}

fn list_opt(v: Option<&str>) -> Option<Vec<String>> {
    let v = v?;
    let l: Vec<String> = v
        .split(LIST_SEP)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    (!l.is_empty()).then_some(l)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every file below `dir`: (absolute path, `/`-separated path relative to `root`).
fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, String)>) -> Result<()> {
    let rd = std::fs::read_dir(dir).map_err(io_err(dir))?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((p, rel));
        }
    }
    Ok(())
}

/// Case-insensitive glob (`*`, `?`, `**`). A pattern without `/` matches the file name.
fn glob_match(pattern: &str, rel: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let target = if pattern.contains('/') { rel } else { name };
    let t: Vec<char> = target.to_lowercase().chars().collect();
    glob(&p, &t)
}

fn glob(p: &[char], t: &[char]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some('*') => {
            // `**` crosses `/`; a single `*` does not.
            let deep = p.get(1) == Some(&'*');
            let rest = if deep { &p[2..] } else { &p[1..] };
            let rest = if deep && rest.first() == Some(&'/') {
                &rest[1..]
            } else {
                rest
            };
            (0..=t.len()).any(|i| (deep || !t[..i].contains(&'/')) && glob(rest, &t[i..]))
        }
        Some('?') => !t.is_empty() && t[0] != '/' && glob(&p[1..], &t[1..]),
        Some(c) => t.first() == Some(c) && glob(&p[1..], &t[1..]),
    }
}

/// The directory a package's font files go to.
pub fn font_dir(os: &str, home: &Path, env: &BTreeMap<String, String>, pkg: &str) -> PathBuf {
    match os {
        "macos" => home.join("Library/Fonts"),
        "windows" => {
            let local = env
                .get("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData/Local"));
            local.join("Microsoft/Windows/Fonts")
        }
        _ => home.join(".local/share/fonts/dots").join(pkg),
    }
}

fn state_dir(ctx: &Ctx) -> PathBuf {
    if ctx.state_dir.as_os_str().is_empty() {
        ctx.home.join(".local/state/dots")
    } else {
        ctx.state_dir.clone()
    }
}

// ------------------------------------------------------------------------------------ ledger

#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    version: String,
    /// Hash of the source files at install time (`stale_reason`).
    hash: String,
    files: Vec<PathBuf>,
    /// Registry value names written (Windows).
    registry: Vec<String>,
    /// What the files were made from (`source_key`): a changed url, asset or `version` makes
    /// the package stale. Empty in a ledger written before this was recorded: never stale.
    source: String,
}

fn ledger_path(ctx: &Ctx) -> PathBuf {
    state_dir(ctx).join("fonts.json")
}

fn read_ledger(ctx: &Ctx) -> Result<BTreeMap<String, Entry>> {
    let path = ledger_path(ctx);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(io_err(&path)(e)),
    };
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| ProviderError::Other(format!("{}: {e}", path.display())))?;
    let mut out = BTreeMap::new();
    for (name, e) in v["packages"].as_object().into_iter().flatten() {
        let strs = |k: &str| -> Vec<String> {
            e[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        };
        out.insert(
            name.clone(),
            Entry {
                version: e["version"].as_str().unwrap_or_default().to_string(),
                hash: e["hash"].as_str().unwrap_or_default().to_string(),
                files: strs("files").into_iter().map(PathBuf::from).collect(),
                registry: strs("registry"),
                source: e["source"].as_str().unwrap_or_default().to_string(),
            },
        );
    }
    Ok(out)
}

fn write_ledger(ctx: &Ctx, ledger: &BTreeMap<String, Entry>) -> Result<()> {
    let path = ledger_path(ctx);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(io_err(d))?;
    }
    let packages: serde_json::Map<String, Value> = ledger
        .iter()
        .map(|(k, e)| {
            (
                k.clone(),
                json!({
                    "version": e.version,
                    "hash": e.hash,
                    "files": e.files.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>(),
                    "registry": e.registry,
                    "source": e.source,
                }),
            )
        })
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "packages": packages })).unwrap_or_default();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text + "\n").map_err(io_err(&tmp))?;
    std::fs::rename(&tmp, &path).map_err(io_err(&path))
}

/// The part of a package's declaration that decides which bytes it installs, for archive
/// sources (`url`, `source`, `asset`, `sha256`, `version`). A bump of any of them changes it.
fn source_key(spec: &Spec) -> String {
    ["url", "source", "asset", "sha256", "version"]
        .iter()
        .filter_map(|k| spec.get(k).map(|v| format!("{k}={v}")))
        .collect::<Vec<_>>()
        .join(";")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(p: &Path) -> Result<String> {
    let bytes = std::fs::read(p).map_err(io_err(p))?;
    Ok(hex(&Sha256::digest(&bytes)))
}

/// One hash over the names and contents of the source files.
fn content_hash(files: &[(PathBuf, String)]) -> Result<String> {
    let mut h = Sha256::new();
    for (p, name) in files {
        h.update(name.as_bytes());
        h.update([0]);
        h.update(sha256_file(p)?.as_bytes());
        h.update([0]);
    }
    Ok(hex(&h.finalize()))
}

// ------------------------------------------------------------------------------- system tools

/// `DOTS_SYSTEM_TOOLS=<dir>` redirects the tools to `<dir>/<name>` (sandboxed runs and tests,
/// the same switch the settings phase honors). Otherwise the known locations; `None` when the
/// tool is not installed.
pub(crate) fn tool(ctx: &Ctx, name: &str) -> Option<PathBuf> {
    if let Some(d) = ctx.env.get("DOTS_SYSTEM_TOOLS").filter(|v| !v.is_empty()) {
        return Some(Path::new(d).join(name));
    }
    match name {
        "reg" => {
            let root = ctx
                .env
                .get("SystemRoot")
                .map(String::as_str)
                .unwrap_or(r"C:\Windows");
            Some(Path::new(root).join("System32").join("reg.exe"))
        }
        _ => first_file([
            PathBuf::from("/usr/bin").join(name),
            PathBuf::from("/usr/local/bin").join(name),
            PathBuf::from("/bin").join(name),
            PathBuf::from("/run/current-system/sw/bin").join(name),
            ctx.home.join(".nix-profile/bin").join(name),
        ]),
    }
}

fn run_tool(ctx: &Ctx, name: &str, args: &[&str], log: &mut String) -> bool {
    let Some(bin) = tool(ctx, name) else {
        log.push_str(&format!("warning: `{name}` not found, skipped\n"));
        return true;
    };
    let cmd = Cmd::new(bin)
        .args(args.iter().copied())
        .envs(&command_env(ctx, None));
    log.push_str(&format!("$ {}\n", cmd.line()));
    match ctx.runner.run(&cmd) {
        Ok(o) => {
            log.push_str(&o.stdout);
            log.push_str(&o.stderr);
            if !o.success() {
                log.push_str(&format!("exit status {}\n", o.status));
            }
            o.success()
        }
        Err(e) => {
            log.push_str(&format!("error: {e}\n"));
            false
        }
    }
}

fn reg_name(file: &Path) -> String {
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let kind = if ext == "otf" { "OpenType" } else { "TrueType" };
    format!("{stem} ({kind})")
}

// -------------------------------------------------------------------------------- the provider

impl Provider for FontProvider {
    fn id(&self) -> &'static str {
        "font"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: true,
            // The version is a label (a release tag, or the package's own); it is recorded.
            exact_version: Support::Limited,
            pin: false,
            needs_root: false,
            uninstall: true,
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        let os = self.os.as_deref().unwrap_or(facts.os.as_str());
        match os {
            "macos" | "linux" | "windows" => Availability::Ready {
                bin_path: font_dir(os, Path::new(&facts.home), &BTreeMap::new(), ""),
            },
            _ => Availability::Unsupported,
        }
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let mut out: BTreeMap<String, Installed> = read_ledger(ctx)?
            .into_iter()
            .filter(|(_, e)| !e.files.is_empty() && e.files.iter().all(|f| f.is_file()))
            .map(|(name, e)| {
                (
                    name,
                    Installed {
                        version: if e.version.is_empty() {
                            "local".into()
                        } else {
                            e.version
                        },
                        pinned: false,
                        source: None,
                    },
                )
            })
            .collect();
        // Fonts already in the font directory with the bytes the package ships (an earlier
        // manual install): installed, and left as they are. Only packages with local files
        // (`src`) can be compared without a download; an archive source is compared when
        // it is installed, and its identical files are taken over then.
        for name in self.packages.keys() {
            if out.contains_key(name) {
                continue;
            }
            let spec = Spec::new(name);
            if let Some(hash) = self.on_disk(ctx, &spec) {
                out.insert(
                    name.clone(),
                    Installed {
                        version: hash[..12].to_string(),
                        pinned: false,
                        source: None,
                    },
                );
            }
        }
        Ok(out)
    }

    fn latest(&self, _ctx: &Ctx, _specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        Ok(BTreeMap::new())
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let mut actions: Vec<Action> = Vec::new();
        for op in ops {
            let verb = match op.kind {
                OpKind::Install => "install",
                OpKind::Upgrade => "upgrade",
                OpKind::Remove => "remove",
                OpKind::Pin | OpKind::Unpin => {
                    return Err(ProviderError::Other(
                        "font cannot pin: a font package has no moving version".into(),
                    ));
                }
            };
            match actions.iter_mut().find(|a| a.kind == op.kind) {
                Some(a) => {
                    a.argv.push(op.spec.name.clone());
                    a.ops.push(op.clone());
                }
                None => actions.push(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv: vec!["font".into(), verb.into(), op.spec.name.clone()],
                    needs_root: false,
                }),
            }
        }
        Ok(actions)
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        if ctx.dry_run {
            return Ok(Outcome {
                success: true,
                log: None,
            });
        }
        let os = self.os().to_string();
        let mut ledger = read_ledger(ctx)?;
        let mut log = String::new();
        let mut failures: Vec<String> = Vec::new();
        // A download that failed verification keeps its own code (a lone failure).
        let mut integrity = false;
        let mut changed = false;
        for op in &action.ops {
            let name = &op.spec.name;
            log.push_str(&format!("== {} {name}\n", verb(op.kind)));
            let res = match op.kind {
                OpKind::Remove => self.remove(ctx, &mut ledger, name, &mut log).map(|()| true),
                _ => self.place(ctx, &mut ledger, op, &mut log),
            };
            match res {
                Ok(c) => changed |= c,
                Err(e) => {
                    integrity |= matches!(
                        e,
                        ProviderError::Coded {
                            code: "integrity-mismatch",
                            ..
                        }
                    );
                    log.push_str(&format!("failed: {e}\n"));
                    failures.push(format!("{name}: {e}"));
                }
            }
        }
        write_ledger(ctx, &ledger)?;
        // One cache refresh for the whole action, after the last file is in place.
        if changed && os == "linux" && !run_tool(ctx, "fc-cache", &["-f"], &mut log) {
            failures.push("`fc-cache -f` failed".into());
        }
        let log_path = write_log(ctx, action, &log);
        if failures.is_empty() {
            Ok(Outcome {
                success: true,
                log: log_path,
            })
        } else {
            Err(ProviderError::Coded {
                code: if integrity && failures.len() == 1 {
                    "integrity-mismatch"
                } else {
                    "font-install-failed"
                },
                message: failures.join("; "),
                log: log_path,
            })
        }
    }

    fn stale_reason(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        if self.opt(spec, "src").is_none() {
            // An archive source: what it was installed from is what the ledger remembers.
            let ledger = read_ledger(ctx).ok()?;
            let entry = ledger.get(&spec.name)?;
            let spec = self.full_spec(spec);
            return (!entry.source.is_empty() && entry.source != source_key(&spec))
                .then(|| "font source changed".to_string());
        }
        let ledger = read_ledger(ctx).ok()?;
        let entry = ledger.get(&spec.name)?;
        let (files, _g) = self.sources(ctx, spec).ok()?;
        let now = content_hash(&files).ok()?;
        (now != entry.hash).then(|| "font files changed".to_string())
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        Ok(Vec::new())
    }

    fn owner_of(&self, ctx: &Ctx, paths: &[PathBuf]) -> Result<BTreeMap<PathBuf, String>> {
        let ledger = read_ledger(ctx)?;
        Ok(paths
            .iter()
            .filter_map(|p| {
                ledger
                    .iter()
                    .find(|(_, e)| e.files.contains(p))
                    .map(|(n, _)| (p.clone(), n.clone()))
            })
            .collect())
    }
}

fn verb(k: OpKind) -> &'static str {
    match k {
        OpKind::Install => "install",
        OpKind::Upgrade => "upgrade",
        OpKind::Remove => "remove",
        OpKind::Pin => "pin",
        OpKind::Unpin => "unpin",
    }
}

fn write_log(ctx: &Ctx, action: &Action, text: &str) -> Option<PathBuf> {
    if ctx.log_dir.as_os_str().is_empty() {
        return None;
    }
    std::fs::create_dir_all(&ctx.log_dir).ok()?;
    let first = action
        .ops
        .first()
        .map(|o| o.spec.name.as_str())
        .unwrap_or("font");
    let p = ctx
        .log_dir
        .join(format!("{first}.{}.log", verb(action.kind)));
    std::fs::write(&p, text).ok()?;
    Some(p)
}

impl FontProvider {
    /// Install or upgrade one package: copy its files, drop files it owned before that it no
    /// longer ships, register on Windows, update the ledger.
    fn place(
        &self,
        ctx: &Ctx,
        ledger: &mut BTreeMap<String, Entry>,
        op: &Op,
        log: &mut String,
    ) -> Result<bool> {
        let name = &op.spec.name;
        // The release to download: the `version` key, else the package's own version.
        let mut spec = op.spec.clone();
        if spec.get("version").is_none()
            && let Some(v) = &op.version
        {
            spec = spec.opt("version", v);
        }
        let (files, _guard) = self.sources(ctx, &spec)?;
        let hash = content_hash(&files)?;
        let dir = self.dir_for(&ctx.home, &ctx.env, name);
        std::fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let old = ledger.get(name).cloned().unwrap_or_default();
        let mut placed: Vec<PathBuf> = Vec::new();
        let mut copied = false;
        for (src, fname) in &files {
            let dst = dir.join(fname);
            let owned = old.files.contains(&dst)
                || ledger
                    .iter()
                    .any(|(n, e)| n != name && e.files.contains(&dst));
            let identical = dst.is_file() && sha256_file(&dst)? == sha256_file(src)?;
            if dst.exists() && !owned && !identical {
                return Err(ProviderError::Other(format!(
                    "{} exists and is not a font dots placed; move it away first",
                    dst.display()
                )));
            }
            if identical {
                // Already there with these bytes (placed before, or by hand): taken over into
                // the ledger, not written again.
                log.push_str(&format!("already in place {}\n", dst.display()));
            } else {
                std::fs::copy(src, &dst).map_err(io_err(&dst))?;
                copied = true;
                log.push_str(&format!("placed {}\n", dst.display()));
            }
            placed.push(dst);
        }
        let mut registry: Vec<String> = Vec::new();
        if self.os() == "windows" {
            for f in &placed {
                let n = reg_name(f);
                let ok = run_tool(
                    ctx,
                    "reg",
                    &[
                        "add",
                        REG_KEY,
                        "/v",
                        &n,
                        "/t",
                        "REG_SZ",
                        "/d",
                        &f.to_string_lossy(),
                        "/f",
                    ],
                    log,
                );
                if !ok {
                    return Err(ProviderError::Other(format!(
                        "could not register {n} in the registry"
                    )));
                }
                registry.push(n);
            }
        }
        // Files and registry values of the previous version that this one no longer has.
        for f in old.files.iter().filter(|f| !placed.contains(f)) {
            let _ = std::fs::remove_file(f);
            log.push_str(&format!("removed {}\n", f.display()));
        }
        for n in old.registry.iter().filter(|n| !registry.contains(n)) {
            run_tool(ctx, "reg", &["delete", REG_KEY, "/v", n, "/f"], log);
        }
        let version = spec
            .get("version")
            .map(str::to_string)
            .unwrap_or_else(|| hash[..12].to_string());
        ledger.insert(
            name.clone(),
            Entry {
                version,
                hash,
                files: placed,
                registry,
                source: source_key(&spec),
            },
        );
        Ok(copied)
    }

    fn remove(
        &self,
        ctx: &Ctx,
        ledger: &mut BTreeMap<String, Entry>,
        name: &str,
        log: &mut String,
    ) -> Result<()> {
        let Some(entry) = ledger.remove(name) else {
            log.push_str("not owned by dots, nothing to remove\n");
            return Ok(());
        };
        for f in &entry.files {
            match std::fs::remove_file(f) {
                Ok(()) => log.push_str(&format!("removed {}\n", f.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_err(f)(e)),
            }
        }
        for n in &entry.registry {
            run_tool(ctx, "reg", &["delete", REG_KEY, "/v", n, "/f"], log);
        }
        if self.os() == "linux" {
            // The per-package directory; only if empty.
            let _ = std::fs::remove_dir(self.dir_for(&ctx.home, &ctx.env, name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*.ttf", "a/b/Foo.TTF", "Foo.TTF"));
        assert!(!glob_match("*.ttf", "Foo.otf", "Foo.otf"));
        assert!(glob_match("static/*.ttf", "static/A.ttf", "A.ttf"));
        assert!(!glob_match("static/*.ttf", "static/x/A.ttf", "A.ttf"));
        assert!(glob_match("**/A.ttf", "x/y/A.ttf", "A.ttf"));
        assert!(glob_match(
            "Caskaydia*Italic*",
            "CaskaydiaCove-BoldItalic.ttf",
            "CaskaydiaCove-BoldItalic.ttf"
        ));
    }
}
