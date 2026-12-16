//! Finding every piece of code a set of packages will run or install (design D10).
//!
//! Nothing here runs anything: it reads the loaded model (`Repo`) and the files of the source
//! at one commit (a [`Files`]).

use std::collections::{BTreeMap, BTreeSet};

use dots_model::{FileEntry, Layer, Layers, Package, ProviderConfig, Repo};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// What kind of code an item is. The word is the JSON value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CodeKind {
    /// A command of a `script` provider (`check`, `version`, `latest`, `install`, `upgrade`,
    /// `uninstall`), inline or a file of the package.
    Script,
    /// A script provider's `fetch` download: the installer it runs.
    Fetch,
    /// A package hook (`pre_install`, `post_install`, `pre_files`, `post_files`).
    Hook,
    /// The `check` command of a manual action.
    Check,
    /// A command of a declarative provider defined by the source (`[providers.<id>]`).
    Provider,
    /// A command a plugin's manifest lists (`review = { manifest, commands }`).
    Build,
    /// `[env] source`: a script sourced by the user's shell.
    EnvSource,
    /// An executable layer or source of a `render` file: it runs when the file is rendered.
    Render,
    /// A script the package deploys (`bin/`, `hooks/`, `scripts/`, a shell file, an
    /// executable): dots does not run it, the user's shell or an app will.
    Bin,
    /// A file of an agent skill. Skills are no longer collected here: a followed skill is a
    /// unit with a question of its own (`dots-cli`'s `skill_units`), so this kind is only
    /// read from an older review record.
    Skill,
    /// A service unit file the package links into the service manager.
    Service,
    /// A followed file that is written into an agent's config directory (`~/.claude/CLAUDE.md`,
    /// its settings, hooks, commands, agents): instructions and permissions the agent follows.
    /// Files into a skills directory are skills (units), not this.
    AgentConfig,
    /// A `claude-plugin` package: the plugin, its marketplace and where that comes from. The
    /// plugin brings its own code, which dots does not see.
    Plugin,
}

impl CodeKind {
    /// Every kind, for tests and docs that must name them all.
    pub const ALL: [CodeKind; 13] = [
        CodeKind::Script,
        CodeKind::Fetch,
        CodeKind::Hook,
        CodeKind::Check,
        CodeKind::Provider,
        CodeKind::Build,
        CodeKind::EnvSource,
        CodeKind::Render,
        CodeKind::Bin,
        CodeKind::Skill,
        CodeKind::Service,
        CodeKind::AgentConfig,
        CodeKind::Plugin,
    ];

    pub fn word(self) -> &'static str {
        match self {
            CodeKind::Script => "script",
            CodeKind::Fetch => "fetch",
            CodeKind::Hook => "hook",
            CodeKind::Check => "check",
            CodeKind::Provider => "provider",
            CodeKind::Build => "build",
            CodeKind::EnvSource => "env-source",
            CodeKind::Render => "render",
            CodeKind::Bin => "bin",
            CodeKind::Skill => "skill",
            CodeKind::Service => "service",
            CodeKind::AgentConfig => "agent-config",
            CodeKind::Plugin => "plugin",
        }
    }

    /// What `scripts = "deny"` does to an item of this kind: `Package` (the package is not
    /// installed), `Item` (just this code is dropped) or `None` (listed, never blocked).
    pub fn deny_scope(self) -> Option<DenyScope> {
        match self {
            CodeKind::Script | CodeKind::Fetch | CodeKind::Provider | CodeKind::Build => {
                Some(DenyScope::Package)
            }
            CodeKind::Hook | CodeKind::Check | CodeKind::EnvSource | CodeKind::Render => {
                Some(DenyScope::Item)
            }
            CodeKind::Bin
            | CodeKind::Skill
            | CodeKind::Service
            | CodeKind::AgentConfig
            | CodeKind::Plugin => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyScope {
    Package,
    Item,
}

/// Where an item's text lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Written in a `.toml` file (`path` is that file).
    Inline,
    /// A file of its own (`path` is that file).
    File,
}

impl Origin {
    pub fn word(self) -> &'static str {
        match self {
            Origin::Inline => "inline",
            Origin::File => "file",
        }
    }
}

