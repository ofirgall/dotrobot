//! `Repo::load`: dots.toml, every bundle and every package, collecting all errors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dots_core::Diagnostic;

use crate::defs;
use crate::effective::{EffectiveInfo, PlatformKeyRef};
use crate::follow::{Follows, ItemKind};
use crate::load::{load_typed, read_source, top_key_span};
use crate::setting::DeclProblem;
use crate::source::{Diags, SourceFile};
use crate::tree::{Duplicate, group, walk_bundles, walk_packages};
use crate::types::{Bundle, Package, ProviderConfig, RepoManifest, skill_name_problem};

/// A loaded repository.
#[derive(Debug, Clone)]
pub struct Repo {
    pub root: PathBuf,
    pub manifest: RepoManifest,
    pub bundles: BTreeMap<String, Bundle>,
    pub packages: BTreeMap<String, Package>,
    /// Every `[platform."<key>"]` key in the definition files (and, after
    /// [`Repo::effective`], in the override files), for the `unknown-platform` lint.
    pub platform_keys: Vec<PlatformKeyRef>,
    /// Set by [`Repo::effective`]: provenance and the raw objects. `None` on a plain load.
    pub effective: Option<Arc<EffectiveInfo>>,
    /// What following `[[upstream]]` entries added (see [`Repo::follow`]); empty otherwise.
    pub follows: Follows,
}

/// Result of a successful load: the value plus lint warnings (such as `escape-hatch-path`).
#[derive(Debug, Clone)]
pub struct Loaded<T> {
    pub value: T,
    pub warnings: Vec<Diagnostic>,
}

/// Every problem found while loading. Never empty `errors`.
#[derive(Debug, Clone)]
pub struct LoadErrors {
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
}

impl LoadErrors {
    pub fn codes(&self) -> Vec<&str> {
        self.errors.iter().map(|d| d.code.as_str()).collect()
    }
}

impl Repo {
    /// Load `dots.toml`, `bundles/*.toml` and `packages/*/package.toml` under `root`.
    ///
    /// All files are parsed even when one fails; the error list holds every problem found.
    pub fn load(root: &Path) -> Result<Loaded<Repo>, LoadErrors> {
        let mut diags = Diags::default();

        let mut keys = Vec::new();
        let manifest = load_manifest(root, &mut diags, &mut keys);
        let bundles = load_bundles(root, &mut diags, &mut keys);
        let packages = load_packages(root, &mut diags, &mut keys);

        match (manifest, diags.errors.is_empty()) {
            (Some(manifest), true) => Ok(Loaded {
                value: Repo {
                    root: root.to_path_buf(),
                    manifest,
                    bundles,
                    packages,
                    platform_keys: keys,
                    effective: None,
                    follows: Follows::default(),
                },
                warnings: diags.warnings,
            }),
            _ => Err(LoadErrors {
                errors: diags.errors,
                warnings: diags.warnings,
            }),
        }
    }

    /// `dots-too-old` when `requires_dots` is not met by the running dots version.
    pub fn check_dots_version(&self, current: &str) -> Option<Diagnostic> {
        self.manifest.check_dots_version(current)
    }

    /// Display path of a package's `package.toml` (`packages/cli/fd/package.toml`). A name not
    /// in the repo gets the flat form.
    pub fn package_file(&self, name: &str) -> String {
        match self.packages.get(name) {
            Some(p) if !p.rel.is_empty() => format!("{}/package.toml", p.rel),
            _ => format!("packages/{name}/package.toml"),
        }
    }

    /// Display path of a bundle's file (`bundles/desktop/mac.toml`). A name not in the repo
    /// gets the flat form.
    pub fn bundle_file(&self, name: &str) -> String {
        match self.bundles.get(name) {
            Some(b) if !b.path.is_empty() => b.path.clone(),
            _ => format!("bundles/{name}.toml"),
        }
    }
}

