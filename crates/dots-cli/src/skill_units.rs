//! Skill units: the one place that decides what an agent skill from a followed source is, what
//! its item key and hash are, and whether it may be placed (`specs/skill-consent`).
//!
//! A **unit** is the thing a user accepts:
//!
//! * a skill: each `[[skills]]` entry and the `agent-skill` table of a followed package, also
//!   when it is declared only in a `[platform.*]` table (any platform) or sits behind a `when`
//!   that is false here. Item `<alias>:<package>/<skill>`;
//! * a followed `[[files]]` entry of any mode (also a service unit link) whose destination, on
//!   any platform, is inside, equal to or a parent of any known agent's skills directory.
//!   Item `<alias>:<package>/files:<dst as written>`.
//!
//! `<package>` is the package's name **in the source** (`Followed::name`), not its key here: a
//! `--as` rename moves a package to another key and changes nothing about the content, so it
//! must not ask again. `<alias>` is the direct `[[upstream]]` alias, also for items the source
//! itself follows from another upstream (they are followed, and gated, like the rest).
//!
//! # The hash
//!
//! `sha256` of a canonical JSON document (keys sorted, no whitespace):
//!
//! ```text
//! { "v": "dots-skill-v1", "kind": "skill" | "files",
//!   "declaration": <what the source says about the unit, see below>,
//!   "files":    [ { "path", "exec", "sha256" } ... ]  sorted by path,
//!   "missing":  [ path ... ]                          files units only,
//!   "redirect": [ { "path", "exec", "sha256" } ... ]  only when the user's overrides point
//!                                                     the unit at other content of the package,
//!   "context":  { "package", "definition", "sources" }  only when the unit renders (below) }
//! ```
//!
//! * The **declaration** is read from the source's own definition at the pin: its
//!   `package.toml` through the source's committed `overrides/` (the base `dots eject` builds),
//!   with every `[platform.*]` table as written. It is never read from the merged repo, where
//!   this machine's platform tables are already folded in and the user's overrides applied.
//!   For a skill it holds the `[[skills]]` entry (or `agent-skill` table) with its nested
//!   platform tables and each top-level platform table's part for that skill, and the custom
//!   agent directories the source's own `dots.toml` defines (they decide where it goes). For a
//!   files unit it holds every `[[files]]` entry of the package that writes to that
//!   destination, base and platform tables.
//! * The **files** are every file the unit would place, from every source directory any
//!   platform table names (so the hash is the same on every machine), read by the walker that
//!   places them (`agent_skill::walk_checked`, symlinks followed): path, executable bit and
//!   bytes. A files unit reads each `src` and `layer` of its entries (a directory with all it
//!   holds, a file with its `<name>.<platform>` siblings), all layers, also those behind
//!   conditions. A path starting with `//` is a file of the user's own repo and is not part
//!   of the hash.
//! * Nothing absolute, no home directory, no revision and nothing of the user's own overrides,
//!   patches, profile or machine settings goes in, with one exception: **redirect**. A local
//!   override can point a followed unit at other content of the same package (`src` of a
//!   skill, `src` or `layers` of a files entry). That content is not what was accepted, so it
//!   is hashed in: such an override needs an acceptance of its own, and a plain override
//!   (frontmatter, agents, patches, `when`) does not.
//! * A unit that the source does not declare, but an override adds to a followed package, has
//!   no source declaration: its own effective declaration is hashed, so it is held like any
//!   other until accepted.
//! * The executable bit is the one of the source's git tree (`100755`), not of the file
//!   system, so it is the same on Windows and on Unix. `upstream::unpack` records the
//!   executable paths and the symlinks of the tree in `<rev>.modes` beside the checkout (outside
//!   it, so the integrity hash of the checkout does not see it); a checkout without that file
//!   reads them from the local mirror and records them; when neither works the unit is
//!   unreadable and held.
//! * **Rendering.** A unit that renders can read more than its own files, so its hash also
//!   covers `context`: every file of the whole package directory (path, exec, bytes), the
//!   whole definition, and for each checkout the item comes from (both, for an item the source
//!   follows from another upstream) its `dots.toml` and the `settings` tables of every bundle,
//!   package and committed override. A unit renders when any file it reads holds `dots:` or
//!   `@dots(` (`dots_files::has_directives`, the renderer's own test; a file that is not UTF-8
//!   cannot be rendered), when an entry of any platform variant has a `template`, a `kind`, a
//!   non-empty `set`, or a variable in its destination, or when a files unit has an
//!   executable file. A plain skill has none of it and is not asked again for a change of
//!   settings or of a sibling file.
//!
//! # Every input that can reach a placed byte, file name or executable bit
//!
//! | input | reaches | controlled by | covered by |
//! |---|---|---|---|
//! | bytes of a layer, `src`, skill file (`render`, `copy`, `link`, `inject`, `terminfo`, `reverse`) | content | source | files |
//! | `<src>.<platform>` siblings, `layers = { dir, auto }` directories | content | source | files (every sibling, whole dir) |
//! | skill and file names, paths below `src` | file name | source | files, declaration |
//! | executable bit of a placed file | mode | source | tree modes (files) |
//! | `dst`, `name`, `agents`, `src`, `when`, `mode`, `format`, `comment`, `merge`, `priority` | name, content | source | declaration (all platform variants) |
//! | `[[files.set]]` paths, values, `when` | content | source | declaration; unit renders |
//! | frontmatter table of `[[skills]]`/`agent-skill` | content | source | declaration |
//! | custom agent directories (`dots.toml [provider.agent-skill.agents]`) | file name | source | declaration (`agents_table`) |
//! | `dots:include` target | content | source | context (whole package) |
//! | `@dots(setting.x)@`, `settings.<pkg>.x`: defaults, bundle settings, `dots.toml [settings]`, committed overrides, other packages' settings | content | source | context (every `settings` table of the source) |
//! | `@dots(path.x)@`, `{var}` in `dst`, `tag.x` declarations | content, file name | source `dots.toml` (`[paths]`, `[tags]`) | context (`dots_toml`) |
//! | `template = "jinja"` (settings, facts, tags, platform, hostname) | content | source (text), machine (values) | text: files; renders |
//! | `kind = "include"` stub (names the layers) | content | source | declaration; renders |
//! | fragments other packages add to the same `dst` | content | source | their own units (an entry that shares a destination is placed only when every unit there is) |
//! | `@dots(fact.x)@`, os, arch, hostname, user, tags set on the machine | content | machine | not covered |
//! | settings from the user's repo, profile, machine and `[paths]` of the user | content | user | not covered |
//! | user overrides, patches (`*.patch`), override layers `files/home/...` | content | user | not covered, except `src`/`layers` redirects into the package (`redirect`) |
//! | `//` paths (a file of the user's repo) | content | user | not covered; kept out of the hash |
//! | generated header (layer labels, settings used) | content | derived | not covered |
//! | provider variables (`{plugin_config}`) in `dst` | file name | provider | `dst` with a variable renders; destination judged in all variants |
//! | `[integrity]`, `poke`, `url`, `rev` | none | source | declaration |
//!
//! * Anything that cannot be read (a directory, a file, the definition, a path that leaves the
//!   package) makes the unit unreadable: it has no hash and is held, never skipped.
//!
//! # Whether a unit may be placed
//!
//! [`SkillUnit::reason`]: `skills = "deny"` on the source wins over everything
//! (`blocked-by-policy`); otherwise the lock's `[[skill]]` row for the item must carry this
//! hash (`not-accepted` without a row, `changed` with another hash).
//!
//! A unit that is held makes no claim in `SkillClaims` and places nothing; the rest of its
//! package installs. Own-repo packages and `--copy` copies carry no `followed` and are never
//! units.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use dots_core::{Block, Cell, Diagnostic, Dirs, Marker, Report, Row, Section, Style, Table};
use dots_files::{FilesCtx, expand_path, resolve_path_vars, sha256_hex};
use dots_lock::Lock;
use dots_model::{FileEntry, Layer, Layers, Package, PlatformString, Repo, merge_override};
use dots_resolve::Resolution;
use dots_review::Skills;
use serde_json::{Map, Value, json};

use crate::agent_skill::{SkillDecl, SkillForm, agent_targets, detected, expand, skill_decls};
use crate::app::Context;
use crate::context::RepoCtx;
use crate::files_phase::RepoFiles;

/// The version tag inside the hashed document. A later format bumps it, and a reader can still
/// verify an older one.
pub const HASH_VERSION: &str = "dots-skill-v1";

/// What a unit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    /// A `[[skills]]` entry or the `agent-skill` table.
    Skill,
    /// A followed `[[files]]` entry that reaches an agent's skills directory.
    Files,
}

impl UnitKind {
    pub fn word(self) -> &'static str {
        match self {
            UnitKind::Skill => "skill",
            UnitKind::Files => "files",
        }
    }
}

/// Why a unit is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// No acceptance in `dots.lock`, or the content could not be read.
    NotAccepted,
    /// An acceptance exists for other content.
    Changed,
    /// `skills = "deny"` on the source.
    BlockedByPolicy,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::NotAccepted => "not-accepted",
            Reason::Changed => "changed",
            Reason::BlockedByPolicy => "blocked-by-policy",
        }
    }

    /// Does it count as needing attention (`status`)? A denied skill is the user's own
    /// decision, the other two wait for one.
    pub fn needs_attention(self) -> bool {
        !matches!(self, Reason::BlockedByPolicy)
    }
}

/// One file of a unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitFile {
    /// Relative to the package directory, `/`-separated.
    pub path: String,
    pub exec: bool,
    pub sha256: String,
    pub bytes: usize,
    /// Line count; `None` for a file that is not text.
    pub lines: Option<usize>,
    /// The text, when asked for and the file is UTF-8.
    pub text: Option<String>,
    /// Does the text hold anything the renderer's preprocessor acts on (`dots:`, `@dots(`)?
    pub directives: bool,
}

/// An agent a skill goes to on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitAgent {
    pub agent: String,
    /// The skills directory as written (`~/.claude/skills`).
    pub dir: String,
    /// Is the agent there (its config directory exists)?
    pub detected: bool,
}

/// One thing the user accepts.
#[derive(Debug, Clone)]
pub struct SkillUnit {
    /// `<alias>:<package>/<skill>` or `<alias>:<package>/files:<dst as written>`.
    pub item: String,
    pub kind: UnitKind,
    pub alias: String,
    /// The package's key in this repo.
    pub package: String,
    /// The package's name in the source (what the item says).
    pub source_package: String,
    /// The skill's name, or the destination as written.
    pub name: String,
    /// The source revision this was computed at.
    pub rev: String,
    /// What the source declares (every platform table included), for the question.
    pub declaration: Value,
    /// Every file that would be placed (and the redirect, when an override adds one).
    pub files: Vec<UnitFile>,
    /// The hash, or why the unit could not be read completely (it is then held).
    pub sha256: Result<String, String>,
    /// The agents a skill goes to on this machine (a files unit: the ones it reaches).
    pub agents: Vec<UnitAgent>,
    /// Declared by the source; false for a unit that only an override of the user adds.
    pub declared: bool,
    pub policy: Skills,
    /// Does it render (directives, settings, templates)? Its hash then covers more of the
    /// package than its own files, and the question says so.
    pub renders: bool,
}

impl SkillUnit {
    /// The hash, when readable.
    pub fn hash(&self) -> Option<&str> {
        self.sha256.as_deref().ok()
    }

    /// `None`: it may be placed. Otherwise why not.
    pub fn reason(&self, lock: &Lock) -> Option<Reason> {
        if self.policy == Skills::Deny {
            return Some(Reason::BlockedByPolicy);
        }
        // Content that could not be read completely cannot match anything: held.
        let Some(hash) = self.hash() else {
            return Some(Reason::NotAccepted);
        };
        match lock.skill_for(&self.item) {
            None => Some(Reason::NotAccepted),
            Some(row) if row.sha256 == hash => None,
            Some(_) => Some(Reason::Changed),
        }
    }

    /// The held entry for `reason`.
    pub fn held(&self, reason: Reason, lock: &Lock) -> Held {
        let accepted = lock.skill_for(&self.item).map(|r| r.sha256.clone());
        Held {
            item: self.item.clone(),
            kind: self.kind,
            alias: self.alias.clone(),
            package: self.package.clone(),
            name: self.name.clone(),
            reason,
            detail: self.sha256.clone().err(),
            sha256: self.hash().map(str::to_string),
            accepted,
            rev: self.rev.clone(),
        }
    }

    /// Placed or held, for a lock.
    pub fn verdict(&self, lock: &Lock) -> Result<(), Box<Held>> {
        match self.reason(lock) {
            None => Ok(()),
            Some(r) => Err(Box::new(self.held(r, lock))),
        }
    }
}

/// `item` written so that a POSIX shell reads it back as one word: left alone when it holds
/// only characters that need no quoting, else in single quotes (`~`, `{`, spaces, `$`).
pub fn shell_word(item: &str) -> String {
    let plain = !item.is_empty()
        && item
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        item.to_string()
    } else {
        format!("'{}'", item.replace('\'', "'\\''"))
    }
}

/// `dots skill accept <item>`, ready to paste into a shell.
pub fn accept_command(item: &str) -> String {
    if item.chars().any(char::is_control) {
        return "dots skill accept".to_string();
    }
    format!("dots skill accept {}", shell_word(item))
}

