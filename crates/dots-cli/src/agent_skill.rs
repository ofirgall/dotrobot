//! Agent skills (ARCHITECTURE 5.2.2): a skill directory placed into each agent's skills
//! directory as owned files. A package declares skills as `[[skills]]` entries (any number,
//! next to any provider) or as its `[providers.agent-skill]` table (one, for a package that is
//! only a skill); both are one kind of declaration here ([`SkillDecl`]).
//!
//! A skill is not installed by a package manager, it is *placed*: so each declaration is
//! expanded here into ordinary file entries and goes through the files phase like any
//! `[[files]]`. That gives skills, for free, everything files have:
//! ownership, backups of what was there, restore, removal with the package, drift states and
//! the `enforce` integrity policy (an edited skill is `tampered`, and the next apply restores
//! it).
//!
//! Per agent and per file of the skill directory:
//!
//! * `SKILL.md` is a `markdown` render: its frontmatter is the source's merged with the
//!   declaration's `frontmatter` (overrides included) and its body is the source's, with any
//!   `SKILL.md.patch` applied;
//! * every other file is a link into the checkout, unless a `<file>.patch` exists for it, in
//!   which case it is a render of the file with the patch applied.
//!
//! Patches live next to the package's overrides: `overrides/packages/<pkg>/<path inside the
//! skill>.patch` (repo scope) for `agent-skill`, and `overrides/packages/<pkg>/skills/<name>/<path
//! inside the skill>.patch` for a `[[skills]]` entry; the same under
//! `machines/<profile>/overrides/` and under the machine-local overrides directory, applied in
//! that order.
//!
//! Two declarations that would place the same skill name for the same agent (two packages, or
//! `agent-skill` and a `[[skills]]` entry of one) are an error naming both, and neither is
//! placed: see [`SkillClaims`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::Diagnostic;
use dots_files::FilesCtx;
use dots_model::{
    FileEntry, Layer, Layers, Package, PlatformString, ProviderConfig, skill_name_problem,
};
use serde_json::{Map, Value};

use crate::files_phase::RepoFiles;
use crate::skill_units::{Held, PackageUnits};

/// The agents dots knows, with the directory each keeps its skills in.
pub const BUILTIN_AGENTS: &[(&str, &str)] = &[
    ("claude", "~/.claude/skills"),
    ("codex", "~/.codex/skills"),
    ("pi", "~/.pi/agent/skills"),
];

/// Every agent dots can place skills for: the built-in ones plus `dots.toml`
/// `[provider.agent-skill.agents]` (`name = "~/.name/skills"`), which can also redirect a
/// built-in one. Values keep their `~`.
pub fn agent_targets(provider: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BUILTIN_AGENTS
        .iter()
        .map(|(id, dir)| (id.to_string(), dir.to_string()))
        .collect();
    if let Some(Value::Object(custom)) = provider.get("agent-skill").and_then(|v| v.get("agents")) {
        for (id, dir) in custom {
            if let Some(d) = dir.as_str() {
                out.insert(id.clone(), d.to_string());
            }
        }
    }
    out
}

/// `~/x` (or an absolute path) against `home`.
pub fn expand(dir: &str, home: &Path) -> PathBuf {
    match dir.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if dir == "~" => home.to_path_buf(),
        None => PathBuf::from(dir),
    }
}

/// Is the agent there? Its skills directory's parent (`~/.claude`, `~/.pi/agent`) exists.
pub fn detected(dir: &str, home: &Path) -> bool {
    expand(dir, home).parent().is_some_and(Path::is_dir)
}

/// One file of an expanded skill.
pub struct SkillFile {
    pub entry: FileEntry,
    /// Set on `SKILL.md`: the frontmatter overrides for the file engine.
    pub frontmatter: Option<Map<String, Value>>,
}

/// Which form declared a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillForm {
    /// The package's `[providers.agent-skill]` table.
    AgentSkill,
    /// A `[[skills]]` entry.
    Section,
}

impl SkillForm {
    /// How the form reads in a message.
    pub fn word(self) -> &'static str {
        match self {
            SkillForm::AgentSkill => "agent-skill",
            SkillForm::Section => "[[skills]]",
        }
    }
}

/// One skill a package declares, from either form, as written (the name is not checked yet).
#[derive(Debug, Clone)]
pub struct SkillDecl {
    pub form: SkillForm,
    /// The directory name it is placed under: `name`, which for `agent-skill` defaults to the
    /// package's.
    pub name: String,
    /// The source directory in the package, as written; `skill` or `skills/<name>` by default.
    pub src: String,
    /// `agents` as written; empty means every agent found on the machine.
    pub agents: Vec<String>,
    pub when: Option<String>,
    pub frontmatter: BTreeMap<String, Value>,
    /// The key it is written under, for messages: `providers.agent-skill`, `skills[1]`.
    pub key: String,
    /// Where its frontmatter sits in the effective object: `providers.agent-skill.frontmatter`
    /// or `skills.<name>.frontmatter`.
    pub frontmatter_path: String,
    /// Where `<file>.patch` files are looked for under each override scope's `packages/`:
    /// `<pkg>` for `agent-skill`, `<pkg>/skills/<name>` for a `[[skills]]` entry.
    pub patch_dir: String,
}

