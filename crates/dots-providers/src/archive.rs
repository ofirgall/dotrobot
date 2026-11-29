//! The `archive` provider (alias `github-release`): a release asset or URL, downloaded,
//! verified, and placed in an owned user-level directory (ARCHITECTURE 5.2.5).
//!
//! One instance exists per package (like `script`), built from its `[providers.archive]` table.
//!
//! * **Source.** `url` is a template (`{version}`, `{tag}`, `{os}`, `{arch}`, `{data}`, `{home}`,
//!   with filters: `{arch|go}` is `amd64`/`arm64`, `{arch|x64}` is `x64`/`arm64`, `{os|raw}` is
//!   `macos` instead of `darwin`). A GitHub `source = "github:owner/repo"` (or `repo`) picks
//!   the release asset whose name matches the `asset` regex (one regex, or a table keyed
//!   `<os>-<arch>`).
//! * **Version.** The package's version, else `latest`: the GitHub latest release, or the
//!   `latest = { url, parse }` document. Without either, a template with no `{version}` is
//!   installed as version `latest`.
//! * **Integrity.** A checksum the publisher gives (`sha256` literal or `{ url, parse }`, the
//!   GitHub asset digest, or a checksums file in the release) is verified first. The SHA-256 of
//!   what was downloaded is then checked against the hash `dots.lock` recorded for the same
//!   tag (a republished asset is `integrity-mismatch`) and handed to the caller
//!   ([`ArchiveProvider::fetched`]) to record on first install (trust on first use). All of it
//!   is [`verify_download`], a pure function, so the shared download-verification helper can
//!   replace it.
//! * **Asset type** (from the file name, or `kind`): `tar.gz`/`tgz`/`tar` and `zip` are
//!   extracted (`extract = { strip, to }`, default `<data>/archive/<pkg>`) and `bins` (paths
//!   inside the directory) are linked into `~/.local/bin`; a single binary is placed under
//!   that name; a `.deb` is `dpkg -i` as a root action.
//! * **State.** A receipt per package under `<data>/archive/receipts`; `installed()` reads it
//!   and runs nothing. The directory is owned: it is only replaced when a receipt says dots
//!   made it (or it is empty).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cargo::{first_file, native};
use crate::script::normalize_hash;
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// Where a document is read from and how a value is picked out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub url: String,
    /// `regex:<re>` (group `version`/`hash`, else group 1), `json:<dotted.path>`, `sums` (a
    /// checksums file: the line of the asset), or none (the trimmed first line).
    pub parse: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checksum {
    Literal(String),
    Remote(Remote),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asset {
    Pattern(String),
    /// `<os>-<arch>` (or `<os>`, or `default`) to a regex.
    PerPlatform(BTreeMap<String, String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tar,
    TarGz,
    Zip,
    Binary,
    Deb,
    Vsix,
}

/// One package's `[providers.archive]` table.
#[derive(Debug, Clone, Default)]
pub struct ArchiveConfig {
    pub url: Option<String>,
    /// `owner/repo` of a GitHub release.
    pub repo: Option<String>,
    pub asset: Option<Asset>,
    pub sha256: Option<Checksum>,
    pub latest: Option<Remote>,
    pub strip: usize,
    pub to: Option<String>,
    /// Paths inside the extracted directory to link into the bin directory.
    pub bins: Vec<String>,
    pub kind: Option<Kind>,
}

/// What the lock remembers of an earlier download: the version (tag) and the hash it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockPin {
    pub version: String,
    pub sha256: String,
}

/// What the last install downloaded, for the caller to record in `dots.lock` (the `rev` of the
/// row is `tag`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub version: String,
    pub tag: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default)]
struct Dirs {
    data: PathBuf,
    cache: PathBuf,
    bin: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ArchiveProvider {
    id: &'static str,
    pkg: String,
    cfg: ArchiveConfig,
    os: String,
    arch: String,
    home: PathBuf,
    dirs: Dirs,
    dpkg: Option<PathBuf>,
    lock_pin: Option<LockPin>,
    fetched: Arc<Mutex<Option<Fetched>>>,
}

impl ArchiveProvider {
    /// `id` is `archive` or `github-release` (the alias registers under its own name).
    pub fn new(id: &'static str, pkg: &str, cfg: ArchiveConfig, facts: &Facts) -> Result<Self> {
        if cfg.url.is_none() && cfg.repo.is_none() {
            return Err(ProviderError::Other(format!(
                "archive: `{pkg}` needs a `url` or a GitHub `source`"
            )));
        }
        if cfg.repo.is_some() && cfg.asset.is_none() {
            return Err(ProviderError::Other(format!(
                "archive: `{pkg}` names a GitHub release but no `asset` regex"
            )));
        }
        let home = PathBuf::from(&facts.home);
        Ok(ArchiveProvider {
            id,
            pkg: pkg.to_string(),
            cfg,
            os: facts.os.clone(),
            arch: facts.arch.clone(),
            home: home.clone(),
            dirs: Dirs {
                data: home.join(".local/share/dots"),
                cache: home.join(".cache/dots"),
                bin: home.join(".local/bin"),
            },
            dpkg: None,
            lock_pin: None,
            fetched: Arc::default(),
        })
    }

    /// The dots data directory (`{data}`, receipts), cache directory (downloaded `.deb`s) and
    /// the directory bins are linked into.
    pub fn with_dirs(mut self, data: &Path, cache: &Path, bin: &Path) -> Self {
        self.dirs = Dirs {
            data: data.to_path_buf(),
            cache: cache.to_path_buf(),
            bin: bin.to_path_buf(),
        };
        self
    }

    /// Where `dpkg` is (default: its known locations).
    pub fn with_dpkg(mut self, dpkg: impl Into<PathBuf>) -> Self {
        self.dpkg = Some(dpkg.into());
        self
    }