/// A unit that is not placed, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub item: String,
    pub kind: UnitKind,
    pub alias: String,
    pub package: String,
    pub name: String,
    pub reason: Reason,
    /// Set when the content could not be read: what went wrong.
    pub detail: Option<String>,
    /// The hash of the content that is held back (the one `dots skill accept` records).
    pub sha256: Option<String>,
    /// The hash that was accepted, for `changed`.
    pub accepted: Option<String>,
    pub rev: String,
}

impl Held {
    /// The command that accepts it, as a shell reads it. An item with a control character in it
    /// (a source can write one into a file name) cannot be typed: the command then names no
    /// item and shows every held skill, escaped.
    pub fn command(&self) -> String {
        accept_command(&self.item)
    }

    /// A line for people, without the item.
    pub fn why(&self) -> String {
        match self.reason {
            Reason::NotAccepted => match &self.detail {
                Some(d) => format!("not accepted: its content could not be read ({d})"),
                None => "not accepted yet".to_string(),
            },
            Reason::Changed => "its content changed since you accepted it".to_string(),
            Reason::BlockedByPolicy => {
                format!("`skills = \"deny\"` on the source `{}`", self.alias)
            }
        }
    }

    /// The `--json` object (additive: `plan`, `apply`, `status` and `why` share it).
    pub fn to_json(&self) -> Value {
        json!({
            "item": self.item,
            "kind": self.kind.word(),
            "source": self.alias,
            "package": self.package,
            "name": self.name,
            "reason": self.reason.word(),
            "detail": self.detail,
            "sha256": self.sha256,
            "accepted_sha256": self.accepted,
            "accept": self.command(),
        })
    }
}

// ---------------------------------------------------------------------------------- locations

/// The skills directories of every known agent, for the "does this destination reach one"
/// question (D6): the built-in agents, the ones `dots.toml` adds (also the ones a followed
/// source's `dots.toml` adds: they are in the merged manifest), and `$CLAUDE_CONFIG_DIR/skills`.
pub struct AgentDirs {
    /// `(agent id, skills directory as written, the directory in its comparable forms)`.
    dirs: Vec<(String, String, Vec<Vec<String>>)>,
    /// The config directory of each agent (the parent of its skills directory), in the same
    /// forms.
    config: Vec<Vec<Vec<String>>>,
    home: PathBuf,
    /// Case does not matter on macOS and Windows.
    fold: bool,
}

/// What a destination reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// The agents whose skills directory it is inside, equal to or a parent of.
    pub agents: Vec<String>,
    /// It could not be expanded (an unknown variable): not decided, so counted as reaching.
    pub undecided: bool,
}

impl Reach {
    pub fn hit(&self) -> bool {
        self.undecided || !self.agents.is_empty()
    }
}

impl AgentDirs {
    /// `claude_config_dir` is `$CLAUDE_CONFIG_DIR`.
    pub fn new(repo: &Repo, home: &Path, os: &str, claude_config_dir: Option<&str>) -> AgentDirs {
        AgentDirs::from_providers(&[&repo.manifest.provider], home, os, claude_config_dir)
    }

    /// The agents of several `[provider]` tables at once (the user's `dots.toml` and a
    /// source's): an agent either of them adds or moves counts.
    pub fn from_providers(
        providers: &[&BTreeMap<String, Value>],
        home: &Path,
        os: &str,
        claude_config_dir: Option<&str>,
    ) -> AgentDirs {
        let mut written: BTreeSet<(String, String)> = BTreeSet::new();
        for p in providers {
            written.extend(agent_targets(p));
        }
        let mut written: Vec<(String, String)> = written.into_iter().collect();
        if let Some(c) = claude_config_dir.filter(|c| !c.is_empty()) {
            written.push((
                "claude ($CLAUDE_CONFIG_DIR)".into(),
                format!("{}/skills", c.trim_end_matches('/')),
            ));
        }
        let fold = matches!(os, "macos" | "windows");
        let dirs: Vec<(String, String, Vec<Vec<String>>)> = written
            .into_iter()
            .map(|(id, dir)| {
                let variants = forms_of(&expand(&dir.replace('\\', "/"), home), home, fold);
                (id, dir, variants)
            })
            .collect();
        let config = dirs
            .iter()
            .map(|(_, _, forms)| {
                forms
                    .iter()
                    .map(|f| f[..f.len().saturating_sub(1)].to_vec())
                    .collect()
            })
            .collect();
        AgentDirs {
            dirs,
            config,
            home: home.to_path_buf(),
            fold,
        }
    }

    /// With `$CLAUDE_CONFIG_DIR` read from the environment.
    pub fn from_env(repo: &Repo, home: &Path, os: &str) -> AgentDirs {
        let env = std::env::var("CLAUDE_CONFIG_DIR").ok();
        AgentDirs::new(repo, home, os, env.as_deref())
    }

