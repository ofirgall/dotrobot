//! The real-machine preview of `dots add` (add-sharing task 1.4, design D11): what adding would
//! do on THIS machine, per package and per file, before anything is written.
//!
//! The preview loads the repo as the add would leave it (`context::Candidate`), resolves it with
//! the real providers and compares with the machine:
//!
//! - **Packages** get one verdict: `+ new`, `= adopt`, `↑ upgrade`, `⚠ shadow`, `✗ conflict`.
//! - **Files** get one verdict: `+ new`, `= same`, `⚡ replace`, `~ edit`, `✗ blocked`.
//!
//! It is read-only and runs no code from the source (design D10). Provider `installed()` reads
//! are made (through the same caches `status` uses), but every command goes through [`NoCode`],
//! which refuses shell invocations: a script package's `check` and a declarative provider's
//! commands are shell text, so they are never started. A package whose state depends on such a
//! command is reported as `unchecked` (verdict `+ new`, with that note). Version offers are not
//! asked either (no network), so a version range is checked against the installed version only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dots_core::{Block, Cell, Diagnostic, Lead, Marker, Row, Section, Style, Table};
use dots_files::{Action, BackupKind, FileState};
use dots_providers::{Cmd, Ctx, Output, ProviderError, Runner};
use dots_resolve::{InstalledMap, NoOffers, Resolution};
use serde_json::{Value, json};

use crate::app::Context;
use crate::context::{Candidate, RepoCtx, load_repo_with};
use crate::files_phase::RepoFiles;
use crate::inspect::{InstalledCachePolicy, installed_cached, tilde};

// ------------------------------------------------------------------------- the guard

/// A runner that starts no shell: everything a source writes (a script's `check`, a custom
/// provider's commands, hooks) is shell text, while the built-in providers run their own tools
/// directly. Anything else passes through to the real (cached) runner.
#[derive(Debug)]
struct NoCode {
    inner: Arc<dyn Runner>,
}

fn is_shell(program: &Path) -> bool {
    let name = program
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    matches!(
        name,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "pwsh" | "powershell" | "cmd"
    )
}

impl Runner for NoCode {
    fn run(&self, cmd: &Cmd) -> dots_providers::Result<Output> {
        if is_shell(&cmd.program) {
            return Err(ProviderError::Other(
                "a preview runs no shell commands (they may be code from the source)".into(),
            ));
        }
        self.inner.run(cmd)
    }

    fn is_real(&self) -> bool {
        self.inner.is_real()
    }
}

// ------------------------------------------------------------------------ vocabulary

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PackageVerdict {
    New,
    Adopt,
    Upgrade,
    Shadow,
    Conflict,
}

impl PackageVerdict {
    pub const ALL: [PackageVerdict; 5] = [
        PackageVerdict::New,
        PackageVerdict::Adopt,
        PackageVerdict::Upgrade,
        PackageVerdict::Shadow,
        PackageVerdict::Conflict,
    ];