/// Every skill `pkg` declares: the `agent-skill` table first, then the `[[skills]]` entries
/// in order.
pub fn skill_decls(package: &str, pkg: &Package) -> Vec<SkillDecl> {
    let mut out = Vec::new();
    if let Some(ProviderConfig::AgentSkill(a)) = pkg.providers.get("agent-skill") {
        out.push(SkillDecl {
            form: SkillForm::AgentSkill,
            name: a.name.clone().unwrap_or_else(|| package.to_string()),
            src: a.src.clone().unwrap_or_else(|| "skill".into()),
            agents: a.agents.clone(),
            when: a.when.clone(),
            frontmatter: a.frontmatter.clone(),
            key: "providers.agent-skill".into(),
            frontmatter_path: "providers.agent-skill.frontmatter".into(),
            patch_dir: package.to_string(),
        });
    }
    for (i, e) in pkg.skills.iter().enumerate() {
        out.push(SkillDecl {
            form: SkillForm::Section,
            name: e.name.clone(),
            src: e
                .src
                .clone()
                .unwrap_or_else(|| format!("skills/{}", e.name)),
            agents: e.agents.clone(),
            when: e.when.clone(),
            frontmatter: e.frontmatter.clone(),
            key: format!("skills[{i}]"),
            frontmatter_path: format!("skills.{}.frontmatter", e.name),
            patch_dir: format!("{package}/skills/{}", e.name),
        });
    }
    out
}

/// A declaration whose `when` holds, with a legal name and its agents resolved.
#[derive(Debug, Clone)]
pub struct SkillPlace {
    pub decl: SkillDecl,
    /// `(agent id, skills directory as written, with its `~`)`.
    pub agents: Vec<(String, String)>,
}

/// Who places which skill where, over every active package: the check for "one owner per
/// skill directory".
#[derive(Debug, Default)]
pub struct SkillClaims(BTreeMap<(PathBuf, String), Vec<String>>);

impl SkillClaims {
    /// Record what `package` places, for the home `home`.
    pub fn add(&mut self, package: &str, places: &[SkillPlace], home: &Path) {
        for p in places {
            let owner = format!("`{package}` ({})", p.decl.form.word());
            for (_, dir) in &p.agents {
                let owners = self
                    .0
                    .entry((expand(dir, home), p.decl.name.clone()))
                    .or_default();
                if !owners.contains(&owner) {
                    owners.push(owner.clone());
                }
            }
        }
    }

    /// Everyone who places `skill` into `dir`, when more than one does.
    fn contested(&self, dir: &Path, skill: &str) -> Option<&[String]> {
        self.0
            .get(&(dir.to_path_buf(), skill.to_string()))
            .filter(|o| o.len() > 1)
            .map(Vec::as_slice)
    }
}

/// The skill gate of one package (`skill_units`): its units, when it is followed, and where the
/// skills that are not accepted are collected.
pub struct Gate<'a> {
    pub units: Option<&'a PackageUnits>,
    pub held: &'a mut Vec<Held>,
}

/// What expanding a package's skills gave: the files of the skills that can be placed, and
/// one error per skill that cannot (its name is the first element).
#[derive(Default)]
pub struct Skills {
    pub files: Vec<SkillFile>,
    pub failures: Vec<(String, Diagnostic)>,
}

fn plain(s: String) -> Option<PlatformString> {
    Some(PlatformString::Plain(s))
}

fn pkg_file(pkg: &Package) -> String {
    pkg.dir.join("package.toml").display().to_string()
}

fn invalid(pkg: &Package, key: &str, detail: String) -> Diagnostic {
    Diagnostic::from_code(
        "schema-invalid-value",
        &[
            ("key", key),
            ("file", &pkg_file(pkg)),
            ("line", "1"),
            ("detail", &detail),
        ],
    )
}

/// Every file below `dir`, as `/`-separated paths relative to it, sorted. `.git` and
/// `.DS_Store` are not part of a skill. A directory that cannot be read is skipped.
pub fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
    walk_checked(dir, rel, out, &mut None);
}