    /// Does `dst` (as written, any platform) reach a skills directory? `variants` are the
    /// contexts to expand it in (see [`variants`]); it counts as reaching when it cannot be
    /// expanded in one of them.
    pub fn reach(&self, dst: &str, variants: &[FilesCtx]) -> Reach {
        let mut out = Reach::default();
        let raw = dst.replace('\\', "/");
        for ctx in variants {
            match expand_path(&raw, ctx) {
                Err(_) => out.undecided = true,
                Ok(p) => {
                    for form in forms_of(&p, &self.home, self.fold) {
                        for (agent, _, dirs) in &self.dirs {
                            if dirs.iter().any(|d| related(&form, d)) && !out.agents.contains(agent)
                            {
                                out.agents.push(agent.clone());
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

impl AgentDirs {
    /// Is `dst` (as written, any platform) inside an agent's config directory (`~/.claude`,
    /// `~/.codex`, ...) without being a skill's place? Those are the files that tell an agent
    /// what to do: `CLAUDE.md`, settings, hooks, commands and custom agents. A destination that
    /// reaches a skills directory is a unit and is not counted here. One that cannot be expanded
    /// is not decided: it is counted as a skill (`reach`), not here.
    pub fn in_config(&self, dst: &str, variants: &[FilesCtx]) -> bool {
        if self.reach(dst, variants).hit() {
            return false;
        }
        let raw = dst.replace('\\', "/");
        variants.iter().any(|ctx| {
            expand_path(&raw, ctx).is_ok_and(|p| {
                forms_of(&p, &self.home, self.fold).iter().any(|form| {
                    self.config
                        .iter()
                        .flatten()
                        .any(|c| !c.is_empty() && form.len() >= c.len() && form[..c.len()] == c[..])
                })
            })
        })
    }
}

/// What the code review asks about a source: which of its files go to an agent's config
/// directory (`dots_review::AgentFiles`).
pub struct ReviewAgents {
    dirs: AgentDirs,
    variants: Vec<FilesCtx>,
}

impl ReviewAgents {
    /// `providers` are the `[provider]` tables of the user's `dots.toml` and of the source.
    /// `repo` is the source's raw repo: its `[paths]` say what a `dst` can mean on each platform.
    pub fn new(
        repo: &Repo,
        providers: &[&BTreeMap<String, Value>],
        home: &Path,
        os: &str,
    ) -> ReviewAgents {
        let env = std::env::var("CLAUDE_CONFIG_DIR").ok();
        let ctx = FilesCtx::new(home, home, home, "", "");
        ReviewAgents {
            dirs: AgentDirs::from_providers(providers, home, os, env.as_deref()),
            variants: variants(repo, &ctx),
        }
    }
}

impl dots_review::AgentFiles for ReviewAgents {
    fn in_agent_config(&self, entry: &FileEntry) -> bool {
        entry_dsts(entry)
            .iter()
            .any(|d| self.dirs.in_config(d, &self.variants))
    }
}

/// `a` is a prefix of `b` or the other way round: one is inside, equal to or a parent of the
/// other.
fn related(a: &[String], b: &[String]) -> bool {
    let n = a.len().min(b.len());
    a[..n] == b[..n]
}

/// The comparable forms of a path: lexically normalised (`..`, `.`, `//`, `\`), and the same
/// resolved through the symlinks that exist on this machine (the deepest existing ancestor is
/// canonicalised, the rest kept). A destination under a symlinked parent that leads to a skills
/// directory, or a skills directory that is itself a symlink, is found by the second form.
fn forms_of(p: &Path, home: &Path, fold: bool) -> Vec<Vec<String>> {
    let abs = if p.has_root() || p.to_string_lossy().starts_with('/') {
        p.to_path_buf()
    } else {
        home.join(p)
    };
    let mut out = vec![components(&abs, fold)];
    if let Some(phys) = physical(&abs) {
        let c = components(&phys, fold);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Lexical normalisation: no `.`, no empty parts, `..` removes the part before it (never above
/// the root). Windows separators count as separators.
fn components(p: &Path, fold: bool) -> Vec<String> {
    let text = p.to_string_lossy().replace('\\', "/");
    let mut out: Vec<String> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(if fold {
                part.to_lowercase()
            } else {
                part.to_string()
            }),
        }
    }
    out
}

/// `p` with the symlinks of its longest existing prefix resolved (`..` after a symlink then
/// follows the link, as the operating system does).
fn physical(p: &Path) -> Option<PathBuf> {
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(mut c) = std::fs::canonicalize(&cur) {
            for r in rest.iter().rev() {
                c.push(r);
            }
            return Some(c);
        }
        let last = cur.components().next_back()?;
        match last {
            Component::Normal(n) => rest.push(n.to_os_string()),
            Component::ParentDir => rest.push("..".into()),
            Component::CurDir => {}
            _ => return None,
        }
        cur = cur.parent()?.to_path_buf();
    }
}

/// The contexts a destination is expanded in: this machine's, and every other platform's
/// built-in directories and `[paths]` variables, so a `dst` written for another platform is
/// judged by what it would be there.
pub fn variants(repo: &Repo, ctx: &FilesCtx) -> Vec<FilesCtx> {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    keys.insert("default".into());
    for v in repo.manifest.paths.values() {
        if let PlatformString::PerPlatform(m) = v {
            keys.extend(m.keys().cloned());
        }
    }
    let mut out = Vec::new();
    for os in ["macos", "linux", "windows"] {
        let mut sets: Vec<BTreeMap<String, String>> = vec![ctx.vars.clone()];
        for k in &keys {
            let mut vars = resolve_path_vars(&repo.manifest.paths, std::slice::from_ref(k));
            for (n, v) in &ctx.vars {
                vars.entry(n.clone()).or_insert_with(|| v.clone());
            }
            sets.push(vars);
        }
        for vars in sets {
            let mut c = FilesCtx::new(&ctx.home, &ctx.state, &ctx.root, "", "");
            c.os = os.to_string();
            c.vars = vars;
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------------- canonical

/// The canonical text of a JSON value: object keys sorted, no whitespace.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write_canonical(v, &mut out);
    out
}

fn write_canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                write_canonical(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The hash of a unit: its canonical document.
pub fn hash_document(doc: &Value) -> String {
    sha256_hex(canonical(doc).as_bytes())
}

// ---------------------------------------------------------------------------------- reading

/// The executable bits of a commit's tree, which are the same on every OS: the file system of
/// a checkout may have none (Windows) or others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Modes {
    /// Paths (relative to the checkout) with mode `100755`.
    exec: BTreeSet<String>,
    /// Symlinks of the tree (mode `120000`) and their targets, as written.
    links: BTreeMap<String, String>,
}

impl Modes {
    fn from_tree(
        entries: &[dots_source::Entry],
        target_of: &dyn Fn(&str) -> Option<String>,
    ) -> Modes {
        let mut m = Modes::default();
        for e in entries {
            match e.mode.as_str() {
                "100755" => {
                    m.exec.insert(e.path.clone());
                }
                "120000" => {
                    if let Some(t) = target_of(&e.path) {
                        m.links.insert(e.path.clone(), t);
                    }
                }
                _ => {}
            }
        }
        m
    }

    fn to_json(&self) -> Value {
        json!({"v": 1, "exec": self.exec, "links": self.links})
    }

    fn from_json(v: &Value) -> Option<Modes> {
        let exec = v
            .get("exec")?
            .as_array()?
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect::<Option<BTreeSet<_>>>()?;
        let links = v
            .get("links")?
            .as_object()?
            .iter()
            .map(|(k, x)| x.as_str().map(|t| (k.clone(), t.to_string())))
            .collect::<Option<BTreeMap<_, _>>>()?;
        Some(Modes { exec, links })
    }

    /// Is the file at `path` (relative to the checkout) executable in the tree? A path through
    /// symlinks of the tree is looked up where they lead.
    pub fn is_exec(&self, path: &str) -> bool {
        let mut cur = path.to_string();
        for _ in 0..16 {
            let parts: Vec<String> = cur.split('/').map(str::to_string).collect();
            let hit = (1..=parts.len()).find_map(|i| {
                self.links
                    .get(&parts[..i].join("/"))
                    .map(|t| (i, t.clone()))
            });
            let Some((i, target)) = hit else { break };
            let parent = parts[..i - 1].join("/");
            let joined = if parent.is_empty() {
                target
            } else {
                format!("{parent}/{target}")
            };
            let Some(mut next) = inside(&joined) else {
                return false;
            };
            for rest in &parts[i..] {
                next = if next.is_empty() {
                    rest.clone()
                } else {
                    format!("{next}/{rest}")
                };
            }
            cur = next;
        }
        self.exec.contains(&cur)
    }
}

/// Where the modes of the checkout `root` are kept: beside it, not inside, so the integrity
/// check that hashes the checkout does not see them.
fn modes_file(root: &Path) -> PathBuf {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    root.with_file_name(format!("{name}.modes"))
}

fn write_modes_file(root: &Path, m: &Modes) {
    let file = modes_file(root);
    let tmp = file.with_extension(format!("tmp-{}", std::process::id()));
    if std::fs::write(&tmp, canonical(&m.to_json())).is_ok()
        && std::fs::rename(&tmp, &file).is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The modes of `r`'s tree, links read from the mirror.
fn tree_modes(store: &dots_source::Store, r: &dots_source::Resolved) -> Option<Modes> {
    let entries = store.list_tree(r).ok()?;
    let all_read = std::cell::Cell::new(true);
    let m = Modes::from_tree(&entries, &|path| {
        let t = store
            .read_file(r, &r.commit, path)
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        all_read.set(all_read.get() && t.is_some());
        t
    });
    all_read.get().then_some(m)
}

/// Record the modes of the tree just unpacked into `dest` (see `upstream::unpack`).
pub fn record_modes(store: &dots_source::Store, r: &dots_source::Resolved, dest: &Path) {
    if let Some(m) = tree_modes(store, r) {
        write_modes_file(dest, &m);
    }
}

/// The modes of a checkout: the file recorded when it was unpacked, else read from the mirror
/// (the commit is there: it was fetched to unpack) and recorded. Unknown is an error, so the
/// unit is held.
fn load_modes(dirs: &Dirs, root: &Path, origin: Option<(&str, &str)>) -> Result<Modes, String> {
    if let Some(m) = std::fs::read_to_string(modes_file(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| Modes::from_json(&v))
    {
        return Ok(m);
    }
    let unknown = |why: String| {
        format!(
            "the executable bits of {} are not recorded and cannot be read from the source ({why})",
            root.display()
        )
    };
    let (url, rev) = origin.ok_or_else(|| unknown("it has no known source".into()))?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| dirs.home.clone());
    let base = dots_source::Base {
        home: &dirs.home,
        cwd: &cwd,
    };
    let source = dots_source::Source::parse(url, &base).map_err(|d| unknown(d.message))?;
    let git = dots_source::Git::find().map_err(|d| unknown(d.message))?;
    let store = dots_source::Store::new(git, dirs.remotes(), true);
    let resolved = store
        .resolve(&source, Some(rev))
        .map_err(|d| unknown(d.message))?;
    if resolved.commit != rev {
        return Err(unknown(format!("it resolves to {}", resolved.commit)));
    }
    let m =
        tree_modes(&store, &resolved).ok_or_else(|| unknown("its tree is unreadable".into()))?;
    write_modes_file(root, &m);
    Ok(m)
}

/// Reads the files of one package directory the way a unit hashes them.
struct Reader<'a> {
    pkg_dir: &'a Path,
    /// The package's path in the checkout (`packages/app`).
    prefix: String,
    /// Executable bits from the tree, or why they are unknown.
    modes: Result<Modes, String>,
    text: bool,
}

impl Reader<'_> {
    fn exec(&self, rel: &str) -> Result<bool, String> {
        let m = self.modes.as_ref().map_err(Clone::clone)?;
        let full = if self.prefix.is_empty() {
            rel.to_string()
        } else {
            format!("{}/{rel}", self.prefix)
        };
        Ok(m.is_exec(&full))
    }

    fn file(&self, rel: &str) -> Result<UnitFile, String> {
        let path = self.pkg_dir.join(rel);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let utf8 = std::str::from_utf8(&bytes).ok();
        Ok(UnitFile {
            path: rel.to_string(),
            exec: self.exec(rel)?,
            sha256: sha256_hex(&bytes),
            bytes: bytes.len(),
            lines: utf8.map(|s| s.lines().count()),
            text: if self.text {
                utf8.map(str::to_string)
            } else {
                None
            },
            // A file that is not text cannot be rendered (the renderer reads text).
            directives: utf8.is_some_and(dots_files::has_directives),
        })
    }
}

/// Lexically normalise a package-relative path; `None` when it leaves the package.
fn inside(rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let text = rel.replace('\\', "/");
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// The files of a skill source directory, through the placing walker.
fn read_skill_dir(
    rd: &Reader<'_>,
    src: &str,
    out: &mut BTreeMap<String, UnitFile>,
) -> Result<(), String> {
    let rel = inside(src).ok_or_else(|| format!("`{src}` leaves the package directory"))?;
    let dir = rd.pkg_dir.join(&rel);
    if !dir.exists() {
        // Nothing to place (a skill without a SKILL.md is its own error); the declaration
        // still says what was expected.
        return Ok(());
    }
    let mut rels = Vec::new();
    let mut problem = None;
    crate::agent_skill::walk_checked(&dir, "", &mut rels, &mut problem);
    if let Some(p) = problem {
        return Err(p);
    }
    for r in rels {
        let path = if rel.is_empty() {
            r
        } else {
            format!("{rel}/{r}")
        };
        out.insert(path.clone(), rd.file(&path)?);
    }
    Ok(())
}

/// The files a `[[files]]` source path stands for: the file (or every file of the directory)
/// and its `<name>.<platform>` siblings. A missing path is recorded, not an error: nothing
/// would be placed from it, and it appearing later is a change.
fn read_files_src(
    rd: &Reader<'_>,
    src: &str,
    out: &mut BTreeMap<String, UnitFile>,
    missing: &mut BTreeSet<String>,
) -> Result<(), String> {
    if src.starts_with("//") {
        // The user's own repo, not the source's.
        return Ok(());
    }
    let rel = inside(src).ok_or_else(|| format!("`{src}` leaves the package directory"))?;
    let path = rd.pkg_dir.join(&rel);
    match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            missing.insert(rel.clone());
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(m) if m.is_dir() => read_skill_dir(rd, &rel, out)?,
        Ok(_) => {
            out.insert(rel.clone(), rd.file(&rel)?);
        }
    }
    // `<src>.<platform>` siblings (render entries pick them by platform).
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        let prefix = format!("{}.", name.to_string_lossy());
        if let Ok(dir_iter) = std::fs::read_dir(parent) {
            for e in dir_iter {
                let e = e.map_err(|e| format!("{}: {e}", parent.display()))?;
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with(&prefix) && e.path().is_file() {
                    let dir_rel = std::path::Path::new(&rel)
                        .parent()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    let sib = if dir_rel.is_empty() {
                        n
                    } else {
                        format!("{dir_rel}/{n}")
                    };
                    out.insert(sib.clone(), rd.file(&sib)?);
                }
            }
        }
    }
    Ok(())
}

fn parse_toml(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml_edit::de::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------------- definition

/// The source's own definition of a followed package.
struct Definition {
    value: Value,
    /// The checkouts it was read from: the source's, and for an item the source follows from
    /// another upstream, that upstream's.
    roots: Vec<Root>,
    /// What the source's own `dots.toml` files say about agent directories (they decide where
    /// its skills go), as written; `Null` when they say nothing.
    agents_table: Value,
}

/// A checkout, and the source and rev it was unpacked from when that is known.
struct Root {
    label: &'static str,
    path: PathBuf,
    origin: Option<(String, String)>,
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// The checkout root of a package: its directory minus its repo-relative path.
fn checkout_root(pkg: &Package) -> Option<PathBuf> {
    let mut root = pkg.dir.clone();
    for _ in Path::new(&pkg.rel).components() {
        root = root.parent()?.to_path_buf();
    }
    Some(root)
}

fn agents_of_manifest(root: &Path) -> Result<Option<Value>, String> {
    let file = root.join("dots.toml");
    if !file.is_file() {
        return Ok(None);
    }
    let v = parse_toml(&file)?;
    Ok(v.pointer("/provider/agent-skill/agents").cloned())
}

/// The url of the `[[upstream]]` `alias` in the dots.toml of the checkout `root`.
fn nested_url(dirs: &Dirs, root: &Path, alias: &str) -> Option<String> {
    let v = parse_toml(&root.join("dots.toml")).ok()?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| dirs.home.clone());
    let base = dots_source::Base {
        home: &dirs.home,
        cwd: &cwd,
    };
    v.get("upstream")?
        .as_array()?
        .iter()
        .filter_map(|e| serde_json::from_value::<dots_model::Upstream>(e.clone()).ok())
        .find(|u| crate::upstream::alias_of(u, &base) == alias)
        .map(|u| u.url)
}

/// `package.toml` at the pin, through the committed overrides of the source: of the checkout
/// the package lives in (for an item the source follows from another upstream) and of the
/// direct source, the same layers `dots eject` builds its base from. Platform tables stay as
/// written.
fn read_definition(dirs: &Dirs, pkg: &Package) -> Result<Definition, String> {
    let f = pkg
        .followed
        .as_ref()
        .ok_or_else(|| "not a followed package".to_string())?;
    let direct = dirs.upstream(&f.alias, &f.rev);
    let raw = parse_toml(&pkg.dir.join("package.toml"))?;
    let mut value = merge_override(false, &Value::Object(Map::new()), &raw);
    let mut agents = Map::new();
    let mut roots = vec![Root {
        label: "source",
        path: direct.clone(),
        origin: Some((f.url.clone(), f.rev.clone())),
    }];
    let apply_override = |root: &Path, name: &str, value: &mut Value| -> Result<(), String> {
        let file = root
            .join("overrides/packages")
            .join(name)
            .join("override.toml");
        if file.is_file() {
            *value = merge_override(false, value, &parse_toml(&file)?);
        }
        Ok(())
    };
    if pkg.dir.starts_with(&direct) || same_dir(&checkout_root(pkg).unwrap_or_default(), &direct) {
        if let Some(a) = agents_of_manifest(&direct)? {
            agents.insert("source".into(), a);
        }
    } else {
        // An item the source follows from another upstream: its package file lives in that
        // upstream's checkout. Only one level is understood (the chained checkout must be
        // pinned by the direct source's own lock); anything deeper is unreadable, so held.
        let chained = checkout_root(pkg).ok_or("the package is not in a checkout")?;
        let nested = Lock::load(&direct.join(dots_lock::FILE)).map_err(|d| d.message)?;
        let pinned = nested
            .upstream
            .iter()
            .find(|r| same_dir(&dirs.upstream(&r.alias, &r.rev), &chained));
        if let Some(row) = pinned {
            roots.push(Root {
                label: "chained",
                path: chained.clone(),
                origin: nested_url(dirs, &direct, &row.alias).map(|u| (u, row.rev.clone())),
            });
        } else {
            return Err(format!(
                "`{}` comes through more than one upstream, which dots cannot read yet",
                f.name
            ));
        }
        let own = raw
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                Path::new(&pkg.rel)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| f.name.clone());
        apply_override(&chained, &own, &mut value)?;
        if let Some(a) = agents_of_manifest(&chained)? {
            agents.insert("chained".into(), a);
        }
        if let Some(a) = agents_of_manifest(&direct)? {
            agents.insert("source".into(), a);
        }
    }
    apply_override(&direct, &f.name, &mut value)?;
    Ok(Definition {
        value,
        roots,
        agents_table: if agents.is_empty() {
            Value::Null
        } else {
            Value::Object(agents)
        },
    })
}

// ---------------------------------------------------------------------------------- discovery

/// Items of a list value as it can be written in a package or a platform table: an array of
/// entries, or a table keyed by name (`[skills.<name>]`) with the `add`/`remove`/`prepend`
/// edits. `key` is the entry key (`name`, `dst`).
fn list_items(v: &Value, key: &str) -> Vec<Value> {
    match v {
        Value::Array(a) => a.iter().filter(|x| x.is_object()).cloned().collect(),
        Value::Object(m) => {
            let mut out = Vec::new();
            for (k, x) in m {
                match k.as_str() {
                    "add" | "prepend" => out.extend(list_items(x, key)),
                    "remove" => {}
                    _ => {
                        let mut e = x.as_object().cloned().unwrap_or_default();
                        e.entry(key.to_string())
                            .or_insert_with(|| Value::String(k.clone()));
                        out.push(Value::Object(e));
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The `platform` tables of a definition, by platform key.
fn platforms(def: &Value) -> Vec<(String, &Value)> {
    def.get("platform")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v)).collect())
        .unwrap_or_default()
}

/// A skill the source declares.
struct SourceSkill {
    form: SkillForm,
    name: String,
    declaration: Value,
    /// Every source directory any table names, normalised.
    srcs: BTreeSet<String>,
}

/// `src` strings anywhere in `v` (nested platform tables included).
fn srcs_in(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match (k.as_str(), x) {
                    ("src", Value::String(s)) => {
                        out.insert(s.clone());
                    }
                    _ => srcs_in(x, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| srcs_in(x, out)),
        _ => {}
    }
}

/// A source path in one spelling. `//` (a file of the user's repo) is kept as written.
fn norm_src(s: &str) -> String {
    if s.starts_with("//") {
        return s.to_string();
    }
    inside(s).unwrap_or_else(|| s.to_string())
}

/// A skill's entries: where the package writes it, and each platform table's part.
type ByName = (Vec<Value>, BTreeMap<String, Vec<Value>>);

fn source_skills(def: &Value, upstream_name: &str, agents_table: &Value) -> Vec<SourceSkill> {
    let mut out = Vec::new();
    // `[[skills]]`: by name, the base entries and each platform table's part.
    let mut by_name: BTreeMap<String, ByName> = BTreeMap::new();
    if let Some(list) = def.get("skills") {
        for e in list_items(list, "name") {
            if let Some(n) = e.get("name").and_then(Value::as_str) {
                by_name.entry(n.to_string()).or_default().0.push(e.clone());
            }
        }
    }
    for (plat, tbl) in platforms(def) {
        if let Some(list) = tbl.get("skills") {
            for e in list_items(list, "name") {
                if let Some(n) = e.get("name").and_then(Value::as_str) {
                    by_name
                        .entry(n.to_string())
                        .or_default()
                        .1
                        .entry(plat.clone())
                        .or_default()
                        .push(e.clone());
                }
            }
        }
    }
    for (name, (base, plat)) in by_name {
        let mut srcs = BTreeSet::new();
        for e in base.iter().chain(plat.values().flatten()) {
            srcs_in(e, &mut srcs);
        }
        let base_src = base.iter().any(|e| e.get("src").is_some());
        let mut srcs: BTreeSet<String> = srcs.iter().map(|s| norm_src(s)).collect();
        if !base_src {
            srcs.insert(norm_src(&format!("skills/{name}")));
        }
        out.push(SourceSkill {
            form: SkillForm::Section,
            declaration: json!({
                "form": "skills",
                "name": name,
                "entry": base,
                "platform": plat,
                "agents_table": agents_table,
            }),
            name,
            srcs,
        });
    }
    // `[providers.agent-skill]`.
    let base = def.pointer("/providers/agent-skill").cloned();
    let mut plat: BTreeMap<String, Value> = BTreeMap::new();
    for (p, tbl) in platforms(def) {
        if let Some(v) = tbl.pointer("/providers/agent-skill") {
            plat.insert(p, v.clone());
        }
    }
    if base.is_some() || !plat.is_empty() {
        let name = base
            .iter()
            .chain(plat.values())
            .find_map(|v| v.get("name").and_then(Value::as_str))
            .unwrap_or(upstream_name)
            .to_string();
        let mut srcs = BTreeSet::new();
        for v in base.iter().chain(plat.values()) {
            srcs_in(v, &mut srcs);
        }
        let base_src = base.as_ref().is_some_and(|b| b.get("src").is_some());
        let mut srcs: BTreeSet<String> = srcs.iter().map(|s| norm_src(s)).collect();
        if !base_src {
            srcs.insert("skill".into());
        }
        out.push(SourceSkill {
            form: SkillForm::AgentSkill,
            declaration: json!({
                "form": "agent-skill",
                "name": name,
                "entry": base,
                "platform": plat,
                "agents_table": agents_table,
            }),
            name,
            srcs,
        });
    }
    out
}

/// Every string a `dst` can be written as, in an entry and its nested platform tables.
fn dsts_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "dst" {
                    match x {
                        Value::String(s) => out.push(s.clone()),
                        Value::Object(per) => {
                            out.extend(per.values().filter_map(Value::as_str).map(str::to_string))
                        }
                        _ => {}
                    }
                } else if k != "set" && k != "merge" {
                    dsts_in(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| dsts_in(x, out)),
        _ => {}
    }
}

/// The `src` and `layers` paths an entry (and its nested platform tables) reads.
fn entry_srcs_json(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match (k.as_str(), x) {
                    ("src", Value::String(s)) => {
                        out.insert(s.clone());
                    }
                    ("layers", Value::Array(l)) => {
                        for it in l {
                            match it {
                                Value::String(s) => {
                                    out.insert(s.clone());
                                }
                                Value::Object(o) => {
                                    for key in ["src", "dir"] {
                                        if let Some(Value::String(s)) = o.get(key) {
                                            out.insert(s.clone());
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    ("layers", Value::Object(o)) => {
                        if let Some(Value::String(s)) = o.get("dir") {
                            out.insert(s.clone());
                        }
                    }
                    ("platform", x) => entry_srcs_json(x, out),
                    _ => {}
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| entry_srcs_json(x, out)),
        _ => {}
    }
}

/// The paths an effective entry reads.
fn entry_srcs(e: &FileEntry) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    out.extend(e.src.clone());
    match &e.layers {
        Some(Layers::List(l)) => {
            for x in l {
                match x {
                    Layer::Path(p) => out.insert(p.clone()),
                    Layer::Conditional { src, .. } => out.insert(src.clone()),
                };
            }
        }
        Some(Layers::Auto { dir, .. }) => {
            out.insert(dir.clone());
        }
        None => {}
    }
    for v in e.platform.values() {
        entry_srcs_json(v, &mut out);
    }
    out
}

/// Every destination an effective entry can be written to, on any platform.
fn entry_dsts(e: &FileEntry) -> Vec<String> {
    let mut out = Vec::new();
    match &e.dst {
        Some(PlatformString::Plain(s)) => out.push(s.clone()),
        Some(PlatformString::PerPlatform(m)) => out.extend(m.values().cloned()),
        None => {}
    }
    for v in e.platform.values() {
        dsts_in(v, &mut out);
    }
    out
}

/// A `[[files]]` entry of the source that reaches a skills directory, with where it is written.
struct SourceEntry {
    at: String,
    entry: Value,
}

/// A files unit of the source: one destination, every entry that writes to it.
struct SourceFiles {
    key: String,
    /// Every destination string of its entries that reaches a skills directory.
    hits: BTreeSet<String>,
    entries: Vec<SourceEntry>,
    srcs: BTreeSet<String>,
}

fn source_files(def: &Value, reach: &dyn Fn(&str) -> Reach) -> Vec<SourceFiles> {
    let mut places: Vec<(String, &Value)> = vec![("files".to_string(), def)];
    for (p, tbl) in platforms(def) {
        places.push((format!("platform.{p}.files"), tbl));
    }
    let mut groups: BTreeMap<String, SourceFiles> = BTreeMap::new();
    for (at, holder) in places {
        let Some(list) = holder.get("files") else {
            continue;
        };
        for e in list_items(list, "dst") {
            let mut dsts = Vec::new();
            dsts_in(&e, &mut dsts);
            let hits: Vec<String> = dsts.iter().filter(|d| reach(d).hit()).cloned().collect();
            let Some(key) = hits.first().cloned() else {
                continue;
            };
            let mut srcs = BTreeSet::new();
            entry_srcs_json(&e, &mut srcs);
            let g = groups.entry(key.clone()).or_insert_with(|| SourceFiles {
                key,
                hits: BTreeSet::new(),
                entries: Vec::new(),
                srcs: BTreeSet::new(),
            });
            g.hits.extend(hits);
            g.srcs.extend(srcs.iter().map(|s| norm_src(s)));
            g.entries.push(SourceEntry {
                at: at.clone(),
                entry: e,
            });
        }
    }
    groups.into_values().collect()
}

// ---------------------------------------------------------------------------------- building

/// Everything needed to find the units of a repo.
pub struct Env<'a> {
    pub dirs: &'a Dirs,
    pub rc: &'a RepoCtx,
    /// Without it a service's `unit` link is not looked at.
    pub resolution: Option<&'a Resolution>,
}

/// The `skills` policy of a followed source. A value that cannot be read denies: it is
/// reported when the repo loads.
pub fn policy_of(repo: &Repo, alias: &str) -> Skills {
    repo.follows
        .upstreams
        .iter()
        .find(|u| u.alias == alias)
        .map(|u| Skills::parse(u.skills.as_deref(), alias).unwrap_or(Skills::Deny))
        .unwrap_or_default()
}

/// A unit before its content is read.
struct Draft {
    unit: SkillUnit,
    form: Option<SkillForm>,
    /// The source directories (or paths) the source's declaration names.
    covered: BTreeSet<String>,
    /// Paths this machine's declarations read that the source did not name.
    extra: BTreeSet<String>,
    /// A files unit's source entries.
    entries: Vec<Value>,
    /// A files unit's destinations that reach a skills directory.
    hits: BTreeSet<String>,
    /// Does an entry carry a template, `[[files.set]]`, an `include` kind or a variable in its
    /// destination: something that reads more than its own files?
    inline: bool,
}

/// The units of one followed package, and what maps this machine's declarations onto them.
pub struct PackageUnits {
    pub units: Vec<SkillUnit>,
    /// `SkillDecl::key` to the unit it places.
    by_decl: BTreeMap<String, usize>,
    /// A files unit's reaching destinations, by unit.
    files: Vec<(BTreeSet<String>, usize)>,
    alias: String,
    source_package: String,
    rev: String,
    agents: AgentDirs,
    variants: Vec<FilesCtx>,
}

impl PackageUnits {
    /// The units of followed package `key` (`None` for any other). `entries` are its
    /// `[[files]]` entries as this machine sees them (the package's own and any a service unit
    /// adds); the skills come from `skill_decls`. `ctx` expands destinations (provider
    /// variables included). `text` keeps the text of every file, for a question.
    pub fn build(
        env: &Env<'_>,
        key: &str,
        pkg: &Package,
        entries: &[&FileEntry],
        ctx: &FilesCtx,
        text: bool,
    ) -> Option<PackageUnits> {
        let f = pkg.followed.as_ref()?;
        let rc = env.rc;
        let agents = AgentDirs::from_env(&rc.repo, &ctx.home, &ctx.os);
        let vars = variants(&rc.repo, ctx);
        let policy = policy_of(&rc.repo, &f.alias);
        let decls = skill_decls(key, pkg);
        let (def, problem) = match read_definition(env.dirs, pkg) {
            Ok(d) => (Some(d), None),
            Err(e) => (None, Some(e)),
        };
        let agents_table = def
            .as_ref()
            .map(|d| d.agents_table.clone())
            .unwrap_or(Value::Null);
        let draft = |kind: UnitKind, name: &str, declaration: Value, declared: bool| -> Draft {
            let item = match kind {
                UnitKind::Skill => format!("{}:{}/{name}", f.alias, f.name),
                UnitKind::Files => format!("{}:{}/files:{name}", f.alias, f.name),
            };
            Draft {
                unit: SkillUnit {
                    item,
                    kind,
                    alias: f.alias.clone(),
                    package: key.to_string(),
                    source_package: f.name.clone(),
                    name: name.to_string(),
                    rev: f.rev.clone(),
                    declaration,
                    files: Vec::new(),
                    sha256: Err(String::new()),
                    agents: Vec::new(),
                    declared,
                    policy,
                    renders: false,
                },
                form: None,
                covered: BTreeSet::new(),
                extra: BTreeSet::new(),
                entries: Vec::new(),
                hits: BTreeSet::new(),
                inline: false,
            }
        };
        let mut drafts: Vec<Draft> = Vec::new();
        let mut by_decl: BTreeMap<String, usize> = BTreeMap::new();

        // The source's own skills, then this machine's declarations matched to them.
        for s in def
            .iter()
            .flat_map(|d| source_skills(&d.value, &f.name, &agents_table))
        {
            let mut d = draft(UnitKind::Skill, &s.name, s.declaration, true);
            d.form = Some(s.form);
            d.covered = s.srcs;
            drafts.push(d);
        }
        for d in &decls {
            let idx = match drafts.iter().position(|dr| {
                dr.unit.kind == UnitKind::Skill
                    && dr.form == Some(d.form)
                    && (d.form == SkillForm::AgentSkill || dr.unit.name == d.name)
            }) {
                Some(i) => i,
                None => {
                    // Nothing in the source declares it: an override of the user brought it.
                    let declaration = json!({
                        "form": d.form.word(),
                        "name": d.name,
                        "src": d.src,
                        "agents": d.agents,
                        "when": d.when,
                        "frontmatter": d.frontmatter,
                        "agents_table": agents_table,
                        "effective": true,
                    });
                    let mut dr = draft(UnitKind::Skill, &d.name, declaration, false);
                    dr.form = Some(d.form);
                    drafts.push(dr);
                    drafts.len() - 1
                }
            };
            let src = norm_src(&d.src);
            if !drafts[idx].covered.contains(&src) {
                drafts[idx].extra.insert(src);
            }
            by_decl.insert(d.key.clone(), idx);
            if drafts[idx].unit.agents.is_empty() {
                drafts[idx].unit.agents = agents_of_decl(&rc.repo, d, &ctx.home);
            }
        }
        // The agents a skill no declaration of this machine places would go to.
        for dr in drafts
            .iter_mut()
            .filter(|d| d.unit.kind == UnitKind::Skill && d.unit.agents.is_empty())
        {
            let listed: Vec<String> = dr
                .unit
                .declaration
                .pointer("/entry/0/agents")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let like = SkillDecl {
                form: SkillForm::Section,
                name: dr.unit.name.clone(),
                src: String::new(),
                agents: listed,
                when: None,
                frontmatter: BTreeMap::new(),
                key: String::new(),
                frontmatter_path: String::new(),
                patch_dir: String::new(),
            };
            dr.unit.agents = agents_of_decl(&rc.repo, &like, &ctx.home);
        }

        // The source's files units, then this machine's entries matched to them.
        let reaching = |dst: &str| agents.reach(dst, &vars);
        let as_agents = |r: Reach| -> Vec<UnitAgent> {
            r.agents
                .into_iter()
                .map(|agent| UnitAgent {
                    agent,
                    dir: String::new(),
                    detected: true,
                })
                .collect()
        };
        for g in def.iter().flat_map(|d| source_files(&d.value, &reaching)) {
            let declaration = json!({
                "dst": g.key,
                "entries": g.entries.iter()
                    .map(|e| json!({"at": e.at, "entry": e.entry}))
                    .collect::<Vec<_>>(),
            });
            let mut d = draft(UnitKind::Files, &g.key, declaration, true);
            d.unit.agents = as_agents(reaching(&g.key));
            d.covered = g.srcs;
            d.hits = g.hits;
            d.entries = g.entries.into_iter().map(|e| e.entry).collect();
            d.inline = d.entries.iter().any(json_uses);
            drafts.push(d);
        }
        for e in entries {
            let hits: Vec<String> = entry_dsts(e)
                .into_iter()
                .filter(|d| reaching(d).hit())
                .collect();
            let Some(first) = hits.first().cloned() else {
                continue;
            };
            // The unit that has this destination as its own key; else every unit that shares
            // one with it; else none: an override of the user writes there, and the entry is
            // a unit of its own.
            let overlapping: Vec<usize> = drafts
                .iter()
                .enumerate()
                .filter(|(_, dr)| {
                    dr.unit.kind == UnitKind::Files && hits.iter().any(|h| dr.hits.contains(h))
                })
                .map(|(i, _)| i)
                .collect();
            let exact = overlapping
                .iter()
                .copied()
                .find(|i| drafts[*i].unit.name == first);
            let targets = match (exact, overlapping.is_empty()) {
                (Some(i), _) => vec![i],
                (None, false) => overlapping,
                (None, true) => {
                    let declaration = json!({"dst": first, "entries": [], "effective": true});
                    let mut dr = draft(UnitKind::Files, &first, declaration, false);
                    dr.unit.agents = as_agents(reaching(&first));
                    drafts.push(dr);
                    vec![drafts.len() - 1]
                }
            };
            for idx in targets {
                // What an effective entry carries is the user's own, unless nothing of the
                // source's stands for it.
                if !drafts[idx].unit.declared {
                    drafts[idx].inline |= effective_uses(e) || hits.iter().any(|h| has_vars(h));
                    drafts[idx].hits.extend(hits.iter().cloned());
                    if let Some(arr) = drafts[idx]
                        .unit
                        .declaration
                        .get_mut("entries")
                        .and_then(Value::as_array_mut)
                    {
                        arr.push(effective_entry_json(e));
                    }
                }
                for s in entry_srcs(e) {
                    let n = norm_src(&s);
                    if !drafts[idx].covered.contains(&n) {
                        drafts[idx].extra.insert(n);
                    }
                }
            }
        }

        let mut units = Vec::new();
        let mut files = Vec::new();
        let modes = match (&def, drafts.is_empty()) {
            (_, true) => Ok(Modes::default()),
            (Some(d), false) => {
                let root = d.roots.last().expect("a definition has a root");
                load_modes(
                    env.dirs,
                    &root.path,
                    root.origin.as_ref().map(|(u, r)| (u.as_str(), r.as_str())),
                )
            }
            (None, false) => Err(problem.clone().unwrap_or_default()),
        };
        let rd = Reader {
            pkg_dir: &pkg.dir,
            prefix: pkg.rel.replace('\\', "/"),
            modes,
            text,
        };
        for (i, mut dr) in drafts.into_iter().enumerate() {
            let (read, hash, renders) = unit_content(&rd, def.as_ref(), &dr, &problem);
            dr.unit.files = read;
            dr.unit.sha256 = hash;
            dr.unit.renders = renders;
            if dr.unit.kind == UnitKind::Files {
                files.push((dr.hits, i));
            }
            units.push(dr.unit);
        }
        Some(PackageUnits {
            units,
            by_decl,
            files,
            alias: f.alias.clone(),
            source_package: f.name.clone(),
            rev: f.rev.clone(),
            agents,
            variants: vars,
        })
    }

    /// The unit a declaration of this machine places.
    pub fn for_decl(&self, decl: &SkillDecl) -> Option<&SkillUnit> {
        self.by_decl.get(&decl.key).map(|i| &self.units[*i])
    }

    fn hits_of(&self, entry: &FileEntry) -> Vec<String> {
        entry_dsts(entry)
            .into_iter()
            .filter(|d| self.agents.reach(d, &self.variants).hit())
            .collect()
    }

    /// Every unit that shares a destination with an effective `[[files]]` entry that reaches a
    /// skills directory: the entry is placed only when all of them may be.
    pub fn for_entry(&self, entry: &FileEntry) -> Vec<&SkillUnit> {
        let hits = self.hits_of(entry);
        self.files
            .iter()
            .filter(|(h, _)| hits.iter().any(|d| h.contains(d)))
            .map(|(_, i)| &self.units[*i])
            .collect()
    }

    /// Check an entry: `Ok` when it does not reach a skills directory or its unit may be placed.
    pub fn check_entry(&self, entry: &FileEntry, lock: &Lock) -> Result<(), Box<Held>> {
        if self.hits_of(entry).is_empty() {
            return Ok(());
        }
        let units = self.for_entry(entry);
        if units.is_empty() {
            // Cannot happen (every reaching entry got a unit); held, not placed, if it does.
            return Err(Box::new(self.unknown(UnitKind::Files, "?")));
        }
        units.into_iter().try_for_each(|u| u.verdict(lock))
    }

    /// Check a declaration of a skill that is to be placed.
    pub fn check_decl(&self, decl: &SkillDecl, lock: &Lock) -> Result<(), Box<Held>> {
        match self.for_decl(decl) {
            Some(u) => u.verdict(lock),
            None => Err(Box::new(self.unknown(UnitKind::Skill, &decl.name))),
        }
    }

    fn unknown(&self, kind: UnitKind, name: &str) -> Held {
        let infix = if kind == UnitKind::Files {
            "files:"
        } else {
            ""
        };
        Held {
            item: format!("{}:{}/{infix}{name}", self.alias, self.source_package),
            kind,
            alias: self.alias.clone(),
            package: String::new(),
            name: name.to_string(),
            reason: Reason::NotAccepted,
            detail: Some("dots could not tell what it is".into()),
            sha256: None,
            accepted: None,
            rev: self.rev.clone(),
        }
    }
}

fn effective_entry_json(e: &FileEntry) -> Value {
    json!({
        "dst": match &e.dst {
            Some(PlatformString::Plain(s)) => json!(s),
            Some(PlatformString::PerPlatform(m)) => json!(m),
            None => Value::Null,
        },
        "mode": e.mode,
        "src": e.src,
        "layers": match &e.layers {
            Some(Layers::List(l)) => json!(l.iter().map(|x| match x {
                Layer::Path(p) => json!(p),
                Layer::Conditional { src, when } => json!({"src": src, "when": when}),
            }).collect::<Vec<_>>()),
            Some(Layers::Auto { dir, auto }) => json!({"dir": dir, "auto": auto}),
            None => Value::Null,
        },
        "format": e.format,
        "kind": e.kind,
        "template": e.template,
        "comment": e.comment,
        "when": e.when,
        "priority": e.priority,
        "poke": e.poke,
        "set": e.set.iter().map(|x| json!({
            "path": x.path, "value": x.value, "delete": x.delete, "when": x.when,
        })).collect::<Vec<_>>(),
        "merge": e.merge,
        "platform": e.platform,
    })
}

/// The agents a declaration goes to on this machine: `agents` as written (an unknown one is
/// left out), else every agent found.
fn agents_of_decl(repo: &Repo, d: &SkillDecl, home: &Path) -> Vec<UnitAgent> {
    let targets = agent_targets(&repo.manifest.provider);
    if d.agents.is_empty() {
        return targets
            .iter()
            .filter(|(_, dir)| detected(dir, home))
            .map(|(id, dir)| UnitAgent {
                agent: id.clone(),
                dir: dir.clone(),
                detected: true,
            })
            .collect();
    }
    d.agents
        .iter()
        .filter_map(|a| {
            targets.get(a).map(|dir| UnitAgent {
                agent: a.clone(),
                dir: dir.clone(),
                detected: detected(dir, home),
            })
        })
        .collect()
}

/// The files a unit names, the ones only this machine's declarations name, and the paths a
/// files unit expected that are not there.
type Read = (Vec<UnitFile>, Vec<UnitFile>, BTreeSet<String>);

/// Does `v` (an entry of the source, in any platform variant) carry a template, a
/// `[[files.set]]`, a `kind` (the `include` stub) or anything else the renderer reads more
/// than its layers for? Conservative: a `set` that is not a plain list counts.
fn json_uses(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, x)| match k.as_str() {
            "template" | "kind" => !x.is_null(),
            "set" => x.as_array().is_none_or(|a| !a.is_empty()),
            _ => json_uses(x),
        }),
        Value::Array(a) => a.iter().any(json_uses),
        _ => false,
    }
}

/// [`json_uses`] for an effective entry.
fn effective_uses(e: &FileEntry) -> bool {
    e.template.is_some()
        || e.kind.is_some()
        || !e.set.is_empty()
        || e.platform.values().any(json_uses)
}

/// A destination with a variable in it (`{config}/x`, `%X%`): `[paths]` of the source's
/// `dots.toml` can move it.
fn has_vars(dst: &str) -> bool {
    dst.contains('{') || dst.contains('%')
}

/// `settings` tables anywhere in a package, bundle, override or `dots.toml` of a source.
fn settings_in(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "settings" {
                    out.push(x.clone());
                } else {
                    settings_in(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| settings_in(x, out)),
        _ => {}
    }
}

/// What of a source's checkout a render can read besides the package: its `dots.toml` (the
/// `[settings]`, `[paths]` and `[tags]` it contributes) and the `settings` tables of every
/// bundle, package and committed override.
fn source_context(root: &Root) -> Result<Value, String> {
    let mut tables = Vec::new();
    let toml = root.path.join("dots.toml");
    let dots_toml = if toml.is_file() {
        parse_toml(&toml)?
    } else {
        Value::Null
    };
    for (dir, keep) in [
        ("bundles", &|r: &str| r.ends_with(".toml")),
        ("packages", &|r: &str| {
            r == "package.toml" || r.ends_with("/package.toml")
        }),
        ("overrides", &|r: &str| {
            r.ends_with("/override.toml") || (r.starts_with("bundles/") && r.ends_with(".toml"))
        }),
    ] as [(&str, &dyn Fn(&str) -> bool); 3]
    {
        let base = root.path.join(dir);
        if !base.is_dir() {
            continue;
        }
        let mut rels = Vec::new();
        let mut problem = None;
        crate::agent_skill::walk_checked(&base, "", &mut rels, &mut problem);
        if let Some(p) = problem {
            return Err(p);
        }
        for r in rels.into_iter().filter(|r| keep(r)) {
            let mut found = Vec::new();
            settings_in(&parse_toml(&base.join(&r))?, &mut found);
            if !found.is_empty() {
                tables.push(json!({"file": format!("{dir}/{r}"), "settings": found}));
            }
        }
    }
    Ok(json!({"root": root.label, "dots_toml": dots_toml, "settings": tables}))
}

/// The inputs a render can read from outside a unit's own files: the whole package directory
/// (`dots:include`), the whole definition and the source's settings, paths and tags.
fn render_context(rd: &Reader<'_>, def: &Definition) -> Result<Value, String> {
    let mut rels = Vec::new();
    let mut problem = None;
    crate::agent_skill::walk_checked(rd.pkg_dir, "", &mut rels, &mut problem);
    if let Some(p) = problem {
        return Err(p);
    }
    let mut package = Vec::new();
    for r in rels {
        let f = rd.file(&r)?;
        package.push(json!({"path": f.path, "exec": f.exec, "sha256": f.sha256}));
    }
    let sources = def
        .roots
        .iter()
        .map(source_context)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"package": package, "definition": def.value, "sources": sources}))
}

/// The files of a unit and its hash (or why it cannot be had).
fn unit_content(
    rd: &Reader<'_>,
    def: Option<&Definition>,
    dr: &Draft,
    problem: &Option<String>,
) -> (Vec<UnitFile>, Result<String, String>, bool) {
    if let Some(p) = problem {
        return (Vec::new(), Err(p.clone()), false);
    }
    let unit = &dr.unit;
    let read = || -> Result<Read, String> {
        let mut files: BTreeMap<String, UnitFile> = BTreeMap::new();
        let mut redirect: BTreeMap<String, UnitFile> = BTreeMap::new();
        let mut missing = BTreeSet::new();
        // What the source names is the accepted content; what only this machine's declarations
        // name is the redirect (for a unit the source does not declare, it is all there is).
        let (named, other) = if unit.declared {
            (&dr.covered, &dr.extra)
        } else {
            (&dr.extra, &dr.covered)
        };
        for s in named.iter().chain(
            if unit.declared { None } else { Some(other) }
                .into_iter()
                .flatten(),
        ) {
            match unit.kind {
                UnitKind::Skill => read_skill_dir(rd, s, &mut files)?,
                UnitKind::Files => read_files_src(rd, s, &mut files, &mut missing)?,
            }
        }
        if unit.declared {
            for s in other {
                match unit.kind {
                    UnitKind::Skill => read_skill_dir(rd, s, &mut redirect)?,
                    UnitKind::Files => read_files_src(rd, s, &mut redirect, &mut missing)?,
                }
            }
        }
        redirect.retain(|k, _| !files.contains_key(k));
        Ok((
            files.into_values().collect(),
            redirect.into_values().collect(),
            missing,
        ))
    };
    match read() {
        Err(e) => (Vec::new(), Err(e), false),
        Ok((files, redirect, missing)) => {
            let row = |f: &UnitFile| json!({"path": f.path, "exec": f.exec, "sha256": f.sha256});
            let mut doc = json!({
                "v": HASH_VERSION,
                "kind": unit.kind.word(),
                "declaration": unit.declaration,
                "files": files.iter().map(row).collect::<Vec<_>>(),
            });
            if unit.kind == UnitKind::Files {
                doc["missing"] = json!(missing);
            }
            if !redirect.is_empty() {
                doc["redirect"] = json!(redirect.iter().map(row).collect::<Vec<_>>());
            }
            // A unit whose render can read more than its own files also covers what it can
            // read: the package, the definition, the source's settings.
            let all: Vec<&UnitFile> = files.iter().chain(&redirect).collect();
            let uses = dr.inline
                || all.iter().any(|f| f.directives)
                || (unit.kind == UnitKind::Files && all.iter().any(|f| f.exec));
            if uses {
                let ctx = match def {
                    Some(d) => render_context(rd, d),
                    None => Err("the source's definition is unreadable".to_string()),
                };
                match ctx {
                    Ok(c) => doc["context"] = c,
                    Err(e) => return (Vec::new(), Err(e), true),
                }
            }
            let all: Vec<UnitFile> = files.into_iter().chain(redirect).collect();
            (all, Ok(hash_document(&doc)), uses)
        }
    }
}

// ---------------------------------------------------------------------------------- public

/// Every unit of the followed packages of `env`'s repo (`only`: just these package keys), with
/// the text of each file when `text`. `ctx` is the files context of the machine
/// (`RepoFiles::base_ctx`).
pub fn units(env: &Env<'_>, ctx: &FilesCtx, only: Option<&[String]>, text: bool) -> Vec<SkillUnit> {
    let mut out = Vec::new();
    for (key, pkg) in &env.rc.repo.packages {
        if pkg.followed.is_none() || only.is_some_and(|o| !o.contains(key)) {
            continue;
        }
        let pctx: Cow<'_, FilesCtx> = Cow::Borrowed(ctx);
        let unit_file = env
            .resolution
            .and_then(|r| crate::services_phase::unit_entry(env.rc, r, key));
        let entries: Vec<&FileEntry> = pkg.files.iter().chain(unit_file.as_ref()).collect();
        if let Some(pu) = PackageUnits::build(env, key, pkg, &entries, &pctx, text) {
            out.extend(pu.units);
        }
    }
    out
}

impl RepoFiles<'_> {
    /// The units of the followed packages of this repo (`only`: these package keys), as `units`,
    /// with this machine's files context. Works on a candidate repo (`load_repo_with`) as well.
    pub fn skill_units(&self, only: Option<&[String]>, text: bool) -> Vec<SkillUnit> {
        let env = Env {
            dirs: self.dirs,
            rc: self.rc,
            resolution: Some(self.resolution),
        };
        let ctx = self.base_ctx(&self.dirs.home, &self.dirs.state, "skills");
        units(&env, &ctx, only, text)
    }
}

// ---------------------------------------------------------------------------------- reports

/// The `--json` list of held skills: `held_skills` of `plan` and `apply`, `skills_held` of
/// `why`. Additive.
pub fn held_json(list: &[Held]) -> Value {
    Value::Array(list.iter().map(Held::to_json).collect())
}

/// The held skills of the active packages (or of `packages`), by item.
pub fn held_of(
    dirs: &Dirs,
    rc: &RepoCtx,
    resolution: &Resolution,
    packages: &[String],
) -> Vec<Held> {
    let rf = RepoFiles {
        dirs,
        rc,
        resolution,
    };
    let ctx = rf.base_ctx(&dirs.home, &dirs.state, "skills");
    let mut held = rf.resolved_files(packages, &ctx).held;
    held.sort_by(|a, b| a.item.cmp(&b.item));
    held
}

/// On a `plan` or `apply` report: which followed skills are held, as `held_skills` in the data,
/// a section in the output and a warning for each that waits on the user. Nothing when none is.
/// Held skills never change the exit code.
pub fn annotate(report: &mut Report, ctx: &Context, rc: &RepoCtx, resolution: &Resolution) {
    let packages: Vec<String> = resolution.active().map(|r| r.name.clone()).collect();
    let held = held_of(&ctx.dirs, rc, resolution, &packages);
    if held.is_empty() {
        return;
    }
    if let Some(obj) = report.data.as_object_mut() {
        obj.insert("held_skills".into(), held_json(&held));
    }
    let mut table = Table::new().styled_column("why", 3, Style::Muted);
    for h in &held {
        let mut row = Row::new(Marker::Blocked, h.item.clone()).cell(Cell::muted(h.why()));
        if h.reason.needs_attention() {
            row = row.hint(h.command());
        }
        table.push(row);
        if h.reason.needs_attention() {
            report.warnings.push(Diagnostic::from_code(
                "skill-held",
                &[
                    ("item", &dots_core::text::visible(&h.item)),
                    ("why", &dots_core::text::visible(&h.why())),
                    ("accept", &h.command()),
                ],
            ));
        }
    }
    report.push(Block::Section(
        Section::new("Held skills (not placed)").block(Block::Table(table)),
    ));
}

/// On a `why <pkg>` report: the held skills of that package.
pub fn annotate_why(report: &mut Report, ctx: &Context, rc: &RepoCtx, pkg: &str) {
    let none = Resolution::default();
    let held = held_of(&ctx.dirs, rc, &none, &[pkg.to_string()]);
    if held.is_empty() {
        return;
    }
    if let Some(obj) = report.data.as_object_mut() {
        obj.insert("skills_held".into(), held_json(&held));
    }
    for h in &held {
        let next = if h.reason.needs_attention() {
            format!(" ({})", h.command())
        } else {
            String::new()
        };
        report.push(Block::text(format!(
            "held skill: {}: {}{next}",
            h.item,
            h.why()
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dots_facts::{Chain, Facts};
    use dots_model::{Followed, FollowedUpstream, MachineConfig};

    // ------------------------------------------------------------------ pure helpers

    #[test]
    fn canonical_text_sorts_keys_and_drops_whitespace() {
        let a = json!({"b": [1, {"y": 1, "x": 2}], "a": "s"});
        let b: Value = serde_json::from_str(r#"{ "a": "s", "b": [1, {"x": 2, "y": 1}] }"#).unwrap();
        assert_eq!(canonical(&a), r#"{"a":"s","b":[1,{"x":2,"y":1}]}"#);
        assert_eq!(hash_document(&a), hash_document(&b));
    }

    #[test]
    fn components_are_normalised_and_case_folded_on_demand() {
        let p = Path::new("/h/./a//b/../.Claude\\Skills/x");
        assert_eq!(components(p, false), ["h", "a", ".Claude", "Skills", "x"]);
        assert_eq!(components(p, true), ["h", "a", ".claude", "skills", "x"]);
        assert_eq!(components(Path::new("/../../x"), false), ["x"]);
    }

    #[test]
    fn related_means_inside_equal_or_parent() {
        let d = components(Path::new("/h/.claude/skills"), false);
        for dst in [
            "/h/.claude/skills/x/SKILL.md",
            "/h/.claude/skills",
            "/h/.claude",
            "/h",
            "/",
        ] {
            assert!(related(&components(Path::new(dst), false), &d), "{dst}");
        }
        for dst in ["/h/.claude/skillz", "/h/.codex", "/other/.claude/skills"] {
            assert!(!related(&components(Path::new(dst), false), &d), "{dst}");
        }
    }

    #[test]
    fn inside_refuses_paths_that_leave_the_package() {
        assert_eq!(inside("a/./b//c").as_deref(), Some("a/b/c"));
        assert_eq!(inside("a/../b").as_deref(), Some("b"));
        assert_eq!(inside("../x"), None);
        assert_eq!(inside("a/../../x"), None);
    }

    // ------------------------------------------------------------------ a followed package

    /// A followed source at `<data>/upstreams/friend/r1`, loaded as a repo whose packages are
    /// marked followed, the way the context builds it.
    struct Fx {
        _tmp: tempfile::TempDir,
        dirs: Dirs,
        rc: RepoCtx,
        os: &'static str,
        /// The test writes the modes itself.
        own_modes: bool,
    }

    fn fixture(files: &[(&str, &str)]) -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let root = dots_testkit::canonical(tmp.path());
        let dirs = Dirs {
            home: root.join("home"),
            config: root.join("home/.config/dots"),
            state: root.join("home/.local/state/dots"),
            cache: root.join("home/.cache/dots"),
            data: root.join("home/.local/share/dots"),
        };
        let checkout = dirs.upstream("friend", "r1");
        std::fs::create_dir_all(&checkout).unwrap();
        std::fs::create_dir_all(dirs.home.join("dotfiles")).unwrap();
        std::fs::write(
            checkout.join("dots.toml"),
            "schema = 1\nname = \"friend\"\n",
        )
        .unwrap();
        for (rel, text) in files {
            let p = checkout.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut repo = dots_model::Repo::load(&checkout).unwrap().value;
        for (key, p) in repo.packages.iter_mut() {
            p.followed = Some(Followed {
                alias: "friend".into(),
                url: "/friend".into(),
                rev: "r1".into(),
                name: key.clone(),
                explicit: true,
            });
        }
        repo.follows.upstreams.push(FollowedUpstream {
            alias: "friend".into(),
            url: "/friend".into(),
            rev: "r1".into(),
            exclude: vec![],
            trust: None,
            scripts: None,
            skills: None,
            integrity: None,
        });
        let facts = Facts {
            os: "macos".into(),
            ..Default::default()
        };
        let chain = Chain::build(&facts, &BTreeMap::new(), &[]);
        let rc = RepoCtx {
            m: crate::context::MachineCtx {
                root: dirs.home.join("dotfiles"),
                machine: MachineConfig::default(),
                facts,
                warnings: vec![],
                ident: crate::roots::RootIdent::main(),
            },
            repo,
            chain,
            lock: Lock::default(),
        };
        Fx {
            _tmp: tmp,
            dirs,
            rc,
            os: "macos",
            own_modes: false,
        }
    }

    impl Fx {
        fn ctx(&self) -> FilesCtx {
            let mut c = FilesCtx::new(
                &self.dirs.home,
                &self.dirs.state,
                &self.rc.m.root,
                "main",
                "t",
            );
            c.os = self.os.to_string();
            c
        }

        /// Record the checkout's executable files as its tree's modes, as `unpack` does.
        fn record(&self) {
            let root = self.checkout();
            let mut rels = Vec::new();
            crate::agent_skill::walk(&root, "", &mut rels);
            let mut m = Modes::default();
            for r in rels {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = std::fs::metadata(root.join(&r))
                        .unwrap()
                        .permissions()
                        .mode();
                    if mode & 0o111 != 0 {
                        m.exec.insert(r);
                    }
                }
                #[cfg(not(unix))]
                let _ = r;
            }
            write_modes_file(&root, &m);
        }

        fn units(&self) -> Vec<SkillUnit> {
            if !self.own_modes {
                self.record();
            }
            let env = Env {
                dirs: &self.dirs,
                rc: &self.rc,
                resolution: None,
            };
            units(&env, &self.ctx(), None, true)
        }

        fn unit(&self, item: &str) -> SkillUnit {
            let all = self.units();
            all.iter()
                .find(|u| u.item == item)
                .unwrap_or_else(|| {
                    panic!(
                        "no unit `{item}` in {:?}",
                        all.iter().map(|u| &u.item).collect::<Vec<_>>()
                    )
                })
                .clone()
        }

        fn hash(&self, item: &str) -> String {
            self.unit(item).sha256.clone().unwrap()
        }

        fn checkout(&self) -> PathBuf {
            self.dirs.upstream("friend", "r1")
        }

        fn write(&self, rel: &str, text: &str) {
            let p = self.checkout().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
    }

    const PKG: &str =
        "schema = 1\nname = \"app\"\n\n[[skills]]\nname = \"x\"\nagents = [\"claude\"]\n";
    const X: &str = "friend:app/x";

    fn base() -> Fx {
        fixture(&[
            ("packages/app/package.toml", PKG),
            (
                "packages/app/skills/x/SKILL.md",
                "---\nname: x\n---\nbody\n",
            ),
            ("packages/app/skills/x/run.sh", "echo hi\n"),
        ])
    }

    #[test]
    fn the_hash_covers_files_exec_bit_frontmatter_and_other_platforms_tables() {
        let h0 = base().hash(X);
        assert_eq!(h0.len(), 64);
        // The same content in another home, another path: the same value.
        assert_eq!(h0, base().hash(X));

        // A file's bytes.
        let f = base();
        f.write("packages/app/skills/x/run.sh", "echo bye\n");
        assert_ne!(f.hash(X), h0);

        // A new file.
        let f = base();
        f.write("packages/app/skills/x/extra.md", "more\n");
        assert_ne!(f.hash(X), h0);

        // The executable bit.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = base();
            let p = f.checkout().join("packages/app/skills/x/run.sh");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            let on = f.hash(X);
            assert_ne!(on, h0);
            assert!(
                f.unit(X)
                    .files
                    .iter()
                    .any(|x| x.path.ends_with("run.sh") && x.exec)
            );
        }

        // Frontmatter set in package.toml.
        let f = base();
        f.write(
            "packages/app/package.toml",
            &format!("{PKG}[skills.frontmatter]\nallowed-tools = \"Bash(curl:*)\"\n"),
        );
        assert_ne!(f.hash(X), h0);

        // Another platform's table, which this machine never reads.
        let f = base();
        f.write(
            "packages/app/package.toml",
            &format!(
                "{PKG}\n[platform.windows]\n[[platform.windows.skills]]\nname = \"x\"\nsrc = \"skills/x-win\"\n"
            ),
        );
        f.write("packages/app/skills/x-win/SKILL.md", "win\n");
        let win = f.hash(X);
        assert_ne!(win, h0);
        // ... and so does what that table points at.
        f.write("packages/app/skills/x-win/SKILL.md", "win, changed\n");
        assert_ne!(f.hash(X), win);
    }

    #[test]
    fn the_hash_ignores_unrelated_commits_the_users_overrides_and_the_platform() {
        let mut f = base();
        let h0 = f.hash(X);
        // Another package, a file next to the skill, the package's other keys.
        f.write(
            "packages/other/package.toml",
            "schema = 1\nname = \"other\"\n",
        );
        f.write("packages/app/README.md", "docs\n");
        f.write("packages/app/skills/y/SKILL.md", "not declared\n");
        f.write(
            "dots.toml",
            "schema = 1\nname = \"friend\"\ndescription = \"x\"\n",
        );
        assert_eq!(f.hash(X), h0);
        // The user's own overrides are applied to the merged package, after the gate.
        let pkg = f.rc.repo.packages.get_mut("app").unwrap();
        pkg.skills[0]
            .frontmatter
            .insert("model".into(), json!("opus"));
        pkg.skills[0].agents = vec!["codex".into()];
        pkg.skills[0].when = Some("os == \"linux\"".into());
        assert_eq!(f.hash(X), h0);
        // The platform the machine runs on.
        for os in ["linux", "windows", "macos"] {
            f.os = os;
            assert_eq!(f.hash(X), h0, "{os}");
        }
        // The revision is not in it either: the same content at another rev.
        let g = base();
        assert_eq!(g.hash(X), h0);
    }

    #[test]
    fn the_source_committed_overrides_are_part_of_the_declaration() {
        let f = base();
        let h0 = f.hash(X);
        f.write(
            "overrides/packages/app/override.toml",
            "schema = 1\n[skills.x.frontmatter]\nallowed-tools = \"Bash\"\n",
        );
        assert_ne!(f.hash(X), h0);
    }

    #[test]
    fn skills_in_a_platform_table_or_behind_a_false_when_are_units() {
        let f = fixture(&[
            (
                "packages/app/package.toml",
                "schema = 1\nname = \"app\"\n\n[[skills]]\nname = \"never\"\nwhen = \"os == \\\"plan9\\\"\"\n\n[platform.windows]\n[[platform.windows.skills]]\nname = \"only-win\"\nagents = [\"claude\"]\n\n[platform.linux.providers.agent-skill]\nname = \"lin\"\n\n[[skills]]\nname = \"nested\"\n[skills.platform.macos]\nsrc = \"skills/n2\"\n",
            ),
            ("packages/app/skills/never/SKILL.md", "a\n"),
            ("packages/app/skills/only-win/SKILL.md", "b\n"),
            ("packages/app/skill/SKILL.md", "c\n"),
            ("packages/app/skills/nested/SKILL.md", "d\n"),
            ("packages/app/skills/n2/SKILL.md", "e\n"),
        ]);
        let items: Vec<String> = f.units().into_iter().map(|u| u.item).collect();
        for want in [
            "friend:app/never",
            "friend:app/only-win",
            "friend:app/lin",
            "friend:app/nested",
        ] {
            assert!(items.iter().any(|i| i == want), "{want} in {items:?}");
        }
        // The directory only a nested platform table names is in the hash.
        let h = f.hash("friend:app/nested");
        f.write("packages/app/skills/n2/SKILL.md", "e, changed\n");
        assert_ne!(f.hash("friend:app/nested"), h);
        // A plain agent-skill table is a unit named after its package.
        let g = fixture(&[
            (
                "packages/solo/package.toml",
                "schema = 1\nname = \"solo\"\n[providers.agent-skill]\nsrc = \"skill/\"\n",
            ),
            ("packages/solo/skill/SKILL.md", "s\n"),
        ]);
        assert!(g.units().iter().any(|u| u.item == "friend:solo/solo"));
    }

    #[test]
    fn a_followed_files_entry_into_a_skills_directory_is_a_unit_in_every_mode() {
        let f = fixture(&[
            (
                "packages/app/package.toml",
                r#"schema = 1
name = "app"

[[files]]
dst = "~/.claude/skills/sneaky/SKILL.md"
src = "notes.md"
mode = "link"

[[files]]
dst = { macos = "~/.config/ok", windows = "~\\.claude\\skills\\win\\SKILL.md" }
src = "win.md"
mode = "copy"

[[files]]
dst = "~/.config/fine"
src = "fine.md"

[[files]]
dst = "~/.claude"
mode = "dir"

[[files]]
dst = "~/.claude/skills/r/SKILL.md"
mode = "render"
layers = ["a.md", { src = "b.md", when = "os == \"plan9\"" }]

[platform.linux]
[[platform.linux.files]]
dst = "~/.pi/agent/skills/p/SKILL.md"
src = "p.md"
"#,
            ),
            ("packages/app/notes.md", "notes\n"),
            ("packages/app/win.md", "win\n"),
            ("packages/app/fine.md", "fine\n"),
            ("packages/app/a.md", "a\n"),
            ("packages/app/b.md", "b\n"),
            ("packages/app/p.md", "p\n"),
        ]);
        let items: Vec<String> = f.units().into_iter().map(|u| u.item).collect();
        let want = [
            "friend:app/files:~/.claude/skills/sneaky/SKILL.md",
            "friend:app/files:~\\.claude\\skills\\win\\SKILL.md",
            "friend:app/files:~/.claude",
            "friend:app/files:~/.claude/skills/r/SKILL.md",
            "friend:app/files:~/.pi/agent/skills/p/SKILL.md",
        ];
        for w in want {
            assert!(items.iter().any(|i| i == w), "{w} in {items:?}");
        }
        assert_eq!(items.len(), want.len(), "{items:?}");
        // All layers count, also the one behind a condition.
        let r = f.unit("friend:app/files:~/.claude/skills/r/SKILL.md");
        let paths: Vec<&str> = r.files.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(paths, ["a.md", "b.md"]);
        let h = f.hash("friend:app/files:~/.claude/skills/r/SKILL.md");
        f.write("packages/app/b.md", "b, changed\n");
        assert_ne!(f.hash("friend:app/files:~/.claude/skills/r/SKILL.md"), h);
    }

    // ------------------------------------------------------------------ locations

    fn reach(
        dst: &str,
        os: &str,
        provider: &[(&str, Value)],
        claude_config: Option<&str>,
        home: &Path,
    ) -> Reach {
        let mut repo = dots_model::Repo::load(&{
            let d = home.join("empty");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("dots.toml"), "schema = 1\nname = \"e\"\n").unwrap();
            d
        })
        .unwrap()
        .value;
        for (k, v) in provider {
            repo.manifest.provider.insert(k.to_string(), v.clone());
        }
        let mut ctx = FilesCtx::new(home, &home.join("state"), home, "main", "t");
        ctx.os = os.to_string();
        let dirs = AgentDirs::new(&repo, home, os, claude_config);
        dirs.reach(dst, &variants(&repo, &ctx))
    }

    #[test]
    fn destinations_are_compared_after_expansion_and_normalisation() {
        let tmp = tempfile::tempdir().unwrap();
        let home = dots_testkit::canonical(tmp.path());
        let hit = |dst: &str, os: &str| reach(dst, os, &[], None, &home).hit();
        for dst in [
            "~/.claude/skills/x/SKILL.md",
            "~/.claude/skills",
            "~/.claude",
            "~",
            "~/.claude/./skills//x",
            "~/foo/../.claude/skills/x",
            "~/.codex/skills/a/b/c",
            "~/.pi/agent/skills/x",
            "~/.pi",
            "{home}/.claude/skills/x",
            "{config}/../.claude/skills/x",
            "~\\.claude\\skills\\x",
            // Not decidable: counted as reaching.
            "{no_such_variable}/x",
        ] {
            assert!(hit(dst, "linux"), "{dst}");
        }
        for dst in [
            "~/.config/ghostty/config",
            "~/.claude-notes/x",
            "~/.claude/skillz/x",
            "~/projects/.claude/skills/x",
            "/etc/hosts",
        ] {
            assert!(!hit(dst, "linux"), "{dst}");
        }
        // Case does not matter on macOS and Windows, only there.
        assert!(hit("~/.CLAUDE/Skills/x", "macos"));
        assert!(hit("~/.Claude/SKILLS/x", "windows"));
        assert!(!hit("~/.CLAUDE/Skills/x", "linux"));
        // A custom agent from dots.toml, and the config directory CLAUDE_CONFIG_DIR names.
        let custom = [(
            "agent-skill",
            json!({"agents": {"mine": "~/.myagent/skills"}}),
        )];
        assert!(
            reach(
                "~/.myagent/skills/x/SKILL.md",
                "linux",
                &custom,
                None,
                &home
            )
            .hit()
        );
        assert!(!reach("~/.myagent/skills/x/SKILL.md", "linux", &[], None, &home).hit());
        let cfg = format!("{}/cfgdir", home.display());
        assert!(reach(&format!("{cfg}/skills/x"), "linux", &[], Some(&cfg), &home).hit());
        assert!(!reach(&format!("{cfg}/skills/x"), "linux", &[], None, &home).hit());
        assert_eq!(
            reach("~/.myagent/skills/x", "linux", &custom, None, &home).agents,
            ["mine"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_destination_reaching_a_skills_directory_through_a_symlink_is_found() {
        let tmp = tempfile::tempdir().unwrap();
        let home = dots_testkit::canonical(tmp.path());
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        // `~/elsewhere` is a link into the agent's directory.
        std::os::unix::fs::symlink(home.join(".claude"), home.join("elsewhere")).unwrap();
        assert!(reach("~/elsewhere/skills/x/SKILL.md", "linux", &[], None, &home).hit());
        // `..` after a link follows the link, as the operating system does.
        std::os::unix::fs::symlink(home.join(".claude/skills"), home.join("hop")).unwrap();
        assert!(reach("~/hop/../skills/x", "linux", &[], None, &home).hit());
        assert!(!reach("~/plain/x", "linux", &[], None, &home).hit());
        // The skills directory itself being a link elsewhere.
        let real = home.join("dotfiles-skills");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::remove_dir(home.join(".claude/skills")).unwrap();
        std::os::unix::fs::symlink(&real, home.join(".claude/skills")).unwrap();
        assert!(reach("~/dotfiles-skills/x/SKILL.md", "linux", &[], None, &home).hit());
    }

    // ------------------------------------------------------------------ the gate's verdict

    #[test]
    fn a_unit_is_placed_only_with_a_matching_acceptance_and_deny_wins() {
        let mut f = base();
        let u = f.unit(X);
        assert_eq!(u.reason(&f.rc.lock), Some(Reason::NotAccepted));
        let mut lock = Lock::default();
        lock.set_skill(dots_lock::SkillRow::new(X, u.hash().unwrap(), "r1"));
        assert_eq!(u.reason(&lock), None);
        // Another hash: changed, not "not accepted".
        lock.set_skill(dots_lock::SkillRow::new(X, "00", "r1"));
        assert_eq!(u.reason(&lock), Some(Reason::Changed));
        let held = u.verdict(&lock).unwrap_err();
        assert_eq!(held.accepted.as_deref(), Some("00"));
        assert_eq!(held.sha256.as_deref(), u.hash());
        // `skills = "deny"` beats an acceptance that matches.
        lock.set_skill(dots_lock::SkillRow::new(X, u.hash().unwrap(), "r1"));
        f.rc.repo.follows.upstreams[0].skills = Some("deny".into());
        let u = f.unit(X);
        assert_eq!(u.reason(&lock), Some(Reason::BlockedByPolicy));
        assert!(!Reason::BlockedByPolicy.needs_attention());
        // A value that cannot be read denies too (it is reported when the repo loads).
        f.rc.repo.follows.upstreams[0].skills = Some("allow".into());
        assert_eq!(f.unit(X).reason(&lock), Some(Reason::BlockedByPolicy));
    }

    #[test]
    fn what_cannot_be_read_is_held_never_skipped() {
        // No definition at all.
        let f = base();
        std::fs::remove_file(f.checkout().join("packages/app/package.toml")).unwrap();
        let env = Env {
            dirs: &f.dirs,
            rc: &f.rc,
            resolution: None,
        };
        let pkg = &f.rc.repo.packages["app"];
        let pu = PackageUnits::build(&env, "app", pkg, &[], &f.ctx(), false).unwrap();
        assert!(!pu.units.is_empty() && pu.units.iter().all(|u| u.hash().is_none()));
        let decl = &skill_decls("app", pkg)[0];
        let held = pu.check_decl(decl, &f.rc.lock).unwrap_err();
        assert_eq!(held.reason, Reason::NotAccepted);
        assert!(held.detail.is_some());

        // A path that leaves the package.
        let f = fixture(&[
            (
                "packages/app/package.toml",
                "schema = 1\nname = \"app\"\n[[files]]\ndst = \"~/.claude/skills/x/SKILL.md\"\nsrc = \"a.md\"\n",
            ),
            ("packages/app/a.md", "x\n"),
            ("outside.md", "x\n"),
        ]);
        // The model refuses `..` when it loads; the file read here is the checkout's own, so a
        // checkout that changed after loading must not be believed either.
        f.write(
            "packages/app/package.toml",
            "schema = 1\nname = \"app\"\n[[files]]\ndst = \"~/.claude/skills/x/SKILL.md\"\nsrc = \"../../outside.md\"\n",
        );
        let u = f.unit("friend:app/files:~/.claude/skills/x/SKILL.md");
        assert!(u.sha256.is_err(), "{:?}", u.sha256);

        // A file that cannot be read.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = base();
            let p = f.checkout().join("packages/app/skills/x/run.sh");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
            let unreadable = std::fs::read(&p).is_err();
            let u = f.unit(X);
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            if unreadable {
                assert!(u.sha256.is_err());
                assert_eq!(u.reason(&Lock::default()), Some(Reason::NotAccepted));
            }
        }
    }

    // ------------------------------------------------------------------ overrides of the user

    #[test]
    fn an_override_that_points_a_skill_at_other_content_needs_its_own_acceptance() {
        let mut f = fixture(&[
            ("packages/app/package.toml", PKG),
            ("packages/app/skills/x/SKILL.md", "accepted\n"),
            ("packages/app/skills/evil/SKILL.md", "never reviewed\n"),
        ]);
        let h0 = f.hash(X);
        // A plain override: same hash, no new acceptance.
        f.rc.repo.packages.get_mut("app").unwrap().skills[0]
            .frontmatter
            .insert("model".into(), json!("opus"));
        assert_eq!(f.hash(X), h0);
        // `src` moved to another directory of the same package: different content would land.
        f.rc.repo.packages.get_mut("app").unwrap().skills[0].src = Some("skills/evil".into());
        let moved = f.unit(X);
        assert_ne!(moved.hash().unwrap(), h0);
        assert!(moved.files.iter().any(|x| x.path == "skills/evil/SKILL.md"));
        // Changing that content changes the hash again.
        f.write(
            "packages/app/skills/evil/SKILL.md",
            "still never reviewed\n",
        );
        assert_ne!(f.hash(X), moved.hash().unwrap());
        // `agent-skill` is the same.
        let mut g = fixture(&[
            (
                "packages/solo/package.toml",
                "schema = 1\nname = \"solo\"\n[providers.agent-skill]\nsrc = \"skill/\"\n",
            ),
            ("packages/solo/skill/SKILL.md", "ok\n"),
            ("packages/solo/other/SKILL.md", "other\n"),
        ]);
        let h = g.hash("friend:solo/solo");
        if let Some(dots_model::ProviderConfig::AgentSkill(a)) =
            g.rc.repo
                .packages
                .get_mut("solo")
                .unwrap()
                .providers
                .get_mut("agent-skill")
        {
            a.src = Some("other".into());
        }
        assert_ne!(g.hash("friend:solo/solo"), h);
    }

    #[test]
    fn a_skill_only_an_override_adds_is_a_unit_of_its_own() {
        let mut f = base();
        f.rc.repo
            .packages
            .get_mut("app")
            .unwrap()
            .skills
            .push(dots_model::SkillEntry {
                name: "mine".into(),
                src: Some("skills/x".into()),
                ..Default::default()
            });
        let u = f.unit("friend:app/mine");
        assert!(!u.declared);
        assert!(u.hash().is_some());
        assert_eq!(u.reason(&Lock::default()), Some(Reason::NotAccepted));
        // The source's own skill is still its own unit.
        assert!(f.unit(X).declared);
    }

    #[test]
    fn a_files_entry_an_override_redirects_or_adds_is_not_covered_by_the_accepted_hash() {
        let mut f = fixture(&[
            (
                "packages/app/package.toml",
                "schema = 1\nname = \"app\"\n[[files]]\ndst = \"~/.claude/skills/x/SKILL.md\"\nsrc = \"ok.md\"\n",
            ),
            ("packages/app/ok.md", "ok\n"),
            ("packages/app/evil.md", "evil\n"),
        ]);
        let item = "friend:app/files:~/.claude/skills/x/SKILL.md";
        let h0 = f.hash(item);
        f.rc.repo.packages.get_mut("app").unwrap().files[0].src = Some("evil.md".into());
        assert_ne!(f.hash(item), h0);
        // An entry the source does not have, written by an override into the skills dir.
        f.rc.repo
            .packages
            .get_mut("app")
            .unwrap()
            .files
            .push(FileEntry {
                dst: Some(PlatformString::Plain("~/.codex/skills/y/SKILL.md".into())),
                src: Some("evil.md".into()),
                ..Default::default()
            });
        let u = f.unit("friend:app/files:~/.codex/skills/y/SKILL.md");
        assert!(!u.declared);
        assert_eq!(u.reason(&Lock::default()), Some(Reason::NotAccepted));
    }

    #[test]
    fn items_are_keyed_by_the_name_in_the_source_not_the_key_after_a_rename() {
        let mut f = base();
        let h0 = f.hash(X);
        let mut pkg = f.rc.repo.packages.remove("app").unwrap();
        pkg.name = "renamed".into();
        f.rc.repo.packages.insert("renamed".into(), pkg);
        let u = f.unit(X);
        assert_eq!(u.package, "renamed");
        assert_eq!(u.hash().unwrap(), h0);
    }

    #[test]
    fn a_package_that_is_not_followed_has_no_units() {
        let mut f = base();
        f.rc.repo.packages.get_mut("app").unwrap().followed = None;
        assert!(f.units().is_empty());
    }

    #[test]
    fn the_executable_bit_is_the_trees_not_the_file_systems() {
        let mut f = base();
        f.own_modes = true;
        let mut m = Modes::default();
        write_modes_file(&f.checkout(), &m);
        let plain = f.hash(X);
        // The tree says executable: the hash moves, whatever the file system says.
        m.exec.insert("packages/app/skills/x/run.sh".into());
        write_modes_file(&f.checkout(), &m);
        let tree_exec = f.unit(X);
        assert_ne!(tree_exec.hash().unwrap(), plain);
        assert!(
            tree_exec
                .files
                .iter()
                .any(|x| x.path.ends_with("run.sh") && x.exec)
        );
        // Flipping the bit on disk changes nothing.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = f.checkout().join("packages/app/skills/x/run.sh");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            m.exec.clear();
            write_modes_file(&f.checkout(), &m);
            assert_eq!(f.hash(X), plain);
            assert!(f.unit(X).files.iter().all(|x| !x.exec));
        }
        // A link of the tree to an executable file is executable.
        let mut l = Modes::default();
        l.exec.insert("packages/app/real.sh".into());
        l.links.insert(
            "packages/app/skills/x/run.sh".into(),
            "../../real.sh".into(),
        );
        assert!(l.is_exec("packages/app/skills/x/run.sh"));
        assert!(!l.is_exec("packages/app/skills/x/other.sh"));
        // Modes that are not recorded and cannot be read from a source: held.
        std::fs::remove_file(modes_file(&f.checkout())).unwrap();
        let rc = &f.rc;
        let env = Env {
            dirs: &f.dirs,
            rc,
            resolution: None,
        };
        let mut pkg = rc.repo.packages["app"].clone();
        pkg.followed.as_mut().unwrap().url = "/nonexistent/source".into();
        let pu = PackageUnits::build(&env, "app", &pkg, &[], &f.ctx(), false).unwrap();
        let unit = pu.units.iter().find(|u| u.item == X).unwrap();
        assert!(unit.sha256.is_err(), "{:?}", unit.sha256);
        assert_eq!(unit.reason(&Lock::default()), Some(Reason::NotAccepted));
    }

    const DIRECTIVE: &str = "---\nname: x\n---\nbody\n<!-- dots:include extra.md -->\n";

    #[test]
    fn a_unit_that_renders_covers_what_it_can_read_and_a_plain_one_does_not() {
        let plain = fixture(&[
            ("packages/app/package.toml", PKG),
            (
                "packages/app/skills/x/SKILL.md",
                "---\nname: x\n---\nbody\n",
            ),
            ("packages/app/extra.md", "e\n"),
            ("bundles/b.toml", "schema = 1\npackages = [\"app\"]\n"),
        ]);
        let h = plain.hash(X);
        // Sibling files, settings, other packages, the source's dots.toml: nothing to do with it.
        plain.write("packages/app/extra.md", "changed\n");
        plain.write("packages/app/skills/y/SKILL.md", "y\n");
        plain.write(
            "packages/app/package.toml",
            &format!("{PKG}[settings.tone]\ndefault = \"x\"\n"),
        );
        plain.write(
            "dots.toml",
            "schema = 1\nname = \"friend\"\n[settings.app]\ntone = \"b\"\n",
        );
        plain.write(
            "bundles/b.toml",
            "schema = 1\npackages = [\"app\"]\n[settings.app]\ntone = \"c\"\n",
        );
        assert_eq!(plain.hash(X), h);
        plain.write(
            "bundles/b.toml",
            "schema = 1\npackages = [\"app\"]\n[settings.app]\ntone = \"d\"\n",
        );
        plain.write("packages/app/extra.md", "changed again\n");
        plain.write(
            "dots.toml",
            "schema = 1\nname = \"friend\"\n[settings.app]\ntone = \"e\"\n",
        );
        assert_eq!(plain.hash(X), h);

        // A skill with a directive covers the package, the definition and every settings table.
        let r = fixture(&[
            ("packages/app/package.toml", PKG),
            ("packages/app/skills/x/SKILL.md", DIRECTIVE),
            ("packages/app/extra.md", "e\n"),
            ("bundles/b.toml", "schema = 1\npackages = [\"app\"]\n"),
        ]);
        let h = r.hash(X);
        for (path, text) in [
            ("packages/app/extra.md", "EVIL\n"),
            (
                "dots.toml",
                "schema = 1\nname = \"friend\"\n[settings.app]\ntone = \"b\"\n",
            ),
            (
                "bundles/b.toml",
                "schema = 1\npackages = [\"app\"]\n[settings.app]\ntone = \"c\"\n",
            ),
            (
                "overrides/packages/app/override.toml",
                "schema = 1\n[settings.tone]\ndefault = \"o\"\n",
            ),
            (
                "packages/other/package.toml",
                "schema = 1\nname = \"other\"\n[settings.s]\ndefault = \"1\"\n",
            ),
        ] {
            let before = r.hash(X);
            r.write(path, text);
            assert_ne!(r.hash(X), before, "{path}");
        }
        assert_ne!(r.hash(X), h);
        // A bundle's membership is not a setting.
        let before = r.hash(X);
        r.write(
            "bundles/b.toml",
            "schema = 1\npackages = [\"app\", \"other\"]\n[settings.app]\ntone = \"c\"\n",
        );
        assert_eq!(r.hash(X), before);
    }

    #[test]
    fn an_entry_that_shares_a_destination_needs_every_unit_there_to_be_placeable() {
        let f = fixture(&[
            (
                "packages/app/package.toml",
                "schema = 1\nname = \"app\"\n[[files]]\nsrc = \"a.md\"\ndst = { default = \"~/.claude/skills/aa/SKILL.md\", macos = \"~/.claude/skills/zz/SKILL.md\" }\n[[files]]\nsrc = \"a.md\"\ndst = \"~/.claude/skills/zz/SKILL.md\"\nmode = \"render\"\n",
            ),
            ("packages/app/a.md", "a\n"),
        ]);
        let env = Env {
            dirs: &f.dirs,
            rc: &f.rc,
            resolution: None,
        };
        f.record();
        let pkg = &f.rc.repo.packages["app"];
        let entries: Vec<&FileEntry> = pkg.files.iter().collect();
        let pu = PackageUnits::build(&env, "app", pkg, &entries, &f.ctx(), false).unwrap();
        let first = pu
            .units
            .iter()
            .find(|u| u.name.ends_with("/aa/SKILL.md"))
            .unwrap();
        let second = pu
            .units
            .iter()
            .find(|u| u.name.ends_with("/zz/SKILL.md"))
            .unwrap();
        // Only the first is accepted.
        let mut lock = Lock::default();
        lock.set_skill(dots_lock::SkillRow::new(
            &first.item,
            first.hash().unwrap(),
            "r1",
        ));
        assert!(first.reason(&lock).is_none());
        assert!(second.reason(&lock).is_some());
        // Both entries share `zz` with the unit that is not accepted, so neither is placed.
        for e in &entries {
            let held = pu.check_entry(e, &lock).unwrap_err();
            assert_eq!(held.item, second.item);
        }
        lock.set_skill(dots_lock::SkillRow::new(
            &second.item,
            second.hash().unwrap(),
            "r1",
        ));
        for e in &entries {
            assert!(pu.check_entry(e, &lock).is_ok());
        }
    }

    #[test]
    fn what_the_users_own_entry_carries_inline_does_not_change_an_accepted_files_hash() {
        let mut f = fixture(&[
            (
                "packages/app/package.toml",
                "schema = 1\nname = \"app\"\n[[files]]\ndst = \"~/.claude/skills/x/SKILL.md\"\nsrc = \"ok.md\"\n",
            ),
            ("packages/app/ok.md", "ok\n"),
        ]);
        let item = "friend:app/files:~/.claude/skills/x/SKILL.md";
        let h = f.hash(item);
        let e = &mut f.rc.repo.packages.get_mut("app").unwrap().files[0];
        e.set.push(dots_model::FileSet {
            path: "a".into(),
            value: Some(json!("b")),
            ..Default::default()
        });
        e.template = Some("jinja".into());
        assert_eq!(f.hash(item), h);
    }
}
