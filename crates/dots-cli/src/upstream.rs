//! Followed upstreams at run time: turn the `[[upstream]]` entries of a repo into [`UpstreamLayer`]s the
//! model composes (`Repo::follow`).
//!
//! - Each entry is pinned in `dots.lock` (`[[upstream]] alias, rev`); a repo's own upstreams are
//!   pinned by the `dots.lock` committed in that repo, so a chain C -> B -> A is reproducible
//!   from C's lock alone.
//! - The pinned rev is unpacked once, immutably, at `<data>/upstreams/<alias>/<rev>/` (no
//!   checkout through git, so nothing from the source runs: see `dots-source`). Links and
//!   renders of followed files point into it.
//! - Each upstream is resolved on its own: its own upstreams first, then its definitions and
//!   its committed `overrides/`. Its machine profiles, `~/.config/dots/overrides` and
//!   `platform_extra` never apply. A cycle between upstreams is `upstream-cycle`.
//! - Nothing here talks to the network when the checkout exists; a missing one is built from the
//!   mirror (fetching only when the mirror lacks the commit and `--offline` is off).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::Diagnostic;
use dots_facts::{Chain, Facts};
use dots_lock::Lock;
use dots_model::{OverrideLocation, Repo, RepoManifest, Upstream, UpstreamLayer};
use dots_source::{Base, Filter, Source, Store};

use crate::app::Context;
use crate::share::open_store;

/// The alias an `[[upstream]]` gets when it names none: the owner of a GitHub repo, the
/// directory of a local path, else the last directory of the url's path.
pub fn default_alias(source: &Source) -> String {
    use dots_source::Kind;
    let raw = match &source.kind {
        Kind::Github { owner, .. } => owner.clone(),
        Kind::Ssh { url } | Kind::Https { url } => {
            let path = url.split_once('/').map_or(url.as_str(), |(_, p)| p);
            let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            match parts.len() {
                0 => url.clone(),
                1 => parts[0].trim_end_matches(".git").to_string(),
                n => parts[n - 2].to_string(),
            }
        }
        Kind::Local { path } => path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    };
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() {
        "upstream".to_string()
    } else {
        cleaned
    }
}

/// The alias of an `[[upstream]]` entry: what it says, else the default for its url.
pub fn alias_of(entry: &Upstream, base: &Base<'_>) -> String {
    match &entry.alias {
        Some(a) => a.clone(),
        None => Source::parse(&entry.url, base)
            .map(|s| default_alias(&s))
            .unwrap_or_else(|_| "upstream".to_string()),
    }
}

/// Opens the mirror store only when something has to be fetched or unpacked.
struct Loader<'a> {
    ctx: &'a Context,
    store: Option<Store>,
    warnings: Vec<Diagnostic>,
}

impl Loader<'_> {
    fn store(&mut self) -> Result<&Store, Diagnostic> {
        if self.store.is_none() {
            self.store = Some(open_store(self.ctx)?);
        }
        Ok(self.store.as_ref().expect("opened above"))
    }

    /// The immutable checkout of `source` at `rev`, unpacked when it is not there yet.
    fn checkout(&mut self, source: &Source, alias: &str, rev: &str) -> Result<PathBuf, Diagnostic> {
        let dir = self.ctx.dirs.upstream(alias, rev);
        if dir.is_dir() {
            return Ok(dir);
        }
        let missing = |detail: &str| {
            Diagnostic::from_code(
                "upstream-missing",
                &[
                    ("alias", alias),
                    ("rev", rev.get(..7).unwrap_or(rev)),
                    ("detail", detail),
                ],
            )
        };
        let store = self.store().map_err(|d| missing(&d.message))?;
        let resolved = store
            .resolve(source, Some(rev))
            .map_err(|d| missing(&d.message))?;
        if resolved.commit != rev {
            return Err(missing(&format!(
                "the source resolves `{rev}` to {}",
                resolved.commit
            )));
        }
        let warnings = unpack(store, &resolved, &dir).map_err(|d| missing(&d.message))?;
        self.warnings.extend(resolved.warnings.clone());
        self.warnings.extend(warnings);
        Ok(dir)
    }
}