/// One piece of code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeItem {
    /// Stable across revisions: `pkg:<name>/<label>` or `provider:<id>/<field>`. A pull
    /// compares items by key.
    pub key: String,
    pub kind: CodeKind,
    /// The package it belongs to (`None`: a provider the source defines in `dots.toml`).
    pub package: Option<String>,
    /// For a shared provider definition, the selected packages that use it.
    pub used_by: Vec<String>,
    /// Repo-relative path of the file that holds it.
    pub path: String,
    /// What it is within the package: `hooks.post_install`, `providers.script.install`, …
    pub label: String,
    pub origin: Origin,
    pub lines: usize,
    /// `sha256:<hex>` of the text.
    pub sha256: String,
    pub text: String,
    /// Characters in the text, path or label that a reader cannot see or a terminal acts on.
    pub hidden: Vec<dots_core::text::Hidden>,
}

/// Hidden characters in what a reader sees of an item: its text, path and label.
fn hidden_in(path: &str, label: &str, text: &str) -> Vec<dots_core::text::Hidden> {
    use dots_core::text::{scan_at, scan_name};
    let mut out = scan_name("path", path);
    out.extend(scan_name("label", label));
    out.extend(scan_at(path, text));
    out
}

pub fn hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

pub fn count_lines(text: &str) -> usize {
    text.lines().count()
}

/// The files of a source at one commit.
pub trait Files {
    /// Is there a file (not a directory) at `path`?
    fn exists(&self, path: &str) -> bool;
    /// Is it executable (git mode `100755`)?
    fn is_executable(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    /// Every file under the directory `dir`, as full paths, sorted.
    fn under(&self, dir: &str) -> Vec<String>;
}

/// What a plugin's manifest says its install runs (`review = { manifest, commands }`). The
/// review crate reads no network: the caller (which has the providers) does.
pub trait PluginManifests {
    /// The commands listed in the manifest of `package`'s plugin under provider `provider`,
    /// or why it could not be read.
    fn commands(
        &self,
        provider: &str,
        package: &Package,
        manifest: &str,
        paths: &[String],
    ) -> Result<Vec<String>, String>;
}

/// Which files of a source go into a known agent's config directory. The review crate knows
/// nothing of agents: the caller does (the built-in ones, and the ones `dots.toml` adds).
pub trait AgentFiles {
    /// Is any destination of `entry`, on any platform, inside an agent's config directory
    /// (`~/.claude`, `~/.codex`, ...) and not one of its skills (those are units)?
    fn in_agent_config(&self, entry: &FileEntry) -> bool;
}

/// A plugin whose manifest was not read: the review is not complete without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadPlugin {
    pub package: String,
    pub provider: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Collected {
    pub items: Vec<CodeItem>,
    pub unread: Vec<UnreadPlugin>,
}

const SCRIPT_FIELDS: [&str; 6] = [
    "check",
    "version",
    "latest",
    "install",
    "upgrade",
    "uninstall",
];
/// The commands of a `git` provider that builds in its clone.
const GIT_FIELDS: [&str; 3] = ["build", "check", "uninstall"];
const HOOK_EVENTS: [&str; 4] = ["pre_install", "post_install", "pre_files", "post_files"];
const PROVIDER_FIELDS: [&str; 7] = [
    "available",
    "installed",
    "version",
    "install",
    "upgrade",
    "uninstall",
    "latest",
];
const CODE_DIRS: [&str; 4] = ["bin", "hooks", "skills", "scripts"];
const SHELL_EXTS: [&str; 7] = ["sh", "bash", "zsh", "fish", "ps1", "bat", "cmd"];

fn path_hints_code(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let file = parts.pop().unwrap_or("");
    parts.iter().any(|p| CODE_DIRS.contains(p))
        || file == "SKILL.md"
        || file
            .rsplit_once('.')
            .is_some_and(|(_, e)| SHELL_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

fn join(dir: &str, rel: &str) -> String {
    let rel = rel.trim_start_matches("./");
    if dir.is_empty() {
        rel.to_string()
    } else {
        format!("{dir}/{rel}")
    }
}

fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.split('/').any(|c| c == "..")
}

struct Collector<'a> {
    files: &'a dyn Files,
    agents: Option<&'a dyn AgentFiles>,
    items: Vec<CodeItem>,
    seen: BTreeSet<String>,
}

/// Where a piece of text came from, for `Collector::push`.
struct Site<'a> {
    package: Option<&'a str>,
    used_by: &'a [String],
    /// Directory of the package (file references resolve here); `None` for repo-level text.
    dir: Option<&'a str>,
    /// The `.toml` file the text is written in.
    toml: &'a str,
}