/// [`walk`], remembering in `problem` the first directory or entry that could not be read
/// (the files found are the same). The skill hash (`skill_units`) holds a skill whose tree
/// could not be read completely, instead of hashing a part of it.
pub fn walk_checked(dir: &Path, rel: &str, out: &mut Vec<String>, problem: &mut Option<String>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            problem.get_or_insert_with(|| format!("{}: {e}", dir.display()));
            return;
        }
    };
    let mut items = Vec::new();
    for e in rd {
        match e {
            Ok(e) => items.push(e),
            Err(e) => {
                problem.get_or_insert_with(|| format!("{}: {e}", dir.display()));
            }
        }
    }
    items.sort_by_key(|e| e.file_name());
    for e in items {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == ".DS_Store" {
            continue;
        }
        let r = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if e.path().is_dir() {
            walk_checked(&e.path(), &r, out, problem);
        } else {
            out.push(r);
        }
    }
}

/// The agents a skill goes to: `agents` as written (an unknown one is an error), else every
/// agent found on this machine.
fn agents_for(
    pkg: &Package,
    decl: &SkillDecl,
    targets: &BTreeMap<String, String>,
    home: &Path,
) -> Result<Vec<(String, String)>, Diagnostic> {
    if decl.agents.is_empty() {
        return Ok(targets
            .iter()
            .filter(|(_, d)| detected(d, home))
            .map(|(id, d)| (id.clone(), d.clone()))
            .collect());
    }
    let mut out = Vec::new();
    for a in &decl.agents {
        match targets.get(a) {
            Some(d) => out.push((a.clone(), d.clone())),
            None => {
                let known = targets.keys().cloned().collect::<Vec<_>>().join(", ");
                return Err(invalid(
                    pkg,
                    &format!("{}.agents", decl.key),
                    format!(
                        "unknown agent `{a}` (known: {known}); add it under \
                         `[provider.agent-skill.agents]` in dots.toml"
                    ),
                ));
            }
        }
    }
    Ok(out)
}

/// Put `layer` on every edit table (`{ remove = [..] }`, `{ remove = true }`) that has none.
fn label_edits(over: &mut Map<String, Value>, path: &str, layer: &dyn Fn(&str) -> String) {
    for (k, v) in over.iter_mut() {
        let key = if path.is_empty() {
            k.clone()
        } else {
            format!("{path}.{k}")
        };
        if let Value::Object(m) = v {
            if is_edit(m) {
                m.entry("layer")
                    .or_insert_with(|| Value::String(layer(&key)));
            } else {
                label_edits(m, &key, layer);
            }
        }
    }
}

/// `{ add, remove, prepend }` (and a `layer`) and nothing else.
fn is_edit(m: &Map<String, Value>) -> bool {
    m.keys()
        .any(|k| matches!(k.as_str(), "add" | "remove" | "prepend"))
        && m.keys()
            .all(|k| matches!(k.as_str(), "add" | "remove" | "prepend" | "layer"))
}

