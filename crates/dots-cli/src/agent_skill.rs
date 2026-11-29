//! `agent-skill` packages (ARCHITECTURE 5.2.2): a skill directory placed into each agent's
//! skills directory as owned files.
//!
//! A skill is not installed by a package manager, it is *placed*: so the package's
//! `[providers.agent-skill]` table is expanded here into ordinary file entries and goes through
//! the files phase like any `[[files]]`. That gives skills, for free, everything files have:
//! ownership, backups of what was there, restore, removal with the package, drift states and
//! the `enforce` integrity policy (an edited skill is `tampered`, and the next apply restores
//! it).
//!
//! Per agent and per file of the skill directory:
//!
//! * `SKILL.md` is a `markdown` render: its frontmatter is the source's merged with the
//!   package's `[providers.agent-skill.frontmatter]` (overrides included) and its body is the
//!   source's, with any `SKILL.md.patch` applied;
//! * every other file is a link into the checkout, unless a `<file>.patch` exists for it, in
//!   which case it is a render of the file with the patch applied.
//!
//! Patches live next to the package's overrides: `overrides/packages/<pkg>/<path inside the
//! skill>.patch` (repo scope), the same under `machines/<profile>/overrides/` and under the
//! machine-local overrides directory, applied in that order.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::Diagnostic;
use dots_files::FilesCtx;
use dots_model::{AgentSkill, FileEntry, Layer, Layers, Package, PlatformString, ProviderConfig};
use serde_json::{Map, Value};

use crate::files_phase::RepoFiles;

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
/// `.DS_Store` are not part of a skill.
fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<_> = rd.flatten().collect();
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
            walk(&e.path(), &r, out);
        } else {
            out.push(r);
        }
    }
}

/// The agents a skill goes to: `agents` as written (an unknown one is an error), else every
/// agent found on this machine.
fn agents_for(
    pkg: &Package,
    cfg: &AgentSkill,
    targets: &BTreeMap<String, String>,
    home: &Path,
) -> Result<Vec<(String, String)>, Diagnostic> {
    if cfg.agents.is_empty() {
        return Ok(targets
            .iter()
            .filter(|(_, d)| detected(d, home))
            .map(|(id, d)| (id.clone(), d.clone()))
            .collect());
    }
    let mut out = Vec::new();
    for a in &cfg.agents {
        match targets.get(a) {
            Some(d) => out.push((a.clone(), d.clone())),
            None => {
                let known = targets.keys().cloned().collect::<Vec<_>>().join(", ");
                return Err(invalid(
                    pkg,
                    "providers.agent-skill.agents",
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

impl RepoFiles<'_> {
    /// The patch layers of `<pkg>/<rel>` that exist, lowest scope first.
    fn skill_patches(&self, pkg: &str, rel: &str) -> Vec<String> {
        let root = &self.rc.m.root;
        let mut scopes = vec![root.join("overrides")];
        if let Some(profile) = &self.rc.m.machine.profile {
            scopes.push(root.join("machines").join(profile).join("overrides"));
        }
        scopes.push(self.dirs.config.join("overrides"));
        scopes
            .into_iter()
            .map(|s| s.join("packages").join(pkg).join(format!("{rel}.patch")))
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .collect()
    }

    /// The `[providers.agent-skill]` table of `pkg` as file entries, one set per agent. `Ok`
    /// with nothing when the table is absent, its `when` is false or no agent is installed.
    pub fn skill_files(
        &self,
        name: &str,
        pkg: &Package,
        ctx: &FilesCtx,
        when: &dyn Fn(&str) -> Result<bool, String>,
    ) -> Result<Vec<SkillFile>, Diagnostic> {
        let Some(ProviderConfig::AgentSkill(cfg)) = pkg.providers.get("agent-skill") else {
            return Ok(Vec::new());
        };
        if let Some(c) = &cfg.when
            && !when(c).map_err(|e| invalid(pkg, "providers.agent-skill.when", e))?
        {
            return Ok(Vec::new());
        }
        let targets = agent_targets(&self.rc.repo.manifest.provider);
        let agents = agents_for(pkg, cfg, &targets, &ctx.home)?;
        let src_rel = cfg.src.clone().unwrap_or_else(|| "skill".into());
        let src_dir = pkg.dir.join(&src_rel);
        let mut rels = Vec::new();
        walk(&src_dir, "", &mut rels);
        if !rels.iter().any(|r| r == "SKILL.md") {
            return Err(invalid(
                pkg,
                "providers.agent-skill.src",
                format!("`{}` has no SKILL.md", src_dir.display()),
            ));
        }
        let skill_name = cfg.name.clone().unwrap_or_else(|| name.to_string());
        let mut out = Vec::new();
        for (_, dir) in agents {
            for rel in &rels {
                let src = format!("{}/{rel}", src_rel.trim_end_matches('/'));
                let dst = format!("{}/{skill_name}/{rel}", dir.trim_end_matches('/'));
                let patches = self.skill_patches(name, rel);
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
                    frontmatter: is_skill_md.then(|| cfg.frontmatter.clone().into_iter().collect()),
                });
            }
        }
        Ok(out)
    }
}