    /// The hash `dots.lock` recorded for this package's download.
    pub fn with_lock_pin(mut self, pin: Option<LockPin>) -> Self {
        self.lock_pin = pin;
        self
    }

    /// The download of the last install or upgrade, once it passed every check.
    pub fn fetched(&self) -> Option<Fetched> {
        self.fetched.lock().ok().and_then(|g| g.clone())
    }

    pub fn package(&self) -> &str {
        &self.pkg
    }

    /// The asset type the config implies, when it can be known before downloading.
    fn static_kind(&self) -> Option<Kind> {
        if self.cfg.kind.is_some() {
            return self.cfg.kind;
        }
        let name = match (&self.cfg.url, &self.cfg.asset) {
            (Some(u), _) => url_file_name(u),
            (None, Some(Asset::Pattern(p))) => p.clone(),
            (None, Some(Asset::PerPlatform(m))) => m.values().next().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        let n = name
            .trim_end_matches(['$', ')', '?', '*'])
            .trim_end_matches("\\b")
            .to_ascii_lowercase()
            .replace("\\.", ".");
        kind_of_name(&n)
    }

    fn is_deb(&self) -> bool {
        self.static_kind() == Some(Kind::Deb)
    }

    fn dpkg_bin(&self) -> Option<PathBuf> {
        match &self.dpkg {
            Some(p) => Some(p.clone()),
            None => first_file([PathBuf::from("/usr/bin/dpkg"), PathBuf::from("/bin/dpkg")]),
        }
    }

    fn receipt_path(&self) -> PathBuf {
        self.dirs
            .data
            .join("archive/receipts")
            .join(format!("{}.json", self.pkg.replace(['/', '\\'], "_")))
    }

    fn deb_path(&self) -> PathBuf {
        self.dirs
            .cache
            .join("archive")
            .join(self.pkg.replace(['/', '\\'], "_"))
            .join(format!("{}.deb", self.pkg.replace(['/', '\\'], "_")))
    }

    fn vars(&self, ctx_home: &Path, version: &str, tag: &str) -> Vars {
        Vars {
            os: self.os.clone(),
            arch: self.arch.clone(),
            data: self.dirs.data.to_string_lossy().into_owned(),
            home: ctx_home.to_string_lossy().into_owned(),
            pkg: self.pkg.clone(),
            version: version.to_string(),
            tag: tag.to_string(),
        }
    }

    /// The directory an extracted archive goes into.
    fn dest(&self, ctx_home: &Path, v: &Vars) -> Result<PathBuf> {
        let to = match &self.cfg.to {
            Some(t) => {
                let t = expand(t, v, true)?;
                match t.strip_prefix("~/") {
                    Some(rest) => ctx_home.join(rest),
                    None => PathBuf::from(t),
                }
            }
            None => self
                .dirs
                .data
                .join("archive")
                .join(self.pkg.replace(['/', '\\'], "_")),
        };
        let to = native(&to);
        let inside = |base: &Path| to.starts_with(base) && to != base;
        if !(inside(ctx_home) || inside(&self.dirs.data)) {
            return Err(ProviderError::Other(format!(
                "archive: `extract.to` of `{}` ({}) must be inside your home directory: dots \
                 installs archives without root",
                self.pkg,
                to.display()
            )));
        }
        if to.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ProviderError::Other(format!(
                "archive: `extract.to` of `{}` contains `..`",
                self.pkg
            )));
        }
        Ok(to)
    }

    /// The asset's regex for this machine.
    fn asset_regex(&self) -> Result<String> {
        match &self.cfg.asset {
            Some(Asset::Pattern(p)) => Ok(p.clone()),
            Some(Asset::PerPlatform(m)) => {
                let key = format!("{}-{}", self.os, self.arch);
                m.get(&key)
                    .or_else(|| m.get(&self.os))
                    .or_else(|| m.get("default"))
                    .cloned()
                    .ok_or_else(|| {
                        ProviderError::Other(format!(
                            "archive: `{}` has no `asset` for {key} (has {})",
                            self.pkg,
                            m.keys().cloned().collect::<Vec<_>>().join(", ")
                        ))
                    })
            }
            None => Err(ProviderError::Other(format!(
                "archive: `{}` has no `asset`",
                self.pkg
            ))),
        }
    }

    /// Work out what to download for `version` (or the latest). Reads the network, never the
    /// disk.
    fn resolve(&self, ctx: &Ctx, version: Option<&str>) -> Result<Resolved> {
        if ctx.offline {
            return Err(ProviderError::Other(format!(
                "`{}` needs a download, but dots is offline",
                self.pkg
            )));
        }
        if let Some(repo) = &self.cfg.repo {
            return self.resolve_github(ctx, repo, version);
        }
        let url_tpl = self.cfg.url.as_deref().unwrap_or_default();
        let version = match version {
            Some(v) => norm_version(v).to_string(),
            None => match &self.cfg.latest {
                Some(r) => self
                    .remote_value(ctx, r, None, &self.vars(&self.home, "", ""))?
                    .map(|v| norm_version(&v).to_string())
                    .ok_or_else(|| {
                        ProviderError::Other(format!(
                            "archive: could not read the latest version of `{}` from {}",
                            self.pkg, r.url
                        ))
                    })?,
                None if url_tpl.contains("{version}") || url_tpl.contains("{tag}") => {
                    return Err(ProviderError::Other(format!(
                        "archive: `{}` has a version in its url but no version and no `latest`",
                        self.pkg
                    )));
                }
                None => "latest".to_string(),
            },
        };
        let tag = match version.as_str() {
            "latest" => "latest".to_string(),
            v => format!("v{v}"),
        };
        let v = self.vars(&self.home, &version, &tag);
        let url = expand(url_tpl, &v, false)?;
        let file = url_file_name(&url);
        let published = match &self.cfg.sha256 {
            Some(Checksum::Literal(h)) => Some(
                normalize_hash(h)
                    .ok_or_else(|| ProviderError::Other(format!("archive: bad sha256 `{h}`")))?,
            ),
            Some(Checksum::Remote(r)) => self
                .remote_value(ctx, r, Some(&file), &v)?
                .and_then(|h| normalize_hash(&h)),
            None => None,
        };
        Ok(Resolved {
            version,
            tag,
            url,
            file,
            published,
        })
    }