/// `dots-too-old` read from `dots.toml` alone, for a repo that does not load: a repo written
/// for a newer dots usually fails on a key this dots does not know, and "upgrade dots" is the
/// error worth showing then, not the unknown key.
pub fn check_dots_version_early(root: &Path, current: &str) -> Option<Diagnostic> {
    let text = std::fs::read_to_string(root.join("dots.toml")).ok()?;
    let doc: toml_edit::DocumentMut = text.parse().ok()?;
    let req = doc.get("requires_dots")?.as_str()?;
    crate::version::check_requires_dots(req, current, "dots.toml")
}

impl RepoManifest {
    /// `dots-too-old` when `requires_dots` is not met by the running dots version.
    pub fn check_dots_version(&self, current: &str) -> Option<Diagnostic> {
        crate::version::check_requires_dots(self.requires_dots.as_deref()?, current, "dots.toml")
    }
}

fn load_manifest(
    root: &Path,
    diags: &mut Diags,
    keys: &mut Vec<PlatformKeyRef>,
) -> Option<RepoManifest> {
    let path = root.join("dots.toml");
    let src = read_source(&path, "dots.toml".into(), "dots.toml".into(), diags)?;
    load_typed::<RepoManifest>(&src, &defs::REPO, false, diags).map(|l| {
        let mut m = l.value;
        m.spans = l.spans;
        keys.extend(l.platform_keys);
        m
    })
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    v
}

/// Repo-relative path with `/` separators.
fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Report every name found at two or more places; the caller drops them all.
fn report_duplicates(dups: &[Duplicate], file_of: impl Fn(&str) -> String, diags: &mut Diags) {
    for d in dups {
        let files: Vec<String> = d.paths.iter().map(|p| file_of(p)).collect();
        let (left, right) = (files[0].clone(), files[1..].join(", "));
        let stub = SourceFile::new(
            left.clone(),
            format!("{}:{}", d.kind.word(), d.name),
            String::new(),
        );
        diags.error(
            "duplicate-name",
            &[
                ("kind", d.kind.noun()),
                ("name", &d.name),
                ("left", &left),
                ("right", &right),
            ],
            &stub,
            None,
        );
    }
}

fn load_bundles(
    root: &Path,
    diags: &mut Diags,
    keys: &mut Vec<PlatformKeyRef>,
) -> BTreeMap<String, Bundle> {
    let mut out = BTreeMap::new();
    let found = walk_bundles(&root.join("bundles"));
    let (unique, dups) = group(
        ItemKind::Bundle,
        found.iter().map(|(n, p)| (n.clone(), rel_of(root, p))),
    );
    report_duplicates(&dups, |p| p.to_string(), diags);
    for (stem, path) in found {
        let display = rel_of(root, &path);
        if unique.get(&stem) != Some(&display) {
            continue;
        }
        let Some(src) = read_source(&path, display.clone(), format!("bundle:{stem}"), diags) else {
            continue;
        };
        if let Some(l) = load_typed::<Bundle>(&src, &defs::BUNDLE, false, diags) {
            let mut b = l.value;
            b.name = stem.clone();
            b.path = display;
            b.spans = l.spans;
            keys.extend(l.platform_keys);
            out.insert(stem, b);
        }
    }
    out
}