    pub fn word(self) -> &'static str {
        match self {
            PackageVerdict::New => "new",
            PackageVerdict::Adopt => "adopt",
            PackageVerdict::Upgrade => "upgrade",
            PackageVerdict::Shadow => "shadow",
            PackageVerdict::Conflict => "conflict",
        }
    }

    fn marker(self) -> Marker {
        match self {
            PackageVerdict::New => Marker::Add,
            PackageVerdict::Adopt => Marker::Adopt,
            PackageVerdict::Upgrade => Marker::Upgrade,
            PackageVerdict::Shadow => Marker::Shadow,
            PackageVerdict::Conflict => Marker::Blocked,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileVerdict {
    New,
    Same,
    Replace,
    Edit,
    Blocked,
}

impl FileVerdict {
    pub const ALL: [FileVerdict; 5] = [
        FileVerdict::New,
        FileVerdict::Same,
        FileVerdict::Replace,
        FileVerdict::Edit,
        FileVerdict::Blocked,
    ];

    pub fn word(self) -> &'static str {
        match self {
            FileVerdict::New => "new",
            FileVerdict::Same => "same",
            FileVerdict::Replace => "replace",
            FileVerdict::Edit => "edit",
            FileVerdict::Blocked => "blocked",
        }
    }

    fn marker(self) -> Marker {
        match self {
            FileVerdict::New => Marker::Add,
            FileVerdict::Same => Marker::Adopt,
            FileVerdict::Replace => Marker::Replace,
            FileVerdict::Edit => Marker::Change,
            FileVerdict::Blocked => Marker::Blocked,
        }
    }
}

// ----------------------------------------------------------------------------- results

/// A copy of a binary that is already on PATH and that dots does not own.
#[derive(Debug, Clone)]
pub struct Shadow {
    pub bin: String,
    pub path: String,
    /// `<provider>:<name>` when another package manager owns it; `None`: nobody does.
    pub owner: Option<String>,
    /// `existing`, `new` or `unknown`: which copy a shell finds first.
    pub wins: &'static str,
}

#[derive(Debug, Clone)]
pub struct PackageLine {
    pub name: String,
    pub provider: Option<String>,
    pub native: Option<String>,
    pub verdict: PackageVerdict,
    pub have: Option<String>,
    pub want: Option<String>,
    /// dots installed it itself earlier (`state.json`).
    pub managed: bool,
    /// The answer depends on code from the source, which the preview does not run.
    pub unchecked: bool,
    pub note: String,
    pub shadow: Option<Shadow>,
}

#[derive(Debug, Clone)]
pub struct FileLine {
    pub package: String,
    pub dst: String,
    pub mode: &'static str,
    pub verdict: FileVerdict,
    pub note: String,
    /// Where an existing file would be moved to first (`<state>/backup/<run-id>/...`).
    pub backup: Option<String>,
    pub diff: Option<dots_files::FileDiff>,
}

#[derive(Debug, Default)]
pub struct Preview {
    pub packages: Vec<PackageLine>,
    pub files: Vec<FileLine>,
    /// Packages of the add that do not come to this machine, and why.
    pub skipped: Vec<(String, String)>,
    pub warnings: Vec<Diagnostic>,
}

/// How many diff lines the text preview shows per file (the JSON and `d` carry all of them).
const DIFF_PREVIEW_LINES: usize = 12;

impl Preview {
    pub fn package_counts(&self) -> [usize; 5] {
        PackageVerdict::ALL.map(|v| self.packages.iter().filter(|p| p.verdict == v).count())
    }

    pub fn file_counts(&self) -> [usize; 5] {
        FileVerdict::ALL.map(|v| self.files.iter().filter(|f| f.verdict == v).count())
    }

    pub fn has_replacements(&self) -> bool {
        self.files.iter().any(|f| f.verdict == FileVerdict::Replace)
    }

    /// `3 new · 1 adopt · 1 shadow`, zero counts left out.
    fn headline(words: &[&str], counts: &[usize]) -> String {
        let parts: Vec<String> = words
            .iter()
            .zip(counts)
            .filter(|(_, n)| **n > 0)
            .map(|(w, n)| format!("{n} {w}"))
            .collect();
        if parts.is_empty() {
            "nothing".to_string()
        } else {
            parts.join(" \u{b7} ")
        }
    }

    pub fn to_json(&self) -> Value {
        let pc = self.package_counts();
        let fc = self.file_counts();
        let counts = |words: Vec<&str>, c: &[usize]| {
            let mut m = serde_json::Map::new();
            for (w, n) in words.into_iter().zip(c) {
                m.insert(w.to_string(), json!(n));
            }
            Value::Object(m)
        };
        json!({
            "packages": self.packages.iter().map(|p| json!({
                "name": p.name,
                "provider": p.provider,
                "native": p.native,
                "verdict": p.verdict.word(),
                "have": p.have,
                "want": p.want,
                "managed": p.managed,
                "unchecked": p.unchecked,
                "note": p.note,
                "shadow": p.shadow.as_ref().map(|s| json!({
                    "bin": s.bin,
                    "path": s.path,
                    "owner": s.owner,
                    "wins": s.wins,
                })),
            })).collect::<Vec<_>>(),
            "files": self.files.iter().map(|f| json!({
                "package": f.package,
                "dst": f.dst,
                "mode": f.mode,
                "verdict": f.verdict.word(),
                "note": f.note,
                "backup": f.backup,
                "diff": f.diff.as_ref().map(|d| json!({
                    "kind": d.kind,
                    "lines": d.lines.iter().map(|l| json!({
                        "tag": l.tag.to_string(),
                        "text": l.text,
                    })).collect::<Vec<_>>(),
                })),
            })).collect::<Vec<_>>(),
            "counts": {
                "packages": counts(PackageVerdict::ALL.iter().map(|v| v.word()).collect(), &pc),
                "files": counts(FileVerdict::ALL.iter().map(|v| v.word()).collect(), &fc),
            },
            "skipped": self.skipped.iter().map(|(n, why)| json!({ "name": n, "reason": why })).collect::<Vec<_>>(),
            "read_only": true,
        })
    }

    /// The blocks of the text report.
    pub fn blocks(&self) -> Vec<Block> {
        let mut out = Vec::new();
        let pc = self.package_counts();
        let fc = self.file_counts();
        let pwords: Vec<&str> = PackageVerdict::ALL.iter().map(|v| v.word()).collect();
        let fwords: Vec<&str> = FileVerdict::ALL.iter().map(|v| v.word()).collect();
        let mut section = Section::new("On this machine");
        section = section.block(Block::text(format!(
            "Packages: {}.  Files: {}.",
            Self::headline(&pwords, &pc),
            Self::headline(&fwords, &fc)
        )));
        if !self.packages.is_empty() {
            let mut t = Table::new()
                .column("verdict", 3)
                .styled_column("how", 4, Style::Muted);
            for p in &self.packages {
                let mut row = Row::new(Lead::Marker(p.verdict.marker()), p.name.clone())
                    .cell(Cell::new(p.verdict.word(), Style::Plain))
                    .cell(Cell::muted(p.note.clone()));
                if let Some(s) = &p.shadow {
                    row = row
                        .hint(format!("dots add ... --exclude {}", p.name))
                        .hint(format!("{} at {}: {}", s.bin, s.path, shadow_wins(s)));
                }
                t.push(row);
            }
            section = section.block(Block::Section(
                Section::new("Packages").block(Block::Table(t)),
            ));
        }
        if !self.files.is_empty() {
            let mut t = Table::new()
                .column("verdict", 3)
                .styled_column("how", 4, Style::Muted);
            for f in &self.files {
                let mut row = Row::new(Lead::Marker(f.verdict.marker()), f.dst.clone())
                    .cell(Cell::new(f.verdict.word(), Style::Plain))
                    .cell(Cell::muted(f.note.clone()));
                if let Some(b) = &f.backup {
                    row = row.hint(format!("backed up first, to {b}"));
                }
                t.push(row);
            }
            let mut files = Section::new("Files").block(Block::Table(t));
            for f in &self.files {
                let Some(d) = &f.diff else { continue };
                let mut lines: Vec<String> = d
                    .lines
                    .iter()
                    .take(DIFF_PREVIEW_LINES)
                    .map(|l| format!("{} {}", l.tag, l.text))
                    .collect();
                if d.lines.len() > DIFF_PREVIEW_LINES {
                    lines.push(format!(
                        "... {} more lines (`d` at the question, or --json)",
                        d.lines.len() - DIFF_PREVIEW_LINES
                    ));
                }
                files = files.block(Block::Code {
                    title: Some(format!("{} ({})", f.dst, f.verdict.word())),
                    lines,
                });
            }
            section = section.block(Block::Section(files));
        }
        if !self.skipped.is_empty() {
            let list = self
                .skipped
                .iter()
                .map(|(n, why)| format!("{n} ({why})"))
                .collect::<Vec<_>>()
                .join(", ");
            section = section.block(Block::text(format!("Not coming to this machine: {list}")));
        }
        out.push(Block::Section(section));
        out
    }

    /// Every diff in full, as text, for the `d` answer at the confirmation.
    pub fn diff_text(&self) -> String {
        let mut out = String::new();
        for f in self.files.iter().filter(|f| f.diff.is_some()) {
            out.push_str(&format!("--- {} ({})\n", f.dst, f.verdict.word()));
            for l in &f.diff.as_ref().expect("filtered").lines {
                out.push_str(&format!("{} {}\n", l.tag, l.text));
            }
        }
        out
    }
}

fn shadow_wins(s: &Shadow) -> String {
    let owner = match &s.owner {
        Some(o) => format!("owned by {o}"),
        None => "no owner".to_string(),
    };
    match s.wins {
        "existing" => format!("{owner}; it comes first on PATH, so it keeps winning"),
        "new" => format!("{owner}; the new copy would come first and shadow it"),
        _ => format!("{owner}; which one wins depends on your PATH order"),
    }
}

// ----------------------------------------------------------------------------- the run

/// Which packages the preview is about.
pub enum Targets {
    /// These package keys (a follow or a copy).
    Packages(Vec<String>),
    /// Whatever the candidate makes active that the current repo does not (an own bundle).
    NewlyActive,
}

/// Preview `candidate` against this machine.
pub fn run(
    ctx: &Context,
    root: &Path,
    candidate: &Candidate,
    targets: &Targets,
) -> Result<Preview, Vec<Diagnostic>> {
    run_full(ctx, root, candidate, targets).map(|(p, _, _)| p)
}

/// [`run`], also giving the candidate repo and its resolution: what the skills question reads
/// its units from, so it shows exactly what the gate will place.
pub fn run_full(
    ctx: &Context,
    root: &Path,
    candidate: &Candidate,
    targets: &Targets,
) -> Result<(Preview, RepoCtx, dots_resolve::Resolution), Vec<Diagnostic>> {
    let rc = load_repo_with(ctx, Some(root), candidate).map_err(|(e, _)| e)?;
    let mut preview = Preview::default();

    let wanted: Vec<String> = match targets {
        Targets::Packages(p) => p.clone(),
        Targets::NewlyActive => {
            let before =
                load_repo_with(ctx, Some(root), &Candidate::default()).map_err(|(e, _)| e)?;
            let was = active_set(&before);
            active_set(&rc)
                .into_iter()
                .filter(|n| !was.contains(n))
                .collect()
        }
    };

    // The same context a plan would use, with the guard in front of its runner.
    let run_id = "preview";
    let pctx = crate::providers::with_env_path(
        crate::providers::exec_ctx(&ctx.dirs, ctx.opts.offline, false, run_id),
        &rc,
        &ctx.dirs,
    );
    let policy = InstalledCachePolicy::new(ctx, false);
    let mut pctx = policy.wrap(pctx);
    pctx.runner = Arc::new(NoCode {
        inner: pctx.runner.clone(),
    });
    let settings = crate::config_cmd::settings_for(&rc);
    let (registry, _handles) = crate::providers::registry_with_handles(
        &ctx.dirs,
        &pctx,
        &rc.m.facts,
        Some(&rc.repo),
        &rc.m.root,
        crate::providers::ScriptInputs {
            tags: &rc.m.machine.tags,
            settings: &settings,
            machine_provider: &rc.m.machine.provider,
        },
    );
    let (installed, failed, _) = installed_cached(&registry, &pctx, Some(&policy), None);
    let resolution = dots_resolve::resolve_full(
        &dots_resolve::Inputs {
            repo: &rc.repo,
            machine: &rc.m.machine,
            facts: &rc.m.facts,
            chain: &rc.chain,
            providers: &registry,
            installed: &installed,
        },
        &NoOffers,
        &settings,
    );

    let owned = dots_engine::State::load(&ctx.dirs.state_json()).0;
    let path_dirs: Vec<PathBuf> =
        std::env::split_paths(pctx.env.get("PATH").map(String::as_str).unwrap_or_default())
            .filter(|d| !d.as_os_str().is_empty())
            .collect();

    let mut active: Vec<String> = Vec::new();
    for name in &wanted {
        let Some(pr) = resolution.get(name) else {
            preview
                .skipped
                .push((name.clone(), "not part of this repo's set".into()));
            continue;
        };
        use dots_resolve::PackageState as S;
        match &pr.state {
            S::Active => {}
            S::Inert { condition } => {
                preview
                    .skipped
                    .push((name.clone(), format!("not for this machine: {condition}")));
                continue;
            }
            S::Excluded => {
                preview.skipped.push((name.clone(), "excluded".into()));
                continue;
            }
            S::Replaced { by } => {
                preview
                    .skipped
                    .push((name.clone(), format!("replaced by {by}")));
                continue;
            }
            S::Blocked { reason } => {
                preview.packages.push(PackageLine {
                    name: name.clone(),
                    provider: None,
                    native: None,
                    verdict: PackageVerdict::Conflict,
                    have: None,
                    want: None,
                    managed: false,
                    unchecked: false,
                    note: format!("blocked by policy: {reason}"),
                    shadow: None,
                });
                continue;
            }
        }
        active.push(name.clone());
        preview.packages.push(package_line(
            name,
            &rc,
            &resolution,
            &installed,
            &failed,
            &owned,
            &registry,
            &pctx,
            &path_dirs,
            &ctx.dirs.home,
        ));
    }
    // Resolution problems that name a package of the add are conflicts.
    for d in &resolution.errors {
        let hit = preview.packages.iter_mut().find(|p| {
            p.verdict != PackageVerdict::Conflict && d.message.contains(&format!("`{}`", p.name))
        });
        if let Some(p) = hit {
            p.verdict = PackageVerdict::Conflict;
            p.note = d.message.clone();
        } else {
            preview.warnings.push(d.clone());
        }
    }
    preview.warnings.extend(resolution.warnings.iter().cloned());

    preview.files = file_lines(ctx, &rc, &resolution, &active);
    Ok((preview, rc, resolution))
}

/// The resolution of `rc` with no provider asked: which packages are active here and what a
/// service unit links to, not what is installed. Enough to read a repo's skill units.
pub fn offline_resolution(rc: &RepoCtx) -> dots_resolve::Resolution {
    let reg = dots_providers::Registry::new();
    let installed = InstalledMap::new();
    let settings = crate::config_cmd::settings_for(rc);
    dots_resolve::resolve_full(
        &dots_resolve::Inputs {
            repo: &rc.repo,
            machine: &rc.m.machine,
            facts: &rc.m.facts,
            chain: &rc.chain,
            providers: &reg,
            installed: &installed,
        },
        &NoOffers,
        &settings,
    )
}

fn active_set(rc: &RepoCtx) -> std::collections::BTreeSet<String> {
    offline_resolution(rc)
        .active()
        .map(|p| p.name.clone())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn package_line(
    name: &str,
    rc: &RepoCtx,
    res: &Resolution,
    installed: &InstalledMap,
    failed: &std::collections::BTreeMap<String, String>,
    owned: &dots_engine::State,
    registry: &dots_providers::Registry,
    pctx: &Ctx,
    path_dirs: &[PathBuf],
    home: &Path,
) -> PackageLine {
    let pr = res.get(name).expect("checked by the caller");
    let pkg = rc.repo.packages.get(name);
    let mut line = PackageLine {
        name: name.to_string(),
        provider: None,
        native: None,
        verdict: PackageVerdict::New,
        have: None,
        want: None,
        managed: owned.packages.contains_key(name),
        unchecked: false,
        note: String::new(),
        shadow: None,
    };
    let Some(choice) = pr.chosen_provider() else {
        line.note = if pkg.is_some_and(|p| p.providers.is_empty()) {
            "files only, nothing to install".into()
        } else {
            "no provider here can install it".into()
        };
        if !pkg.is_some_and(|p| p.providers.is_empty()) {
            line.verdict = PackageVerdict::Conflict;
        }
        return line;
    };
    line.provider = Some(choice.id.clone());
    line.native = Some(choice.native_name.clone());
    let have = installed
        .get(&choice.id)
        .and_then(|m| m.get(&choice.native_name))
        .map(|i| i.version.clone());
    line.want = Some(pr.wanted.to_string()).filter(|w| w != "latest");
    // An instance whose read was refused (shell) tells nothing about the machine.
    let key = |scoped: bool| {
        if scoped {
            format!("{}/{name}", choice.id)
        } else {
            choice.id.clone()
        }
    };
    line.unchecked = have.is_none()
        && (failed.contains_key(&key(registry.has_scoped(&choice.id, name)))
            || choice.id == "script");
    let via = format!("{} {}", choice.id, choice.native_name);
    match have {
        Some(v) => {
            line.have = Some(v.clone());
            match dots_engine::diff(&pr.wanted, Some(&v)) {
                dots_engine::Change::None => {
                    line.verdict = PackageVerdict::Adopt;
                    line.note = if line.managed {
                        format!("{via} {v}, already installed by dots")
                    } else {
                        format!("{via} {v}, installed outside dots; nothing is reinstalled")
                    };
                }
                dots_engine::Change::Upgrade(to) | dots_engine::Change::Install(to) => {
                    line.verdict = PackageVerdict::Upgrade;
                    line.note =
                        format!("{via} {v} -> {}", to.unwrap_or_else(|| "newer".to_string()));
                }
                dots_engine::Change::Downgrade(to) => {
                    line.verdict = PackageVerdict::Upgrade;
                    line.note = format!("{via} {v} -> {to} (a downgrade)");
                }
            }
        }
        None => {
            line.note = if line.unchecked {
                format!(
                    "{via}; its check is code from the source and is not run in a preview, so it is shown as new"
                )
            } else {
                format!("{via}, not installed")
            };
            line.shadow = shadow_of(name, pkg, choice, registry, pctx, path_dirs, home);
            if let Some(s) = &line.shadow {
                line.verdict = PackageVerdict::Shadow;
                line.note = format!(
                    "{via}, not installed; {} already exists at {}",
                    s.bin, s.path
                );
            }
        }
    }
    line
}

/// A binary of this package that is already on PATH, owned by nobody (or by another package
/// manager), while the package itself is not installed.
fn shadow_of(
    name: &str,
    pkg: Option<&dots_model::Package>,
    choice: &dots_resolve::ProviderChoice,
    registry: &dots_providers::Registry,
    pctx: &Ctx,
    path_dirs: &[PathBuf],
    home: &Path,
) -> Option<Shadow> {
    let mut bins: Vec<String> = pkg.map(|p| p.bins.clone()).unwrap_or_default();
    if bins.is_empty() {
        bins.push(choice.native_name.rsplit('/').next()?.to_string());
        if name != choice.native_name {
            bins.push(name.to_string());
        }
    }
    let new_dir = provider_bin_dir(&choice.id, &pctx.home, home, path_dirs);
    for bin in bins {
        for copy in crate::bins::find_copies(path_dirs, &bin) {
            let real = dots_core::paths::canonicalize(&copy).unwrap_or_else(|_| copy.clone());
            let mut owner = crate::bins::cellar_owner(&real).map(|n| ("brew".to_string(), n));
            if owner.is_none() {
                for id in registry.ids() {
                    if let Some(p) = registry.get(id)
                        && let Ok(m) = p.owner_of(pctx, std::slice::from_ref(&real))
                        && let Some(native) = m.get(&real)
                    {
                        owner = Some((id.to_string(), native.clone()));
                        break;
                    }
                }
            }
            // The copy of this very package (same provider and name) is the package installed.
            if owner
                .as_ref()
                .is_some_and(|(p, n)| *p == choice.id && *n == choice.native_name)
            {
                continue;
            }
            let existing_dir = copy.parent().map(Path::to_path_buf);
            let wins = match (&existing_dir, &new_dir) {
                (Some(e), Some(n)) => {
                    let pos = |d: &PathBuf| path_dirs.iter().position(|p| p == d);
                    match (pos(e), pos(n)) {
                        (Some(a), Some(b)) if a < b => "existing",
                        (Some(a), Some(b)) if a > b => "new",
                        (Some(_), None) => "existing",
                        _ => "unknown",
                    }
                }
                _ => "unknown",
            };
            return Some(Shadow {
                bin,
                path: tilde(&copy, home),
                owner: owner.map(|(p, n)| format!("{p}:{n}")),
                wins,
            });
        }
    }
    None
}

/// The directory a provider puts executables in, when that is knowable without running it.
fn provider_bin_dir(
    id: &str,
    tools_home: &Path,
    home: &Path,
    path_dirs: &[PathBuf],
) -> Option<PathBuf> {
    match id {
        // brew's own executable sits in the directory its formulae link into.
        "brew" => path_dirs
            .iter()
            .find(|d| dots_core::exe::find_in(d, "brew").is_some())
            .cloned(),
        "cargo" => Some(tools_home.join(".cargo/bin")),
        "script" | "uv" => Some(home.join(".local/bin")),
        "apt" => Some(PathBuf::from("/usr/bin")),
        _ => None,
    }
}

// ----------------------------------------------------------------------------- files

fn file_lines(ctx: &Context, rc: &RepoCtx, res: &Resolution, packages: &[String]) -> Vec<FileLine> {
    if packages.is_empty() {
        return Vec::new();
    }
    let rf = RepoFiles {
        dirs: &ctx.dirs,
        rc,
        resolution: res,
    };
    let mut fctx = rf.base_ctx(&ctx.dirs.home, &ctx.dirs.state, "preview");
    fctx.dry_run = true;
    let resolved = rf.resolved_files(packages, &fctx);
    let home = &ctx.dirs.home;
    let backup = format!("{}/backup/<run-id>", tilde(&ctx.dirs.state, home));
    let mut out = Vec::new();
    for f in &resolved.files {
        if !packages.contains(&f.package) {
            continue;
        }
        let step = dots_files::plan(std::slice::from_ref(f), &fctx)
            .into_iter()
            .next();
        let Some(s) = step else { continue };
        let dst = tilde(&s.dst, home);
        let mode = mode_word(s.mode);
        let mut line = FileLine {
            package: f.package.clone(),
            dst: dst.clone(),
            mode,
            verdict: FileVerdict::New,
            note: String::new(),
            backup: None,
            diff: None,
        };
        match (s.action, s.from) {
            (Action::Failed, _) => {
                line.verdict = FileVerdict::Blocked;
                line.note = s
                    .error
                    .as_ref()
                    .map(|d| d.message.clone())
                    .unwrap_or_else(|| "cannot be written".into());
            }
            (Action::Create, _) => {
                line.verdict = FileVerdict::New;
                line.note = format!("{mode}, {} does not exist", dst);
            }
            (Action::Unchanged, _) => {
                line.verdict = FileVerdict::Same;
                line.note = format!("{mode}, already as the repo wants it");
            }
            // An existing file that already has the wanted content, not yet owned by dots.
            (Action::Update, Some(FileState::Ok)) => {
                line.verdict = FileVerdict::Same;
                line.note = format!("{mode}, already as the repo wants it (dots takes it over)");
            }
            (Action::Replace, _) => {
                line.verdict = FileVerdict::Replace;
                line.note = format!("{mode}, exists, is not owned by dots and differs");
                line.backup = Some(backup.clone());
                line.diff = dots_files::file_diff(f, &fctx);
            }
            (Action::Update | Action::Remove, from) => {
                line.verdict = FileVerdict::Edit;
                line.note = match from {
                    Some(FileState::Modified) => format!("{mode}, exists and differs"),
                    _ => format!("{mode}, changed in place"),
                };
                if s.backup != BackupKind::None {
                    line.backup = Some(backup.clone());
                }
                line.diff = dots_files::file_diff(f, &fctx);
            }
        }
        out.push(line);
    }
    // Entries that could not be resolved at all.
    for (pkg, entry, d) in resolved.failures {
        if !packages.contains(&pkg) {
            continue;
        }
        let dst = entry
            .dst
            .as_ref()
            .map(|p| format!("{p:?}"))
            .unwrap_or_default();
        out.push(FileLine {
            package: pkg,
            dst: dst.trim_matches('"').to_string(),
            mode: "unresolved",
            verdict: FileVerdict::Blocked,
            note: d.message,
            backup: None,
            diff: None,
        });
    }
    out
}

fn mode_word(m: dots_files::Mode) -> &'static str {
    use dots_files::Mode;
    match m {
        Mode::Link => "link",
        Mode::Copy => "copy",
        Mode::Render => "render",
        Mode::Inject => "inject",
        Mode::Dir => "dir",
        Mode::Terminfo => "terminfo",
        Mode::Reverse => "reverse",
    }
}