    fn resolve_github(&self, ctx: &Ctx, repo: &str, version: Option<&str>) -> Result<Resolved> {
        let api = |path: &str| format!("https://api.github.com/repos/{repo}/{path}");
        let release: Value = match version {
            None => json_of(
                &ctx.fetcher.fetch(&api("releases/latest"))?,
                &api("releases/latest"),
            )?,
            Some(v) => {
                let nv = norm_version(v);
                let mut cands: Vec<String> = vec![v.to_string(), format!("v{nv}"), nv.to_string()];
                cands.dedup();
                let mut last = None;
                let mut found = None;
                for t in &cands {
                    let u = api(&format!("releases/tags/{t}"));
                    match ctx.fetcher.fetch(&u) {
                        Ok(b) => {
                            found = Some(json_of(&b, &u)?);
                            break;
                        }
                        Err(e) => last = Some(e),
                    }
                }
                found.ok_or_else(|| {
                    last.unwrap_or_else(|| ProviderError::Other("no release".into()))
                })?
            }
        };
        let tag = release
            .get("tag_name")
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Other(format!("{repo}: release has no tag_name")))?
            .to_string();
        let assets: Vec<&Value> = release
            .get("assets")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        let name_of = |a: &Value| {
            a.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let pat = self.asset_regex()?;
        let re = regex::Regex::new(&pat).map_err(|e| {
            ProviderError::Other(format!("archive: invalid asset regex `{pat}`: {e}"))
        })?;
        let hits: Vec<&&Value> = assets.iter().filter(|a| re.is_match(&name_of(a))).collect();
        let asset = match hits.as_slice() {
            [one] => **one,
            [] => {
                return Err(ProviderError::Other(format!(
                    "archive: no asset of {repo} {tag} matches `{pat}` (assets: {})",
                    assets
                        .iter()
                        .map(|a| name_of(a))
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            many => {
                return Err(ProviderError::Other(format!(
                    "archive: `{pat}` matches {} assets of {repo} {tag}: {}",
                    many.len(),
                    many.iter()
                        .map(|a| name_of(a))
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        };
        let file = name_of(asset);
        let url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Other(format!("{file}: no download url")))?
            .to_string();
        // The publisher's checksum: an author pin, the asset's digest, or a checksums file.
        let v = self.vars(&self.home, norm_version(&tag), &tag);
        let mut published = match &self.cfg.sha256 {
            Some(Checksum::Literal(h)) => normalize_hash(h),
            Some(Checksum::Remote(r)) => self
                .remote_value(ctx, r, Some(&file), &v)?
                .and_then(|h| normalize_hash(&h)),
            None => None,
        };
        if published.is_none() {
            published = asset
                .get("digest")
                .and_then(Value::as_str)
                .and_then(normalize_hash);
        }
        if published.is_none() {
            let lower = file.to_ascii_lowercase();
            let sibling = assets.iter().find(|a| {
                let n = name_of(a).to_ascii_lowercase();
                [".sha256", ".sha256sum", ".sha256.txt"]
                    .iter()
                    .any(|s| n == format!("{lower}{s}"))
            });
            let sums = assets.iter().find(|a| {
                let n = name_of(a).to_ascii_lowercase();
                (n.contains("checksum") || n.contains("sha256sum"))
                    && ![".sig", ".asc", ".pem", ".sbom", ".json"]
                        .iter()
                        .any(|s| n.ends_with(s))
            });
            for a in sibling.into_iter().chain(sums) {
                if let Some(u) = a.get("browser_download_url").and_then(Value::as_str)
                    && let Ok(b) = ctx.fetcher.fetch(u)
                    && let Some(h) =
                        parse_value(&String::from_utf8_lossy(&b), Some("sums"), Some(&file))
                            .and_then(|h| normalize_hash(&h))
                {
                    published = Some(h);
                    break;
                }
            }
        }
        Ok(Resolved {
            version: norm_version(&tag).to_string(),
            tag,
            url,
            file,
            published,
        })
    }

    /// Fetch `r.url` (template-expanded) and pick the value out of it.
    fn remote_value(
        &self,
        ctx: &Ctx,
        r: &Remote,
        asset: Option<&str>,
        v: &Vars,
    ) -> Result<Option<String>> {
        let url = expand(&r.url, v, true)?;
        let body = ctx.fetcher.fetch(&url)?;
        Ok(parse_value(
            &String::from_utf8_lossy(&body),
            r.parse.as_deref(),
            asset,
        ))
    }

    fn log(&self, ctx: &Ctx, kind: OpKind, text: &str) -> Result<PathBuf> {
        let path = ctx.log_dir.join(format!(
            "{}.{}.log",
            self.pkg.replace(['/', '\\'], "_"),
            format!("{kind:?}").to_lowercase()
        ));
        fs::create_dir_all(&ctx.log_dir)
            .and_then(|()| fs::write(&path, text))
            .map_err(|e| ProviderError::Other(format!("cannot write {}: {e}", path.display())))?;
        Ok(path)
    }

    fn read_receipt(&self) -> Option<Receipt> {
        let text = fs::read_to_string(self.receipt_path()).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        Some(Receipt {
            version: s("version")?,
            tag: s("tag").unwrap_or_default(),
            url: s("url").unwrap_or_default(),
            sha256: s("sha256").unwrap_or_default(),
            dest: s("dest").map(PathBuf::from),
            links: v
                .get("links")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(PathBuf::from))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    fn write_receipt(&self, r: &Receipt) -> Result<()> {
        let path = self.receipt_path();
        let json = serde_json::json!({
            "version": r.version,
            "tag": r.tag,
            "url": r.url,
            "sha256": r.sha256,
            "dest": r.dest.as_ref().map(|d| d.to_string_lossy().into_owned()),
            "links": r.links.iter().map(|l| l.to_string_lossy().into_owned()).collect::<Vec<_>>(),
        });
        fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
            .and_then(|()| {
                fs::write(
                    &path,
                    serde_json::to_string_pretty(&json).unwrap_or_default(),
                )
            })
            .map_err(|e| ProviderError::Other(format!("cannot write {}: {e}", path.display())))
    }

    fn install(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let version = action.ops.first().and_then(|o| o.version.as_deref());
        let mut log = format!("# {} {}\n", self.pkg, version.unwrap_or("latest"));
        let res = self.resolve(ctx, version)?;
        log.push_str(&format!("# download {}\n", res.url));
        let bytes = ctx.fetcher.fetch(&res.url)?;
        let sha = verify_download(
            &res.url,
            &bytes,
            res.published.as_deref(),
            self.lock_pin.as_ref(),
            &res.version,
        )?;
        log.push_str(&format!("# sha256 {sha}\n"));
        let kind = match self.cfg.kind {
            Some(k) => k,
            None => kind_of_name(&res.file.to_ascii_lowercase()).ok_or_else(|| {
                ProviderError::Other(format!(
                    "archive: `{}` is not a supported archive type (tar.gz, tgz, tar, zip, a \
                     single binary, .deb); set `kind` to treat it as one of them",
                    res.file
                ))
            })?,
        };
        let v = self.vars(&self.home, &res.version, &res.tag);
        let mut receipt = Receipt {
            version: res.version.clone(),
            tag: res.tag.clone(),
            url: res.url.clone(),
            sha256: sha.clone(),
            dest: None,
            links: Vec::new(),
        };
        match kind {
            Kind::Deb => {
                let path = self.deb_path();
                fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
                    .and_then(|()| fs::write(&path, &bytes))
                    .map_err(|e| {
                        ProviderError::Other(format!("cannot write {}: {e}", path.display()))
                    })?;
                let cmd = Cmd::from_argv(&action.argv)
                    .ok_or_else(|| ProviderError::Other("empty argv".into()))?
                    .envs(&crate::cargo::command_env(ctx, None));
                let out = ctx.runner.run(&cmd)?;
                log.push_str(&format!(
                    "$ {}\n{}{}# exit status {}\n",
                    action.argv.join(" "),
                    out.stdout,
                    out.stderr,
                    out.status
                ));
                if out.success() {
                    self.write_receipt(&receipt)?;
                    self.record(&res, &sha);
                }
                return Ok(Outcome {
                    success: out.success(),
                    log: Some(self.log(ctx, action.kind, &log)?),
                });
            }
            Kind::Vsix => {
                return Err(ProviderError::Other(format!(
                    "archive: `{}` is a .vsix; installing it is handed to the vscode-ext provider, \
                     which is not available yet",
                    self.pkg
                )));
            }
            _ => {}
        }
        let dest = self.dest(&self.home, &v)?;
        let owned = self
            .read_receipt()
            .is_some_and(|r| r.dest.as_deref() == Some(&dest));
        let tmp = sibling(&dest, "dots-new");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)
            .map_err(|e| ProviderError::Other(format!("cannot create {}: {e}", tmp.display())))?;
        let placed = match kind {
            Kind::Binary => {
                let name = self
                    .cfg
                    .bins
                    .first()
                    .map(|b| file_name_of(b))
                    .unwrap_or_else(|| self.pkg.clone());
                let name = if cfg!(windows) && !name.to_ascii_lowercase().ends_with(".exe") {
                    format!("{name}.exe")
                } else {
                    name
                };
                write_file(&tmp.join(&name), &bytes, Some(0o755))
            }
            Kind::TarGz => untar(&bytes, true, &tmp, self.cfg.strip),
            Kind::Tar => untar(&bytes, false, &tmp, self.cfg.strip),
            Kind::Zip => unzip(&bytes, &tmp, self.cfg.strip),
            Kind::Deb | Kind::Vsix => unreachable!(),
        };
        if let Err(e) = placed {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        if dest.exists() {
            let empty = fs::read_dir(&dest).is_ok_and(|mut d| d.next().is_none());
            if !owned && !empty {
                let _ = fs::remove_dir_all(&tmp);
                return Err(ProviderError::Other(format!(
                    "archive: {} already exists and dots did not create it; move it away or \
                     change `extract.to` of `{}`",
                    dest.display(),
                    self.pkg
                )));
            }
            fs::remove_dir_all(&dest).map_err(|e| {
                ProviderError::Other(format!("cannot replace {}: {e}", dest.display()))
            })?;
        }
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p)
                .map_err(|e| ProviderError::Other(format!("cannot create {}: {e}", p.display())))?;
        }
        fs::rename(&tmp, &dest).map_err(|e| {
            ProviderError::Other(format!("cannot move into {}: {e}", dest.display()))
        })?;
        // Links: the declared `bins`, or the one placed binary.
        let wanted: Vec<String> = if kind == Kind::Binary {
            vec![
                fs::read_dir(&dest)
                    .ok()
                    .and_then(|mut d| d.next())
                    .and_then(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ]
        } else {
            self.cfg.bins.clone()
        };
        // Links of an earlier version that this one no longer has.
        if let Some(old) = self.read_receipt() {
            for l in old.links {
                remove_link(&l);
            }
        }
        for rel in wanted {
            let target = dest.join(&rel);
            if !target.is_file() {
                return Err(ProviderError::Other(format!(
                    "archive: `{rel}` is not in the archive of `{}` (looked in {})",
                    self.pkg,
                    dest.display()
                )));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
            }
            let link = self.dirs.bin.join(file_name_of(&rel));
            link_bin(&target, &link)?;
            log.push_str(&format!(
                "# link {} -> {}\n",
                link.display(),
                target.display()
            ));
            receipt.links.push(link);
        }
        log.push_str(&format!("# installed into {}\n", dest.display()));
        receipt.dest = Some(dest);
        self.write_receipt(&receipt)?;
        self.record(&res, &sha);
        Ok(Outcome {
            success: true,
            log: Some(self.log(ctx, action.kind, &log)?),
        })
    }

    fn record(&self, res: &Resolved, sha: &str) {
        if let Ok(mut g) = self.fetched.lock() {
            *g = Some(Fetched {
                version: res.version.clone(),
                tag: res.tag.clone(),
                url: res.url.clone(),
                sha256: sha.to_string(),
            });
        }
    }

    fn remove(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let mut log = format!("# remove {}\n", self.pkg);
        if self.is_deb() {
            let cmd = Cmd::from_argv(&action.argv)
                .ok_or_else(|| ProviderError::Other("empty argv".into()))?;
            let out = ctx.runner.run(&cmd)?;
            log.push_str(&format!(
                "$ {}\n{}{}# exit status {}\n",
                action.argv.join(" "),
                out.stdout,
                out.stderr,
                out.status
            ));
            if out.success() {
                let _ = fs::remove_file(self.receipt_path());
            }
            return Ok(Outcome {
                success: out.success(),
                log: Some(self.log(ctx, action.kind, &log)?),
            });
        }
        if let Some(r) = self.read_receipt() {
            for l in &r.links {
                remove_link(l);
                log.push_str(&format!("# unlink {}\n", l.display()));
            }
            if let Some(d) = &r.dest {
                // Only what the receipt says dots made.
                let _ = fs::remove_dir_all(d);
                log.push_str(&format!("# removed {}\n", d.display()));
            }
        }
        let _ = fs::remove_file(self.receipt_path());
        Ok(Outcome {
            success: true,
            log: Some(self.log(ctx, action.kind, &log)?),
        })
    }
}

impl Provider for ArchiveProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::Yes,
            pin: false,
            needs_root: self.is_deb(),
            uninstall: true,
            exclusive_lock: false,
        }
    }

    fn availability(&self, _facts: &Facts) -> Availability {
        self.ready()
    }

    fn availability_in(&self, _ctx: &Ctx, _facts: &Facts) -> Availability {
        self.ready()
    }

    fn installed(&self, _ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let mut map = BTreeMap::new();
        if let Some(r) = self.read_receipt() {
            // A directory someone deleted is not installed.
            if r.dest.as_ref().is_none_or(|d| d.exists()) {
                map.insert(
                    self.pkg.clone(),
                    Installed {
                        version: r.version,
                        pinned: false,
                        source: (!r.url.is_empty()).then_some(r.url),
                    },
                );
            }
        }
        Ok(map)
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut map = BTreeMap::new();
        if ctx.offline || specs.is_empty() {
            return Ok(map);
        }
        let latest = if let Some(repo) = &self.cfg.repo {
            let u = format!("https://api.github.com/repos/{repo}/releases/latest");
            ctx.fetcher
                .fetch(&u)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|j| {
                    j.get("tag_name")?
                        .as_str()
                        .map(|t| norm_version(t).to_string())
                })
        } else if let Some(r) = &self.cfg.latest {
            self.remote_value(ctx, r, None, &self.vars(&self.home, "", ""))
                .ok()
                .flatten()
                .map(|v| norm_version(&v).to_string())
        } else {
            None
        };
        if let Some(version) = latest {
            for s in specs {
                map.insert(
                    s.name.clone(),
                    Latest {
                        version: version.clone(),
                    },
                );
            }
        }
        Ok(map)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let home = self.home.clone();
        ops.iter()
            .map(|op| {
                let (argv, needs_root) = match op.kind {
                    OpKind::Pin | OpKind::Unpin => {
                        return Err(ProviderError::Other("archive cannot pin packages".into()));
                    }
                    OpKind::Remove if self.is_deb() => (
                        vec![
                            self.dpkg_bin()
                                .unwrap_or_else(|| "dpkg".into())
                                .to_string_lossy()
                                .into_owned(),
                            "-r".into(),
                            op.spec.name.clone(),
                        ],
                        true,
                    ),
                    OpKind::Remove => {
                        let dest = self
                            .read_receipt()
                            .and_then(|r| r.dest)
                            .unwrap_or_else(|| self.dirs.data.join("archive").join(&self.pkg));
                        (
                            vec![
                                "archive".into(),
                                "remove".into(),
                                dest.to_string_lossy().into_owned(),
                            ],
                            false,
                        )
                    }
                    OpKind::Install | OpKind::Upgrade if self.is_deb() => (
                        vec![
                            self.dpkg_bin()
                                .unwrap_or_else(|| "dpkg".into())
                                .to_string_lossy()
                                .into_owned(),
                            "-i".into(),
                            self.deb_path().to_string_lossy().into_owned(),
                        ],
                        true,
                    ),
                    OpKind::Install | OpKind::Upgrade => {
                        // The plan shows the template with this version filled in; the exact
                        // release is chosen when the step runs.
                        let version = op.version.as_deref().map(norm_version);
                        let v = self.vars(
                            &home,
                            version.unwrap_or("<latest>"),
                            &version.map_or("<latest>".to_string(), |v| format!("v{v}")),
                        );
                        let src = match (&self.cfg.url, &self.cfg.repo) {
                            (Some(u), _) => expand(u, &v, true).unwrap_or_else(|_| u.clone()),
                            (None, Some(r)) => {
                                format!("github:{r}@{}", op.version.as_deref().unwrap_or("latest"))
                            }
                            _ => String::new(),
                        };
                        let to = self
                            .dest(&home, &v)
                            .map(|d| d.to_string_lossy().into_owned())
                            .unwrap_or_else(|_| "?".into());
                        (
                            vec!["archive".into(), "install".into(), src, "->".into(), to],
                            false,
                        )
                    }
                };
                Ok(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv,
                    needs_root,
                })
            })
            .collect()
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        if ctx.dry_run {
            return Ok(Outcome {
                success: true,
                log: None,
            });
        }
        match action.kind {
            OpKind::Remove => self.remove(ctx, action),
            OpKind::Install | OpKind::Upgrade => self.install(ctx, action),
            OpKind::Pin | OpKind::Unpin => {
                Err(ProviderError::Other("archive cannot pin packages".into()))
            }
        }
    }

    fn bins(&self, _ctx: &Ctx, installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        let Some(r) = self
            .read_receipt()
            .filter(|_| installed.contains_key(&self.pkg))
        else {
            return Ok(Vec::new());
        };
        Ok(r.links
            .into_iter()
            .map(|path| BinEntry {
                package: self.pkg.clone(),
                bin: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path,
            })
            .collect())
    }
}

impl ArchiveProvider {
    fn ready(&self) -> Availability {
        if self.is_deb() {
            return match self.dpkg_bin() {
                Some(bin_path) => Availability::Ready { bin_path },
                None => Availability::Unsupported,
            };
        }
        Availability::Ready {
            bin_path: self.dirs.bin.clone(),
        }
    }
}

// ------------------------------------------------------------------ integrity

/// Check a download: against the checksum the publisher gives, then against the hash the lock
/// recorded for the same version (a republished asset). Returns the SHA-256 of `bytes`, which
/// the caller records on first install (trust on first use). Kept a pure function of its inputs
/// so the shared download-verification helper (task 6.9) can replace it.
pub fn verify_download(
    url: &str,
    bytes: &[u8],
    published: Option<&str>,
    lock_pin: Option<&LockPin>,
    version: &str,
) -> Result<String> {
    let got: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if let Some(expected) = published
        && expected != got
    {
        return Err(mismatch(
            url,
            expected,
            &got,
            "the checksum the publisher gives",
        ));
    }
    if let Some(p) = lock_pin
        && norm_version(&p.version) == norm_version(version)
        && p.sha256 != got
    {
        return Err(mismatch(
            url,
            &p.sha256,
            &got,
            &format!("the hash dots.lock recorded for {version}: the asset was republished"),
        ));
    }
    Ok(got)
}

fn mismatch(url: &str, expected: &str, got: &str, what: &str) -> ProviderError {
    ProviderError::Coded {
        code: "integrity-mismatch",
        message: format!("checksum mismatch for `{url}`: expected {expected}, got {got} ({what})"),
        log: None,
    }
}

// ------------------------------------------------------------------ helpers

struct Resolved {
    version: String,
    tag: String,
    url: String,
    file: String,
    published: Option<String>,
}

struct Receipt {
    version: String,
    tag: String,
    url: String,
    sha256: String,
    dest: Option<PathBuf>,
    links: Vec<PathBuf>,
}

struct Vars {
    os: String,
    arch: String,
    data: String,
    home: String,
    pkg: String,
    version: String,
    tag: String,
}

/// `v1.2.3` is version `1.2.3`.
fn norm_version(v: &str) -> &str {
    match v.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => v,
    }
}

/// Fill `{name}` and `{name|filter}`. `_lenient` is unused today: unknown names are errors.
fn expand(tpl: &str, v: &Vars, _lenient: bool) -> Result<String> {
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else {
            return Err(ProviderError::Other(format!("unclosed `{{` in `{tpl}`")));
        };
        let (name, filter) = match after[..j].split_once('|') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (after[..j].trim(), None),
        };
        let go_arch = |a: &str| match a {
            "x86_64" => "amd64".to_string(),
            "aarch64" => "arm64".to_string(),
            o => o.to_string(),
        };
        let val = match (name, filter) {
            ("version", _) => v.version.clone(),
            ("tag", _) => v.tag.clone(),
            ("data", _) => v.data.clone(),
            ("home", _) => v.home.clone(),
            ("pkg", _) => v.pkg.clone(),
            ("os", Some("raw")) => v.os.clone(),
            ("os", None | Some("go")) => match v.os.as_str() {
                "macos" => "darwin".to_string(),
                o => o.to_string(),
            },
            ("arch", None | Some("raw")) => v.arch.clone(),
            ("arch", Some("go" | "deb")) => go_arch(&v.arch),
            ("arch", Some("x64")) => match v.arch.as_str() {
                "x86_64" => "x64".to_string(),
                a => go_arch(a),
            },
            (n, f) => {
                return Err(ProviderError::Other(format!(
                    "unknown placeholder `{{{n}{}}}` in `{tpl}`",
                    f.map(|f| format!("|{f}")).unwrap_or_default()
                )));
            }
        };
        out.push_str(&val);
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn url_file_name(url: &str) -> String {
    url.split(['?', '#'])
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or("")
        .to_string()
}

fn file_name_of(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
}

fn kind_of_name(n: &str) -> Option<Kind> {
    if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Some(Kind::TarGz)
    } else if n.ends_with(".tar") {
        Some(Kind::Tar)
    } else if n.ends_with(".zip") {
        Some(Kind::Zip)
    } else if n.ends_with(".deb") {
        Some(Kind::Deb)
    } else if n.ends_with(".vsix") {
        Some(Kind::Vsix)
    } else if [
        ".tar.xz", ".txz", ".tar.bz2", ".tbz", ".tar.zst", ".7z", ".rar",
    ]
    .iter()
    .any(|e| n.ends_with(e))
    {
        // Not supported: reported when it is installed (see `install`).
        None
    } else {
        Some(Kind::Binary)
    }
}

fn json_of(bytes: &[u8], url: &str) -> Result<Value> {
    serde_json::from_slice(bytes).map_err(|e| ProviderError::Other(format!("{url}: not JSON: {e}")))
}

/// Pick one value out of a document. See [`Remote::parse`].
fn parse_value(text: &str, parse: Option<&str>, asset: Option<&str>) -> Option<String> {
    match parse.map(str::trim) {
        None | Some("") | Some("trim") => text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(String::from),
        Some("sums") => {
            let single = text.split_whitespace().collect::<Vec<_>>();
            if single.len() == 1 && normalize_hash(single[0]).is_some() {
                return Some(single[0].to_string());
            }
            let asset = asset?;
            text.lines().find_map(|l| {
                let mut it = l.split_whitespace();
                let hash = it.next()?;
                let name = it.next()?.trim_start_matches('*');
                (file_name_of(name) == asset && normalize_hash(hash).is_some())
                    .then(|| hash.to_string())
            })
        }
        Some(p) if p.starts_with("regex:") => {
            let re = regex::Regex::new(&format!("(?m){}", &p["regex:".len()..])).ok()?;
            let c = re.captures(text)?;
            c.name("version")
                .or_else(|| c.name("hash"))
                .or_else(|| c.get(1))
                .or_else(|| c.get(0))
                .map(|m| m.as_str().to_string())
        }
        Some(p) if p.starts_with("json:") => {
            let mut v: Value = serde_json::from_str(text).ok()?;
            for key in p["json:".len()..].split('.').filter(|k| !k.is_empty()) {
                v = match key.parse::<usize>() {
                    Ok(i) => v.get(i)?.clone(),
                    Err(_) => v.get(key)?.clone(),
                };
            }
            match v {
                Value::String(s) => Some(s),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        }
        _ => None,
    }
}

fn sibling(p: &Path, suffix: &str) -> PathBuf {
    let mut n = p.as_os_str().to_os_string();
    n.push(format!(".{suffix}"));
    PathBuf::from(n)
}

/// `rel` without its first `strip` components; `None` when nothing is left. Absolute paths and
/// `..` are refused.
fn stripped(rel: &Path, strip: usize) -> Result<Option<PathBuf>> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(p) => parts.push(p),
            Component::CurDir => {}
            _ => {
                return Err(ProviderError::Other(format!(
                    "archive entry `{}` escapes the extraction directory",
                    rel.display()
                )));
            }
        }
    }
    if parts.len() <= strip {
        return Ok(None);
    }
    Ok(Some(parts[strip..].iter().collect()))
}