fn load_packages(
    root: &Path,
    diags: &mut Diags,
    keys: &mut Vec<PlatformKeyRef>,
) -> BTreeMap<String, Package> {
    let mut out = BTreeMap::new();
    let walk = walk_packages(&root.join("packages"));
    // A directory with no package.toml anywhere under it (a placeholder, a leftover) is not a
    // package: warn and skip it, it must not break every command.
    for dir in &walk.empty {
        let rel = rel_of(root, dir);
        let stub = SourceFile::new(
            format!("{rel}/package.toml"),
            format!(
                "package:{}",
                dir.file_name().and_then(|s| s.to_str()).unwrap_or("")
            ),
            String::new(),
        );
        diags.report(true, "package-missing-manifest", &[], &stub, None, None);
    }
    let (unique, dups) = group(
        ItemKind::Package,
        walk.packages
            .iter()
            .map(|(n, d)| (n.clone(), rel_of(root, d))),
    );
    report_duplicates(&dups, |p| format!("{p}/package.toml"), diags);
    for (dirname, dir) in &walk.packages {
        let (dirname, dir) = (dirname.as_str(), dir.clone());
        let rel = rel_of(root, &dir);
        if unique.get(dirname) != Some(&rel) {
            continue;
        }
        let display = format!("{rel}/package.toml");
        let Some(src) = read_source(
            &dir.join("package.toml"),
            display,
            format!("package:{dirname}"),
            diags,
        ) else {
            continue;
        };
        // `@` prefixes names dots generates for itself (the watcher service is `@dots`).
        if dirname.starts_with('@') {
            diags.report(
                false,
                "schema-name-mismatch",
                &[("declared", dirname), ("expected", "a name without a leading `@`")],
                &src,
                None,
                Some("The `@` prefix is reserved for names dots generates; rename the package directory.".into()),
            );
            continue;
        }
        let Some(l) = load_typed::<Package>(&src, &defs::PACKAGE, true, diags) else {
            continue;
        };
        let mut pkg = l.value;
        if pkg.name.is_empty() && top_key_span(&src, "name").is_none() {
            diags.file_error("schema-missing-key", &[("key", "name")], &src);
            continue;
        }
        if pkg.name != dirname {
            let (declared, expected) = (pkg.name.clone(), dirname.to_string());
            diags.error(
                "schema-name-mismatch",
                &[("declared", &declared), ("expected", &expected)],
                &src,
                top_key_span(&src, "name"),
            );
            continue;
        }
        if let Err(e) = pkg.finish() {
            diags.error(
                "schema-invalid-value",
                &[("key", "providers"), ("detail", &e)],
                &src,
                None,
            );
            continue;
        }
        if !check_setting_decls(&pkg, &src, diags) {
            continue;
        }
        pkg.spans = l.spans.clone();
        if !check_skill_names(&pkg, &src, diags) {
            continue;
        }
        pkg.manual = load_manual(&pkg.name, &rel, &dir, diags);
        pkg.dir = dir.clone();
        pkg.rel = rel;
        // What providers attach (the browser-ext "Enable" step), unless a file already has the id.
        for a in crate::manual::browser_ext_actions(&pkg, &dir) {
            if !pkg.manual.iter().any(|m| m.id == a.id) {
                pkg.manual.push(a);
            }
        }
        pkg.escape_hatch_paths = l.escape_hatch;
        pkg.spans = l.spans;
        keys.extend(l.platform_keys);
        out.insert(dirname.to_string(), pkg);
    }
    out
}

/// The package's `manual/*.md` files. A bad file is an error (`manual-invalid`) that does not
/// hide the package's other problems; two files with the same id are `manual-duplicate-id`.
fn load_manual(
    name: &str,
    rel: &str,
    dir: &Path,
    diags: &mut Diags,
) -> Vec<crate::manual::ManualAction> {
    let mut out: Vec<crate::manual::ManualAction> = Vec::new();
    for path in sorted_entries(&dir.join("manual")) {
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let display = format!("{rel}/manual/{stem}.md");
        let Some(src) = read_source(&path, display, format!("package:{name}"), diags) else {
            continue;
        };
        match crate::manual::parse(name, stem, &path, &src.text) {
            Err(p) => {
                let at = p.line.and_then(|l| line_span(&src, l));
                diags.error("manual-invalid", &[("detail", &p.detail)], &src, at);
            }
            Ok(a) => {
                if let Some(first) = out.iter().find(|o| o.id == a.id) {
                    let (id, other) = (a.full_id(), first.path.display().to_string());
                    diags.error(
                        "manual-duplicate-id",
                        &[("id", &id), ("other", &other)],
                        &src,
                        None,
                    );
                } else {
                    out.push(a);
                }
            }
        }
    }
    out
}