/// Unpack `resolved` into `dest` through a sibling temporary directory, so an interrupted run
/// never leaves a half checkout that later runs would trust.
pub fn unpack(
    store: &Store,
    resolved: &dots_source::Resolved,
    dest: &Path,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let io = |e: std::io::Error| {
        Diagnostic::from_code(
            "write-failed",
            &[
                ("path", &dest.to_string_lossy()),
                ("detail", &e.to_string()),
            ],
        )
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let tmp = dest.with_extension(format!("tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let warnings = store.materialize(resolved, &tmp, Filter::All)?;
    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_dir_all(&tmp);
        // Another process won the race: its checkout is the same content.
        if !dest.is_dir() {
            return Err(io(e));
        }
    }
    // The executable bits of the commit's tree, beside the checkout (a skill's hash takes them
    // from here, not from the file system, so it is the same on Windows). Best effort: a
    // checkout without them is read from the mirror when its hash is needed.
    crate::skill_units::record_modes(store, resolved, dest);
    Ok(warnings)
}

/// How the rev of each alias is known.
pub struct Pins<'a> {
    lock: &'a Lock,
}

impl<'a> Pins<'a> {
    pub fn new(lock: &'a Lock) -> Pins<'a> {
        Pins { lock }
    }

    fn rev_of(&self, alias: &str) -> Option<&str> {
        self.lock
            .upstream
            .iter()
            .find(|r| r.alias == alias)
            .map(|r| r.rev.as_str())
    }
}

/// What resolving the upstreams of a repo produced.
pub struct Resolved {
    pub layers: Vec<UpstreamLayer>,
    pub warnings: Vec<Diagnostic>,
}

/// The facts-only chain of an upstream's manifest: its own `[platforms]`, no machine extras.
fn chain_of<'a>(facts: &'a Facts) -> impl Fn(&RepoManifest) -> Vec<String> + 'a {
    move |m: &RepoManifest| {
        let parents: BTreeMap<String, String> = m
            .platforms
            .iter()
            .filter_map(|(k, d)| Some((k.clone(), d.parent.clone()?)))
            .collect();
        Chain::build(facts, &parents, &[]).ordered()
    }
}

/// Resolve every `[[upstream]]` of `entries` (the repo's own, pinned by `lock`) into layers.
pub fn resolve(
    ctx: &Context,
    entries: &[Upstream],
    lock: &Lock,
    facts: &Facts,
) -> Result<Resolved, (Vec<Diagnostic>, Vec<Diagnostic>)> {
    let mut loader = Loader {
        ctx,
        store: None,
        warnings: Vec::new(),
    };
    let mut stack: Vec<String> = Vec::new();
    let res = resolve_in(&mut loader, entries, &Pins::new(lock), facts, &mut stack);
    match res {
        Ok(layers) => Ok(Resolved {
            layers,
            warnings: loader.warnings,
        }),
        Err(errors) => Err((errors, loader.warnings)),
    }
}

fn resolve_in(
    loader: &mut Loader<'_>,
    entries: &[Upstream],
    pins: &Pins<'_>,
    facts: &Facts,
    stack: &mut Vec<String>,
) -> Result<Vec<UpstreamLayer>, Vec<Diagnostic>> {
    let ctx = loader.ctx;
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    let mut errors: Vec<Diagnostic> = Vec::new();
    let mut layers: Vec<UpstreamLayer> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        let source = match Source::parse(&entry.url, &base) {
            Ok(s) => s,
            Err(d) => {
                errors.push(d);
                continue;
            }
        };
        let alias = alias_of(entry, &base);
        if seen.contains(&alias) {
            errors.push(Diagnostic::from_code(
                "upstream-alias-duplicate",
                &[("alias", &alias)],
            ));
            continue;
        }
        seen.push(alias.clone());
        let canonical = source.canonical();
        if stack.contains(&canonical) {
            let mut cycle = stack.clone();
            cycle.push(canonical);
            errors.push(Diagnostic::from_code(
                "upstream-cycle",
                &[("cycle", &cycle.join(" -> "))],
            ));
            continue;
        }
        let Some(rev) = pins.rev_of(&alias) else {
            errors.push(Diagnostic::from_code(
                "upstream-not-locked",
                &[("alias", &alias)],
            ));
            continue;
        };
        let rev = rev.to_string();
        let dir = match loader.checkout(&source, &alias, &rev) {
            Ok(d) => d,
            Err(d) => {
                errors.push(d);
                continue;
            }
        };
        match layer_at(
            loader,
            entry,
            (&alias, &canonical, &rev),
            &dir,
            facts,
            stack,
        ) {
            Ok(l) => layers.push(l),
            Err(e) => errors.extend(e),
        }
    }
    if errors.is_empty() {
        Ok(layers)
    } else {
        Err(errors)
    }
}