fn write_file(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)
            .map_err(|e| ProviderError::Other(format!("cannot create {}: {e}", p.display())))?;
    }
    if fs::symlink_metadata(path).is_ok() {
        let _ = fs::remove_file(path);
    }
    fs::write(path, bytes)
        .map_err(|e| ProviderError::Other(format!("cannot write {}: {e}", path.display())))?;
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(m));
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

fn untar(bytes: &[u8], gz: bool, dest: &Path, strip: usize) -> Result<()> {
    let reader: Box<dyn Read + '_> = if gz {
        Box::new(flate2::read::GzDecoder::new(bytes))
    } else {
        Box::new(bytes)
    };
    let mut ar = tar::Archive::new(reader);
    let bad = |e: std::io::Error| ProviderError::Other(format!("cannot read the archive: {e}"));
    for entry in ar.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let path = entry.path().map_err(bad)?.into_owned();
        let Some(rel) = stripped(&path, strip)? else {
            continue;
        };
        let out = dest.join(&rel);
        let ty = entry.header().entry_type();
        let mode = entry.header().mode().ok();
        if ty.is_dir() {
            fs::create_dir_all(&out).map_err(|e| {
                ProviderError::Other(format!("cannot create {}: {e}", out.display()))
            })?;
        } else if ty.is_file() {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).map_err(bad)?;
            write_file(&out, &buf, mode)?;
        } else if ty.is_symlink() || ty.is_hard_link() {
            let Some(target) = entry.link_name().map_err(bad)?.map(|t| t.into_owned()) else {
                continue;
            };
            if ty.is_hard_link() {
                // Relative to the archive root.
                if let Some(src) = stripped(&target, strip)?
                    && let Ok(b) = fs::read(dest.join(src))
                {
                    write_file(&out, &b, mode)?;
                }
                continue;
            }
            // A symlink may not point outside the extraction directory.
            let base = rel.parent().unwrap_or(Path::new(""));
            let mut depth: i64 = base.components().count() as i64;
            for c in target.components() {
                match c {
                    Component::Normal(_) => depth += 1,
                    Component::ParentDir => depth -= 1,
                    Component::CurDir => {}
                    _ => depth = -1,
                }
                if depth < 0 {
                    return Err(ProviderError::Other(format!(
                        "archive symlink `{}` -> `{}` points outside the extraction directory",
                        rel.display(),
                        target.display()
                    )));
                }
            }
            #[cfg(unix)]
            {
                if let Some(p) = out.parent() {
                    let _ = fs::create_dir_all(p);
                }
                let _ = fs::remove_file(&out);
                std::os::unix::fs::symlink(&target, &out).map_err(|e| {
                    ProviderError::Other(format!("cannot link {}: {e}", out.display()))
                })?;
            }
        }
    }
    Ok(())
}