/// Byte range of 1-based `line`.
fn line_span(src: &SourceFile, line: u32) -> Option<std::ops::Range<usize>> {
    let mut start = 0usize;
    for (i, l) in src.text.split_inclusive('\n').enumerate() {
        if i as u32 + 1 == line {
            return Some(start..start + l.len());
        }
        start += l.len();
    }
    None
}

/// The names of the package's skills (`[[skills]]` and `[providers.agent-skill]`, whose name
/// defaults to the package's) are directory names: one path component each, and none twice.
/// Returns false when the package must be dropped.
fn check_skill_names(pkg: &Package, src: &SourceFile, diags: &mut Diags) -> bool {
    let mut ok = true;
    let mut report = |key: String, span_key: &str, detail: String| {
        ok = false;
        // The name's own line, else its table's.
        let at = pkg
            .spans
            .get(&format!("{span_key}.name"))
            .or_else(|| pkg.spans.get(span_key));
        let span = at.and_then(|(line, _)| line_span(src, *line));
        diags.report(
            false,
            "schema-invalid-value",
            &[("key", &key), ("detail", &detail)],
            src,
            span,
            Some(
                "A skill name is the name of its directory; use letters, digits, `-` and `_`."
                    .into(),
            ),
        );
    };
    // (key, name, where it is written)
    let mut names: Vec<(String, String, String)> = Vec::new();
    if let Some(ProviderConfig::AgentSkill(a)) = pkg.providers.get("agent-skill") {
        names.push((
            "providers.agent-skill.name".into(),
            a.name.clone().unwrap_or_else(|| pkg.name.clone()),
            "providers.agent-skill".into(),
        ));
    }
    for (i, e) in pkg.skills.iter().enumerate() {
        names.push((
            format!("skills[{i}].name"),
            e.name.clone(),
            format!("skills.{i}"),
        ));
    }
    // A platform table can add skills too (`[platform.macos]` `skills = [...]`).
    for (plat, table) in &pkg.platform {
        let list = table.get("skills").and_then(|v| v.as_array());
        for (i, e) in list.into_iter().flatten().enumerate() {
            if let Some(name) = e.get("name").and_then(|n| n.as_str()) {
                let key = format!("platform.{plat}.skills[{i}].name");
                if let Some(problem) = skill_name_problem(name) {
                    report(key, &format!("platform.{plat}.skills"), problem);
                }
            }
        }
    }
    for (i, (key, name, at)) in names.iter().enumerate() {
        if let Some(problem) = skill_name_problem(name) {
            report(key.clone(), at, problem);
        } else if let Some((first, ..)) = names[..i].iter().find(|(_, n, _)| n == name) {
            report(
                key.clone(),
                at,
                format!("another skill of this package is already named `{name}` (see `{first}`)"),
            );
        }
    }
    ok
}

/// `[settings.<key>]`: exactly one of `default` / `required`, and a consistent declaration
/// (ARCHITECTURE §17.1). Returns false when the package must be dropped.
fn check_setting_decls(pkg: &Package, src: &SourceFile, diags: &mut Diags) -> bool {
    let mut ok = true;
    for (key, decl) in &pkg.settings {
        let Err(problem) = decl.check_decl() else {
            continue;
        };
        ok = false;
        let span = pkg
            .spans
            .get(&format!("settings.{key}"))
            .and_then(|(line, _)| line_span(src, *line));
        let setting = format!("{}.{key}", pkg.name);
        match problem {
            DeclProblem::NoDefault => {
                diags.error("setting-no-default", &[("setting", &setting)], src, span)
            }
            DeclProblem::Invalid(detail) => diags.report(
                false,
                "schema-invalid-value",
                &[("key", &format!("settings.{key}")), ("detail", &detail)],
                src,
                span,
                Some(format!("Fix the declaration of `{setting}`.")),
            ),
        }
    }
    ok
}