impl Collector<'_> {
    fn push(
        &mut self,
        site: &Site,
        kind: CodeKind,
        label: &str,
        path: &str,
        origin: Origin,
        text: String,
    ) {
        let key = match site.package {
            Some(p) => format!("pkg:{p}/{label}"),
            None => format!("provider:{label}"),
        };
        if !self.seen.insert(key.clone()) {
            return;
        }
        self.items.push(CodeItem {
            key,
            kind,
            package: site.package.map(str::to_string),
            used_by: site.used_by.to_vec(),
            path: path.to_string(),
            label: label.to_string(),
            origin,
            lines: count_lines(&text),
            sha256: hash(text.as_bytes()),
            hidden: hidden_in(path, label, &text),
            text,
        });
    }

    /// Shell text as the script runner reads it: one token naming a file of the package runs
    /// that file; anything else is the text itself.
    fn shell_text(&mut self, site: &Site, kind: CodeKind, label: &str, value: &str) {
        let t = value.trim();
        if t.is_empty() {
            return;
        }
        let single = !t
            .chars()
            .any(|c| c.is_whitespace() || "|&;<>()$`\\\"'*?[]{}~#!".contains(c));
        if single
            && let Some(dir) = site.dir
            && safe_rel(t.trim_start_matches("./"))
        {
            let path = join(dir, t);
            if self.files.exists(&path)
                && let Some(bytes) = self.files.read(&path)
            {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                self.push(site, kind, label, &path, Origin::File, text);
                return;
            }
        }
        self.push(
            site,
            kind,
            label,
            site.toml,
            Origin::Inline,
            value.to_string(),
        );
    }

    /// A whole file of the package as one item.
    fn file(&mut self, site: &Site, kind: CodeKind, label: &str, path: &str) {
        let Some(bytes) = self.files.read(path) else {
            return;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let key = match site.package {
            Some(p) => format!("pkg:{p}/{label}"),
            None => format!("provider:{label}"),
        };
        if !self.seen.insert(key.clone()) {
            return;
        }
        self.items.push(CodeItem {
            key,
            kind,
            package: site.package.map(str::to_string),
            used_by: site.used_by.to_vec(),
            path: path.to_string(),
            label: label.to_string(),
            origin: Origin::File,
            lines: count_lines(&text),
            sha256: hash(&bytes),
            hidden: hidden_in(path, label, &text),
            text,
        });
    }

    fn script_fields(&mut self, site: &Site, prefix: &str, obj: &serde_json::Map<String, Value>) {
        for f in SCRIPT_FIELDS {
            if let Some(Value::String(s)) = obj.get(f) {
                self.shell_text(site, CodeKind::Script, &format!("{prefix}.{f}"), s);
            }
        }
        if let Some(Value::Object(fetch)) = obj.get("fetch") {
            self.fetch(
                site,
                &format!("{prefix}.fetch"),
                fetch.get("url").and_then(Value::as_str),
                fetch.get("sha256").and_then(Value::as_str),
            );
        }
        if let Some(Value::Object(plat)) = obj.get("platform") {
            for (k, v) in plat {
                if let Value::Object(o) = v {
                    self.script_fields(site, &format!("{prefix}.platform.{k}"), o);
                }
            }
        }
    }

    fn fetch(&mut self, site: &Site, label: &str, url: Option<&str>, sha: Option<&str>) {
        let Some(url) = url else { return };
        let text = format!("download {url}\nsha256 {}", sha.unwrap_or("(not pinned)"));
        self.push(
            site,
            CodeKind::Fetch,
            label,
            site.toml,
            Origin::Inline,
            text,
        );
    }

    /// The parts of a package-shaped JSON value (a `[platform."<key>"]` table) that run code.
    fn package_value(&mut self, site: &Site, prefix: &str, v: &Value) {
        let dot = |s: &str| {
            if prefix.is_empty() {
                s.to_string()
            } else {
                format!("{prefix}.{s}")
            }
        };
        if let Some(Value::Object(h)) = v.get("hooks") {
            for (ev, val) in h {
                if let Value::String(s) = val {
                    self.shell_text(site, CodeKind::Hook, &dot(&format!("hooks.{ev}")), s);
                }
            }
        }
        if let Some(Value::Object(sc)) = v.get("providers").and_then(|p| p.get("script")) {
            self.script_fields(site, &dot("providers.script"), sc);
        }
        if let Some(Value::Object(g)) = v.get("providers").and_then(|p| p.get("git")) {
            for f in GIT_FIELDS {
                if let Some(Value::String(s)) = g.get(f) {
                    let label = dot(&format!("providers.git.{f}"));
                    self.shell_text(site, CodeKind::Script, &label, s);
                }
            }
        }
        if let Some(Value::Array(src)) = v.get("env").and_then(|e| e.get("source")) {
            for (i, s) in src.iter().enumerate() {
                if let Value::String(s) = s {
                    self.env_source(site, &dot(&format!("env.source[{i}]")), s);
                }
            }
        }
        // Files and a service unit that only one platform adds, and its plugin.
        if let Some(dir) = site.dir {
            if let Some(Value::Array(list)) = v.get("files") {
                for e in list {
                    if let Ok(entry) = serde_json::from_value::<FileEntry>(e.clone()) {
                        file_entry(self, site, dir, &entry);
                    }
                }
            }
            if let Some(unit) = v
                .get("service")
                .and_then(|s| s.get("unit"))
                .and_then(Value::as_str)
            {
                self.service_unit(site, dir, unit);
            }
        }
        if let Some(Value::Object(p)) = v.get("providers").and_then(|p| p.get("claude-plugin")) {
            let text = |k: &str| p.get(k).and_then(Value::as_str);
            let src = p.get("source");
            let from = |k: &str| src.and_then(|s| s.get(k)).and_then(Value::as_str);
            self.claude_plugin(
                site,
                &dot("providers.claude-plugin"),
                &PluginText {
                    plugin: text("plugin"),
                    marketplace: text("marketplace"),
                    github: from("github"),
                    git_ref: from("ref"),
                    directory: from("directory"),
                },
            );
        }
    }

    /// A service unit file of the package.
    fn service_unit(&mut self, site: &Site, dir: &str, unit: &str) {
        if safe_rel(unit.trim_start_matches("./")) {
            let path = join(dir, unit);
            self.file(
                site,
                CodeKind::Service,
                &format!("service/{}", unit.trim_start_matches("./")),
                &path,
            );
        }
    }

    /// A `claude-plugin` package, as one item whose text (and so hash) holds everything that
    /// decides which plugin is installed from where.
    fn claude_plugin(&mut self, site: &Site, label: &str, p: &PluginText<'_>) {
        let plugin = p
            .plugin
            .map(str::to_string)
            .unwrap_or_else(|| format!("(the package name, `{}`)", site.package.unwrap_or("")));
        let mut text = format!("plugin: {plugin}\n");
        text.push_str(&format!(
            "marketplace: {}\n",
            p.marketplace.unwrap_or("(none)")
        ));
        match (p.github, p.directory) {
            (Some(g), _) => text.push_str(&format!(
                "source: github {g}{}\n",
                p.git_ref.map(|r| format!(" ref {r}")).unwrap_or_default()
            )),
            (None, Some(d)) => text.push_str(&format!("source: directory {d}\n")),
            (None, None) => text.push_str("source: (none)\n"),
        }
        self.push(
            site,
            CodeKind::Plugin,
            label,
            site.toml,
            Origin::Inline,
            text,
        );
    }

    fn env_source(&mut self, site: &Site, label: &str, entry: &str) {
        if let Some(dir) = site.dir
            && safe_rel(entry.trim_start_matches("./"))
            && self.files.exists(&join(dir, entry))
        {
            let path = join(dir, entry);
            self.file(site, CodeKind::EnvSource, label, &path);
            return;
        }
        // A file on the machine (`~/.cargo/env`): the path is what the source asks to source.
        self.push(
            site,
            CodeKind::EnvSource,
            label,
            site.toml,
            Origin::Inline,
            format!("source {entry}"),
        );
    }

    /// Every command string in a declarative provider's table.
    fn provider_def(&mut self, site: &Site, id: &str, table: &Value) {
        let Value::Object(o) = table else { return };
        for f in PROVIDER_FIELDS {
            if let Some(v) = o.get(f) {
                self.commands(
                    site,
                    &format!("providers.{id}.{f}"),
                    v,
                    &["parse", "review"],
                );
            }
        }
        if let Some(v) = o.get("vars") {
            self.commands(site, &format!("providers.{id}.vars"), v, &[]);
        }
    }

    fn commands(&mut self, site: &Site, label: &str, v: &Value, skip: &[&str]) {
        match v {
            Value::String(s) => {
                self.push(
                    site,
                    CodeKind::Provider,
                    label,
                    site.toml,
                    Origin::Inline,
                    s.clone(),
                );
            }
            Value::Array(a) => {
                let parts: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                if !parts.is_empty() {
                    self.push(
                        site,
                        CodeKind::Provider,
                        label,
                        site.toml,
                        Origin::Inline,
                        parts.join(" "),
                    );
                }
            }
            Value::Object(o) => {
                for (k, v) in o {
                    if !skip.contains(&k.as_str()) {
                        self.commands(site, &format!("{label}.{k}"), v, skip);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What names the plugin of a `claude-plugin` package.
struct PluginText<'a> {
    plugin: Option<&'a str>,
    marketplace: Option<&'a str>,
    github: Option<&'a str>,
    git_ref: Option<&'a str>,
    directory: Option<&'a str>,
}

/// The package's directory, repo-relative with `/` separators.
pub fn package_dir(repo: &Repo, pkg: &Package) -> String {
    if !pkg.rel.is_empty() {
        return pkg.rel.clone();
    }
    let rel = pkg.dir.strip_prefix(&repo.root).unwrap_or(&pkg.dir);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every piece of code the packages `names` of `repo` will run or install.
pub fn collect(
    repo: &Repo,
    names: &BTreeSet<String>,
    files: &dyn Files,
    plugins: Option<&dyn PluginManifests>,
    agents: Option<&dyn AgentFiles>,
) -> Collected {
    let mut c = Collector {
        files,
        agents,
        items: Vec::new(),
        seen: BTreeSet::new(),
    };
    let mut unread = Vec::new();
    // Shared provider definitions: who uses each.
    let mut shared: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for name in names {
        let Some(pkg) = repo.packages.get(name) else {
            continue;
        };
        let dir = package_dir(repo, pkg);
        let toml = join(&dir, "package.toml");
        let site = Site {
            package: Some(name),
            used_by: &[],
            dir: Some(&dir),
            toml: &toml,
        };

        // Hooks.
        let hooks = [
            ("pre_install", &pkg.hooks.pre_install),
            ("post_install", &pkg.hooks.post_install),
            ("pre_files", &pkg.hooks.pre_files),
            ("post_files", &pkg.hooks.post_files),
        ];
        debug_assert!(hooks.iter().all(|(e, _)| HOOK_EVENTS.contains(e)));
        for (ev, text) in hooks {
            if let Some(t) = text {
                c.shell_text(&site, CodeKind::Hook, &format!("hooks.{ev}"), t);
            }
        }

        // Providers.
        for cfg in pkg.providers.values() {
            match cfg {
                ProviderConfig::Script(s) => {
                    let fields = [
                        ("check", &s.check),
                        ("version", &s.version),
                        ("latest", &s.latest),
                        ("install", &s.install),
                        ("upgrade", &s.upgrade),
                        ("uninstall", &s.uninstall),
                    ];
                    for (f, v) in fields {
                        if let Some(t) = v {
                            c.shell_text(
                                &site,
                                CodeKind::Script,
                                &format!("providers.script.{f}"),
                                t,
                            );
                        }
                    }
                    if let Some(fetch) = &s.fetch {
                        c.fetch(
                            &site,
                            "providers.script.fetch",
                            fetch.url.as_deref(),
                            fetch.sha256.as_deref(),
                        );
                    }
                    for (k, v) in &s.platform {
                        if let Value::Object(o) = v {
                            c.script_fields(&site, &format!("providers.script.platform.{k}"), o);
                        }
                    }
                }
                ProviderConfig::Git(g) => {
                    let fields = [
                        ("build", &g.build),
                        ("check", &g.check),
                        ("uninstall", &g.uninstall),
                    ];
                    for (f, v) in fields {
                        if let Some(t) = v {
                            c.shell_text(&site, CodeKind::Script, &format!("providers.git.{f}"), t);
                        }
                    }
                }
                ProviderConfig::ClaudePlugin(p) => {
                    let (github, git_ref, directory) = match &p.source {
                        Some(src) => (
                            src.github.as_deref(),
                            src.git_ref.as_deref(),
                            src.directory.as_deref(),
                        ),
                        None => (None, None, None),
                    };
                    c.claude_plugin(
                        &site,
                        "providers.claude-plugin",
                        &PluginText {
                            plugin: p.plugin.as_deref(),
                            marketplace: p.marketplace.as_deref(),
                            github,
                            git_ref,
                            directory,
                        },
                    );
                }
                ProviderConfig::Custom { id, .. } => {
                    shared.entry(id.clone()).or_default().push(name.clone());
                }
                _ => {}
            }
        }
        for (id, table) in &pkg.provider_defs {
            // A package-scoped definition's commands belong to this package.
            c.provider_def(&site, id, table);
        }

        // Platform tables.
        for (key, v) in &pkg.platform {
            c.package_value(&site, &format!("platform.{key}"), v);
        }

        // Env sources.
        for (i, s) in pkg.env.source.iter().enumerate() {
            c.env_source(&site, &format!("env.source[{i}]"), s);
        }

        // Manual action checks.
        for m in &pkg.manual {
            if let Some(check) = &m.check {
                let md = m
                    .path
                    .strip_prefix(&repo.root)
                    .map(|p| {
                        p.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_else(|_| toml.clone());
                let site = Site {
                    package: Some(name),
                    used_by: &[],
                    dir: Some(&dir),
                    toml: &md,
                };
                c.shell_text(
                    &site,
                    CodeKind::Check,
                    &format!("manual/{}.check", m.id),
                    check,
                );
            }
        }

        // Service unit.
        if let Some(unit) = pkg.service.as_ref().and_then(|s| s.unit.as_deref()) {
            c.service_unit(&site, &dir, unit);
        }

        // Deployed files that are code, and render-time executables.
        for entry in &pkg.files {
            file_entry(&mut c, &site, &dir, entry);
        }

        // Plugin manifests.
        for (provider, cfg) in &pkg.providers {
            let ProviderConfig::Custom { id, .. } = cfg else {
                continue;
            };
            let def = repo
                .manifest
                .providers
                .get(id)
                .or_else(|| pkg.provider_defs.get(id));
            let Some((manifest, paths)) = def.and_then(review_of) else {
                continue;
            };
            match plugins {
                None => unread.push(UnreadPlugin {
                    package: name.clone(),
                    provider: provider.clone(),
                    reason: "plugin manifests are not read in this mode".into(),
                }),
                Some(r) => match r.commands(id, pkg, &manifest, &paths) {
                    Ok(cmds) => {
                        for (i, cmd) in cmds.into_iter().enumerate() {
                            c.push(
                                &site,
                                CodeKind::Build,
                                &format!("build.{id}.{i}"),
                                &toml,
                                Origin::Inline,
                                cmd,
                            );
                        }
                    }
                    Err(reason) => unread.push(UnreadPlugin {
                        package: name.clone(),
                        provider: provider.clone(),
                        reason,
                    }),
                },
            }
        }
    }

    // Provider definitions in `dots.toml` that selected packages use.
    for (id, users) in shared {
        if let Some(table) = repo.manifest.providers.get(&id) {
            let site = Site {
                package: None,
                used_by: &users,
                dir: None,
                toml: "dots.toml",
            };
            c.provider_def(&site, &id, table);
        }
    }

    Collected {
        items: c.items,
        unread,
    }
}

/// `review = { manifest, commands }` of a provider definition.
fn review_of(def: &Value) -> Option<(String, Vec<String>)> {
    let r = def.get("review")?;
    let manifest = r.get("manifest")?.as_str()?.to_string();
    let cmds = match r.get("commands")? {
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        Value::String(s) => vec![s.clone()],
        _ => return None,
    };
    Some((manifest, cmds))
}

/// The `src` and `layers` a platform table of a `[[files]]` entry names.
fn platform_sources(v: &Value, out: &mut Vec<String>) {
    let Value::Object(m) = v else { return };
    if let Some(Value::String(s)) = m.get("src") {
        out.push(s.clone());
    }
    match m.get("layers") {
        Some(Value::Array(list)) => {
            for l in list {
                match l {
                    Value::String(s) => out.push(s.clone()),
                    Value::Object(o) => {
                        out.extend(o.get("src").and_then(Value::as_str).map(str::to_string))
                    }
                    _ => {}
                }
            }
        }
        Some(Value::Object(o)) => {
            out.extend(o.get("dir").and_then(Value::as_str).map(str::to_string))
        }
        _ => {}
    }
}

fn file_entry(c: &mut Collector, site: &Site, dir: &str, entry: &FileEntry) {
    let render = matches!(entry.mode.as_deref(), Some("render" | "fragment"));
    let mut candidates: Vec<String> = Vec::new();
    match &entry.layers {
        Some(Layers::List(list)) => {
            for l in list {
                let p = match l {
                    Layer::Path(p) => p,
                    Layer::Conditional { src, .. } => src,
                };
                candidates.push(p.clone());
            }
        }
        Some(Layers::Auto { dir: d, .. }) => candidates.push(d.clone()),
        None => {}
    }
    if let Some(src) = &entry.src {
        candidates.push(src.clone());
    }
    // A `[files.platform.<key>]` table of the entry can name other sources and layers.
    for table in entry.platform.values() {
        platform_sources(table, &mut candidates);
    }
    for cand in candidates {
        let rel = cand.trim_start_matches("./").trim_end_matches('/');
        if !safe_rel(rel) {
            continue;
        }
        let path = join(dir, rel);
        let mut found = c.files.under(&path);
        if c.files.exists(&path) {
            found.push(path.clone());
        }
        for f in found {
            let exec = c.files.is_executable(&f);
            let name = f
                .strip_prefix(dir)
                .unwrap_or(&f)
                .trim_start_matches('/')
                .to_string();
            if render && exec {
                c.file(site, CodeKind::Render, &format!("files/{name}"), &f);
            } else if c.agents.is_some_and(|a| a.in_agent_config(entry)) {
                c.file(site, CodeKind::AgentConfig, &format!("files/{name}"), &f);
            } else if exec || path_hints_code(&f) {
                c.file(site, CodeKind::Bin, &format!("files/{name}"), &f);
            }
        }
    }
}

/// Packages of `repo` reachable from the bundles and packages asked for: bundle `include`s and
/// members, and each package's `requires`. Names that do not exist are returned apart.
pub fn expand(
    repo: &Repo,
    bundles: &[String],
    packages: &[String],
) -> (BTreeSet<String>, Vec<String>) {
    let mut pkgs: BTreeSet<String> = BTreeSet::new();
    let mut missing = Vec::new();
    let mut seen_bundles: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = bundles.to_vec();
    while let Some(b) = queue.pop() {
        if !seen_bundles.insert(b.clone()) {
            continue;
        }
        match repo.bundles.get(&b) {
            Some(bundle) => {
                queue.extend(bundle.include.iter().cloned());
                for m in &bundle.packages {
                    pkgs.insert(m.name().to_string());
                }
            }
            None => missing.push(format!("bundle:{b}")),
        }
    }
    pkgs.extend(packages.iter().cloned());
    // Dependencies inside the source.
    let mut work: Vec<String> = pkgs.iter().cloned().collect();
    while let Some(n) = work.pop() {
        let Some(p) = repo.packages.get(&n) else {
            continue;
        };
        for r in &p.requires {
            let rn = r.name().to_string();
            if repo.packages.contains_key(&rn) && pkgs.insert(rn.clone()) {
                work.push(rn);
            }
        }
    }
    let (known, gone): (BTreeSet<String>, Vec<String>) = {
        let mut known = BTreeSet::new();
        let mut gone = Vec::new();
        for n in pkgs {
            if repo.packages.contains_key(&n) {
                known.insert(n);
            } else {
                gone.push(format!("pkg:{n}"));
            }
        }
        (known, gone)
    };
    missing.extend(gone);
    (known, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adding a kind stops this compiling until `CodeKind::ALL` (and so the docs test) knows it.
    #[test]
    fn all_names_every_kind() {
        for k in CodeKind::ALL {
            match k {
                CodeKind::Script
                | CodeKind::Fetch
                | CodeKind::Hook
                | CodeKind::Check
                | CodeKind::Provider
                | CodeKind::Build
                | CodeKind::EnvSource
                | CodeKind::Render
                | CodeKind::Bin
                | CodeKind::Skill
                | CodeKind::Service
                | CodeKind::AgentConfig
                | CodeKind::Plugin => {}
            }
        }
    }

    #[test]
    fn package_dir_is_the_real_nested_directory() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("packages/dev/rust/fd");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(d.path().join("dots.toml"), "schema = 1\n").unwrap();
        std::fs::write(dir.join("package.toml"), "schema = 1\nname = \"fd\"\n").unwrap();
        let repo = Repo::load(d.path()).unwrap().value;
        let pkg = &repo.packages["fd"];
        assert_eq!(package_dir(&repo, pkg), "packages/dev/rust/fd");
        assert_eq!(
            join(&package_dir(&repo, pkg), "package.toml"),
            "packages/dev/rust/fd/package.toml"
        );
    }
}