fn unzip(bytes: &[u8], dest: &Path, strip: usize) -> Result<()> {
    let bad = |e: zip::result::ZipError| {
        ProviderError::Other(format!("cannot read the zip archive: {e}"))
    };
    let mut ar = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    for i in 0..ar.len() {
        let mut f = ar.by_index(i).map_err(bad)?;
        let Some(path) = f.enclosed_name() else {
            return Err(ProviderError::Other(format!(
                "zip entry `{}` escapes the extraction directory",
                f.name()
            )));
        };
        let Some(rel) = stripped(&path, strip)? else {
            continue;
        };
        let out = dest.join(&rel);
        if f.is_dir() {
            fs::create_dir_all(&out).map_err(|e| {
                ProviderError::Other(format!("cannot create {}: {e}", out.display()))
            })?;
            continue;
        }
        let mode = f.unix_mode();
        if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            continue; // symlinks inside a zip are not followed or created
        }
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)
            .map_err(|e| ProviderError::Other(format!("cannot read {}: {e}", f.name())))?;
        write_file(&out, &buf, mode.map(|m| m & 0o777))?;
    }
    Ok(())
}

fn remove_link(p: &Path) {
    // Only links and files dots made; a directory at that path is not ours.
    if fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()) {
        let _ = fs::remove_file(p);
    }
}