impl RepoFiles<'_> {
    /// The patch layers of `<patch_dir>/<rel>` that exist, lowest scope first.
    fn skill_patches(&self, patch_dir: &str, rel: &str) -> Vec<String> {
        let root = &self.rc.m.root;
        let mut scopes = vec![root.join("overrides")];
        if let Some(profile) = &self.rc.m.machine.profile {
            scopes.push(root.join("machines").join(profile).join("overrides"));
        }
        scopes.push(self.dirs.config.join("overrides"));
        scopes
            .into_iter()
            .map(|s| {
                s.join("packages")
                    .join(patch_dir)
                    .join(format!("{rel}.patch"))
            })
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .collect()
    }

    /// The frontmatter overrides of a skill declaration, each edit that stands alone labelled
    /// with the layer that wrote it, so a failed edit names it (edits of several layers carry
    /// their labels from the merge).
    fn labelled_frontmatter(
        &self,
        name: &str,
        pkg: &Package,
        decl: &SkillDecl,
    ) -> Map<String, Value> {
        let info = self.rc.repo.effective.as_deref();
        let address = format!("pkg:{name}");
        let layer = |path: &str| {
            info.and_then(|i| i.source_of(&address, &format!("{}.{path}", decl.frontmatter_path)))
                .unwrap_or_else(|| format!("definition ({})", pkg_file(pkg)))
        };
        let mut over: Map<String, Value> = decl.frontmatter.clone().into_iter().collect();
        label_edits(&mut over, "", &layer);
        over
    }

    /// The skills `pkg` places on this machine: each declaration whose `when` holds, with its
    /// name checked (it becomes a directory) and its agents resolved. A declaration that
    /// cannot be placed is an error in its own right.
    ///
    /// A followed skill that is not accepted (`gate`: its package's units, checked against the
    /// lock) is not placed: it is left out and added to `held`. It makes no claim either.
    pub fn skill_places(
        &self,
        name: &str,
        pkg: &Package,
        ctx: &FilesCtx,
        when: &dyn Fn(&str) -> Result<bool, String>,
        gate: &mut Gate<'_>,
    ) -> Vec<Result<SkillPlace, (String, Diagnostic)>> {
        let targets = agent_targets(&self.rc.repo.manifest.provider);
        skill_decls(name, pkg)
            .into_iter()
            .filter_map(|decl| {
                let fail = |d| Some(Err((decl.name.clone(), d)));
                if let Some(problem) = skill_name_problem(&decl.name) {
                    return fail(invalid(pkg, &format!("{}.name", decl.key), problem));
                }
                if let Some(c) = &decl.when {
                    match when(c) {
                        Ok(true) => {}
                        Ok(false) => return None,
                        Err(e) => return fail(invalid(pkg, &format!("{}.when", decl.key), e)),
                    }
                }
                match agents_for(pkg, &decl, &targets, &ctx.home) {
                    Ok(agents) => {
                        if let Some(g) = gate.units.filter(|_| !agents.is_empty())
                            && let Err(h) = g.check_decl(&decl, &self.rc.lock)
                        {
                            gate.held.push(*h);
                            return None;
                        }
                        Some(Ok(SkillPlace { decl, agents }))
                    }
                    Err(d) => fail(d),
                }
            })
            .collect()
    }

    /// The skills of `pkg` as file entries, one set per agent. A skill with nothing to place
    /// (its `when` is false, no agent is installed) gives nothing; one that cannot be placed
    /// gives a failure: a bad name, a source without `SKILL.md`, an unknown agent, or another
    /// declaration placing the same skill for the same agent (`claims`), in which case that
    /// agent's copy is placed by neither (the skill's other agents still get theirs).
    pub fn skill_files(
        &self,
        name: &str,
        pkg: &Package,
        ctx: &FilesCtx,
        when: &dyn Fn(&str) -> Result<bool, String>,
        claims: &SkillClaims,
        gate: &mut Gate<'_>,
    ) -> Skills {
        let mut out = Skills::default();
        for place in self.skill_places(name, pkg, ctx, when, gate) {
            let place = match place {
                Ok(p) => p,
                Err(f) => {
                    out.failures.push(f);
                    continue;
                }
            };
            match self.expand_skill(name, pkg, ctx, &place, claims) {
                Ok((files, conflict)) => {
                    out.files.extend(files);
                    out.failures
                        .extend(conflict.map(|d| (place.decl.name.clone(), d)));
                }
                Err(d) => out.failures.push((place.decl.name.clone(), d)),
            }
        }
        out
    }

    fn expand_skill(
        &self,
        name: &str,
        pkg: &Package,
        ctx: &FilesCtx,
        place: &SkillPlace,
        claims: &SkillClaims,
    ) -> Result<(Vec<SkillFile>, Option<Diagnostic>), Diagnostic> {
        let decl = &place.decl;
        let src_dir = pkg.dir.join(&decl.src);
        let mut rels = Vec::new();
        walk(&src_dir, "", &mut rels);
        if !rels.iter().any(|r| r == "SKILL.md") {
            return Err(invalid(
                pkg,
                &format!("{}.src", decl.key),
                format!("`{}` has no SKILL.md", src_dir.display()),
            ));
        }
        let src_rel = decl.src.trim_end_matches('/');
        let mut contested = None;
        let mut out = Vec::new();
        for (agent, dir) in &place.agents {
            let target = expand(dir, &ctx.home);
            if let Some(owners) = claims.contested(&target, &decl.name) {
                contested.get_or_insert_with(|| {
                    Diagnostic::from_code(
                        "skill-conflict",
                        &[
                            ("skill", &decl.name),
                            ("agent", agent),
                            ("owners", &owners.join(" and ")),
                        ],
                    )
                });
                continue;
            }
            for rel in &rels {
                let src = format!("{src_rel}/{rel}");
                let dst = format!("{}/{}/{rel}", dir.trim_end_matches('/'), decl.name);
                let patches = self.skill_patches(&decl.patch_dir, rel);
                let is_skill_md = rel == "SKILL.md";
                let mut entry = FileEntry {
                    dst: plain(dst),
                    src: Some(src.clone()),
                    ..FileEntry::default()
                };
                if is_skill_md || !patches.is_empty() {
                    let mut layers = vec![Layer::Path(src)];
                    layers.extend(patches.into_iter().map(Layer::Path));
                    entry.mode = Some("render".into());
                    entry.format = Some(if is_skill_md { "markdown" } else { "text" }.into());
                    entry.src = None;
                    entry.layers = Some(Layers::List(layers));
                } else {
                    entry.mode = Some("link".into());
                }
                out.push(SkillFile {
                    entry,
                    frontmatter: is_skill_md.then(|| self.labelled_frontmatter(name, pkg, decl)),
                });
            }
        }
        Ok((out, contested))
    }
}