/// One upstream resolved on its own: loaded, composed with its own upstreams, and with its
/// committed overrides applied.
fn layer_at(
    loader: &mut Loader<'_>,
    entry: &Upstream,
    (alias, canonical, rev): (&str, &str, &str),
    dir: &Path,
    facts: &Facts,
    stack: &mut Vec<String>,
) -> Result<UpstreamLayer, Vec<Diagnostic>> {
    let loaded = Repo::load(dir).map_err(|e| e.errors)?;
    loader.warnings.extend(loaded.warnings);
    let up = loaded.value;
    // The upstream's own pins are the lock committed in it.
    let nested_lock = Lock::load(&dir.join(dots_lock::FILE)).map_err(|d| vec![d])?;
    stack.push(canonical.to_string());
    let nested = resolve_in(
        loader,
        &up.manifest.upstream.clone(),
        &Pins::new(&nested_lock),
        facts,
        stack,
    );
    stack.pop();
    let composed = up.follow(nested?)?;
    let chain = chain_of(facts);
    let effective = composed
        .effective(&chain, &OverrideLocation::committed(dir))
        .map_err(|e| e.errors)?;
    loader.warnings.extend(effective.warnings);
    Ok(UpstreamLayer {
        alias: alias.to_string(),
        url: entry.url.clone(),
        rev: rev.to_string(),
        entry: entry.clone(),
        repo: effective.value,
    })
}

/// A followed item's provenance, for `--json`.
pub fn followed_json(f: &dots_model::Followed) -> serde_json::Value {
    serde_json::json!({
        "alias": f.alias,
        "url": f.url,
        "rev": f.rev,
        "name": f.name,
    })
}

/// A followed item's provenance, for people: `followed from friend @ f452241 (/path/to/friend)`.
pub fn followed_line(f: &dots_model::Followed) -> String {
    format!("followed from {} ({})", f.short(), f.url)
}

/// Say, on a `plan` or `apply` report, which of the packages it covers are followed and from
/// where: a `followed` list in the data and a section in the output. Nothing for a repo that
/// follows nothing.
pub fn annotate(
    report: &mut dots_core::Report,
    repo: &Repo,
    resolution: &dots_resolve::Resolution,
) {
    use dots_core::{Block, Cell, Lead, Row, Section, Style, Table};
    let mut rows: Vec<(&str, &dots_model::Followed)> = resolution
        .active()
        .filter_map(|r| {
            let f = repo.packages.get(&r.name)?.followed.as_ref()?;
            Some((r.name.as_str(), f))
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    rows.sort_by(|a, b| a.0.cmp(b.0));
    if let Some(obj) = report.data.as_object_mut() {
        obj.insert(
            "followed".into(),
            serde_json::Value::Array(
                rows.iter()
                    .map(|(name, f)| {
                        let mut v = followed_json(f);
                        v["package"] = serde_json::json!(name);
                        v
                    })
                    .collect(),
            ),
        );
    }
    let mut table = Table::new().styled_column("from", 3, Style::Muted);
    for (name, f) in &rows {
        table.push(Row::new(Lead::None, name.to_string()).cell(Cell::muted(f.short())));
    }
    report.push(Block::Section(
        Section::new("Followed").block(Block::Table(table)),
    ));
}