/// Put `target` on the bin directory: a symlink where there are symlinks, else a hard link or
/// a copy (Windows without Developer Mode).
fn link_bin(target: &Path, link: &Path) -> Result<()> {
    if let Some(p) = link.parent() {
        fs::create_dir_all(p)
            .map_err(|e| ProviderError::Other(format!("cannot create {}: {e}", p.display())))?;
    }
    if let Ok(m) = fs::symlink_metadata(link) {
        if m.is_dir() {
            return Err(ProviderError::Other(format!(
                "{} is a directory; cannot link a binary there",
                link.display()
            )));
        }
        // Replace a link (or an earlier copy); a file that is not a link and not ours is
        // replaced too, as `dots` owns what it links into the bin directory.
        fs::remove_file(link)
            .map_err(|e| ProviderError::Other(format!("cannot replace {}: {e}", link.display())))?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
            .map_err(|e| ProviderError::Other(format!("cannot link {}: {e}", link.display())))
    }
    #[cfg(not(unix))]
    {
        fs::hard_link(target, link)
            .or_else(|_| fs::copy(target, link).map(|_| ()))
            .map_err(|e| ProviderError::Other(format!("cannot link {}: {e}", link.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        Vars {
            os: "macos".into(),
            arch: "aarch64".into(),
            data: "/d".into(),
            home: "/h".into(),
            pkg: "go".into(),
            version: "1.22.3".into(),
            tag: "v1.22.3".into(),
        }
    }

    #[test]
    fn templates_fill_os_arch_and_filters() {
        let v = vars();
        assert_eq!(
            expand("go{version}.{os}-{arch|go}.tar.gz", &v, false).unwrap(),
            "go1.22.3.darwin-arm64.tar.gz"
        );
        assert_eq!(
            expand("{os|raw}/{arch}/{tag}/{data}", &v, false).unwrap(),
            "macos/aarch64/v1.22.3//d"
        );
        assert!(expand("{nope}", &v, false).is_err());
        assert!(expand("{arch|zzz}", &v, false).is_err());
    }

    #[test]
    fn parsing_values() {
        assert_eq!(
            parse_value("go1.22.3\ntime 2024", Some(r"regex:^go(\S+)"), None).as_deref(),
            Some("1.22.3")
        );
        assert_eq!(parse_value("v1.0\n", None, None).as_deref(), Some("v1.0"));
        assert_eq!(
            parse_value(r#"[{"v":{"s":"abc"}}]"#, Some("json:0.v.s"), None).as_deref(),
            Some("abc")
        );
        let h = "a".repeat(64);
        let sums = format!("{h}  tool.tar.gz\n{}  other.zip\n", "b".repeat(64));
        assert_eq!(
            parse_value(&sums, Some("sums"), Some("tool.tar.gz")),
            Some(h.clone())
        );
        assert_eq!(parse_value(&sums, Some("sums"), Some("nope")), None);
        assert_eq!(
            parse_value(&format!("{h}\n"), Some("sums"), Some("x")),
            Some(h)
        );
    }

    #[test]
    fn kinds_from_names() {
        assert_eq!(kind_of_name("a.tar.gz"), Some(Kind::TarGz));
        assert_eq!(kind_of_name("a.zip"), Some(Kind::Zip));
        assert_eq!(kind_of_name("a.exe"), Some(Kind::Binary));
        assert_eq!(kind_of_name("a_amd64.deb"), Some(Kind::Deb));
        assert_eq!(kind_of_name("a.tar.xz"), None);
        assert_eq!(norm_version("v1.2"), "1.2");
        assert_eq!(norm_version("vim"), "vim");
    }

    #[test]
    fn paths_that_escape_are_refused() {
        assert!(stripped(Path::new("../x"), 0).is_err());
        assert!(stripped(Path::new("/etc/x"), 0).is_err());
        assert_eq!(
            stripped(Path::new("a/b/c"), 1).unwrap(),
            Some(PathBuf::from("b/c"))
        );
        assert_eq!(stripped(Path::new("a"), 1).unwrap(), None);
    }

    #[test]
    fn verify_checks_the_publisher_then_the_lock() {
        let sha = verify_download("u", b"x", None, None, "1").unwrap();
        assert_eq!(sha.len(), 64);
        assert!(verify_download("u", b"x", Some(&sha), None, "1").is_ok());
        let e = verify_download("u", b"x", Some(&"0".repeat(64)), None, "1").unwrap_err();
        assert!(matches!(
            e,
            ProviderError::Coded {
                code: "integrity-mismatch",
                ..
            }
        ));
        let pin = LockPin {
            version: "v1".into(),
            sha256: "0".repeat(64),
        };
        // Same version, different bytes: republished.
        assert!(verify_download("u", b"x", None, Some(&pin), "1").is_err());
        // A different version is a new release, not a republish.
        assert!(verify_download("u", b"x", None, Some(&pin), "2").is_ok());
    }
}
