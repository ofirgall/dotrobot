//! User-defined declarative providers (`dots.toml` `[providers.<id>]`, ARCHITECTURE
//! section 5.4; spec `provider-contract` "User-defined providers"): go, gem, pipx, nix-env and
//! anything else without writing Rust.
//!
//! Keys: `available`, `bootstrap`, `installed` (`cmd` + `parse`), `version`, `install`,
//! `upgrade`, `uninstall`, `latest`, `batch`, `lock`, `vars`, `review`. `install`, `upgrade`,
//! `uninstall` and `latest` are one command line, or a table keyed by source kind (`github`,
//! `local`, ..., `default`). Commands run through `/bin/sh -c` for `available`, `installed` and `version`.
//! `install` is split into an argv when it is a plain command line (so `plan` shows exactly
//! `go install github.com/x/y@latest`) and wrapped in `/bin/sh -c` only when it uses shell
//! syntax.
//!
//! Placeholders (`{name}`, `{source}`, `{version}`, `{version|latest}`, `{bin}`, `{names}`,
//! and the facts `{os}`, `{arch}`, `{distro}`, `{home}`, `{user}`, `{hostname}`) are filled from
//! the spec and the facts. Anything else in braces (an awk body, for one) is left alone.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use dots_facts::Facts;
use serde_json::Value;

use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// How to read the output of the `installed` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parse {
    /// One package per line: `name` or `name<whitespace>version`.
    Lines,
    /// `json:<path>`: a dotted path (empty or `.` for the root) to an array or an object.
    /// Arrays hold names or `{name, version}` objects; objects map name to a version string
    /// or to an object with `version`.
    Json(String),
    /// `json:<path>.{id: <p>, version: <p>, source: <p>, enabled: <p>}`: the path (with `[]`
    /// segments that flatten arrays) leads to the items; each field is a dotted path inside an
    /// item. `id` (or `name`) is required; `enabled` is accepted and does not change the
    /// result: a plugin that is installed but disabled is still installed (`ok`, not `missing`).
    JsonProj(String, Vec<(String, String)>),
    /// `regex:<re>`: applied to every line, with named groups `name` and `version` (or group 1
    /// and group 2).
    Regex(String),
}

impl Parse {
    pub fn parse_mode(s: &str) -> Result<Parse> {
        match s.trim() {
            "lines" => Ok(Parse::Lines),
            t if t.starts_with("json:") => parse_json_mode(&t["json:".len()..]),
            t if t.starts_with("regex:") => {
                let re = &t["regex:".len()..];
                regex::Regex::new(re).map_err(|e| {
                    ProviderError::Other(format!("invalid parse regex `{re}`: {e}"))
                })?;
                Ok(Parse::Regex(re.to_string()))
            }
            other => Err(ProviderError::Other(format!(
                "unknown parse mode `{other}` (want lines, json:<path> or regex:<re>)"
            ))),
        }
    }
}

fn parse_json_mode(rest: &str) -> Result<Parse> {
    let rest = rest.trim();
    let Some(body) = rest.strip_suffix('}') else {
        return Ok(Parse::Json(rest.to_string()));
    };
    let open = rest
        .rfind(".{")
        .map(|i| (i, i + 2))
        .or_else(|| rest.starts_with('{').then_some((0, 1)))
        .ok_or_else(|| ProviderError::Other(format!("invalid json projection `{rest}`")))?;
    let path = rest[..open.0].to_string();
    let inner = &body[open.1..];
    let mut fields = Vec::new();
    for part in inner.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once(':').ok_or_else(|| {
            ProviderError::Other(format!("json projection field `{part}` needs `name: path`"))
        })?;
        let k = k.trim();
        if !matches!(k, "id" | "name" | "version" | "source" | "enabled") {
            return Err(ProviderError::Other(format!(
                "unknown json projection field `{k}` (want id, version, source or enabled)"
            )));
        }
        fields.push((k.to_string(), v.trim().to_string()));
    }
    if !fields.iter().any(|(k, _)| k == "id" || k == "name") {
        return Err(ProviderError::Other(
            "a json projection needs an `id` field".into(),
        ));
    }
    Ok(Parse::JsonProj(path, fields))
}

/// A command line, or one per source kind (`github`, `local`, ...; `default` for the rest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmdTable {
    One(String),
    ByKind(BTreeMap<String, String>),
}

impl CmdTable {
    fn from_value(key: &str, v: &Value) -> std::result::Result<CmdTable, String> {
        match v {
            Value::String(s) => Ok(CmdTable::One(s.clone())),
            Value::Object(o) if !o.is_empty() => {
                let mut m = BTreeMap::new();
                for (k, v) in o {
                    let s = v
                        .as_str()
                        .ok_or_else(|| format!("`{key}.{k}` must be a string"))?;
                    m.insert(k.clone(), s.to_string());
                }
                Ok(CmdTable::ByKind(m))
            }
            _ => Err(format!(
                "`{key}` must be a command string or a table of them keyed by source kind"
            )),
        }
    }

    fn lines(&self) -> Vec<&str> {
        match self {
            CmdTable::One(s) => vec![s],
            CmdTable::ByKind(m) => m.values().map(String::as_str).collect(),
        }
    }

    /// The line for a source of `kind`: its own key, else `default`, else `github` (a name
    /// with no source is a bare `owner/repo`).
    fn pick(&self, kind: &str) -> Option<&str> {
        match self {
            CmdTable::One(s) => Some(s),
            CmdTable::ByKind(m) => m
                .get(kind)
                .or_else(|| m.get("default"))
                .or_else(|| (kind == "default").then(|| m.get("github")).flatten())
                .map(String::as_str),
        }
    }

    fn is_table(&self) -> bool {
        matches!(self, CmdTable::ByKind(_))
    }

    fn mentions(&self, needle: &str) -> bool {
        self.lines().iter().any(|l| l.contains(needle))
    }
}

/// `review = { manifest, commands }`: the file in the plugin's source that lists the commands
/// installing it will run, and where in it they are (`build[].command`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewDef {
    pub manifest: String,
    pub commands: Vec<String>,
}

/// A `[providers.<id>]` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomDef {
    pub id: String,
    /// Command that succeeds when the backend is usable (`command -v go`).
    pub available: Option<String>,
    /// Package that provides the backend; availability becomes `Bootstrap` when
    /// `available` fails.
    pub bootstrap: Option<String>,
    /// Command listing installed packages.
    pub installed_cmd: String,
    pub parse: Parse,
    /// Per-package version command, used for entries whose listing carries no version.
    pub version: Option<String>,
    pub install: CmdTable,
    pub upgrade: Option<CmdTable>,
    pub uninstall: Option<CmdTable>,
    /// Prints the latest version (first word of the first line) of one package.
    pub latest: Option<CmdTable>,
    /// Path variables the provider fills for its packages (`dst = "{plugin_config}/x"`): a
    /// command each, run with the package's placeholders.
    pub vars: BTreeMap<String, String>,
    pub review: Option<ReviewDef>,
    /// Instances sharing a lock never run at the same time.
    pub lock: Option<String>,
    /// One action for all ops; `install` must then contain `{names}`.
    pub batch: bool,
    /// The shell the command lines run in: `bash`, `sh` or `pwsh`. Default: `/bin/sh` on unix,
    /// PowerShell on Windows. A repo that wants bash on Windows (Git Bash) says so here.
    pub shell: Option<String>,
}

impl CustomDef {
    /// Read a table as written in `dots.toml` (as JSON).
    pub fn from_json(id: &str, table: &Value) -> Result<CustomDef> {
        let err = |m: String| ProviderError::Other(format!("providers.{id}: {m}"));
        let obj = table
            .as_object()
            .ok_or_else(|| err("must be a table".into()))?;
        const KEYS: &[&str] = &[
            "available",
            "bootstrap",
            "installed",
            "version",
            "install",
            "batch",
            "shell",
            "upgrade",
            "uninstall",
            "latest",
            "vars",
            "review",
            "lock",
        ];
        if let Some(k) = obj.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(err(format!("unknown key `{k}`")));
        }
        let text = |k: &str| -> Result<Option<String>> {
            match obj.get(k) {
                None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(err(format!("`{k}` must be a string"))),
            }
        };
        let table = |k: &str| -> Result<Option<CmdTable>> {
            obj.get(k)
                .map(|v| CmdTable::from_value(k, v).map_err(err))
                .transpose()
        };
        let install = table("install")?.ok_or_else(|| err("`install` is required".into()))?;
        let upgrade = table("upgrade")?;
        let (installed_cmd, parse) = match obj.get("installed") {
            None => return Err(err("`installed` is required".into())),
            Some(Value::String(s)) => (s.clone(), Parse::Lines),
            Some(Value::Object(o)) => {
                let cmd = o
                    .get("cmd")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("`installed.cmd` is required".into()))?;
                let parse = match o.get("parse").and_then(Value::as_str) {
                    Some(p) => Parse::parse_mode(p)?,
                    None => Parse::Lines,
                };
                (cmd.to_string(), parse)
            }
            Some(_) => return Err(err("`installed` must be a string or a table".into())),
        };
        let batch = match obj.get("batch") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(err("`batch` must be a boolean".into())),
        };
        if batch
            && (install.is_table()
                || upgrade.as_ref().is_some_and(CmdTable::is_table)
                || !install.mentions("{names}")
                || upgrade.as_ref().is_some_and(|u| !u.mentions("{names}")))
        {
            return Err(err("`batch = true` needs `{names}` in `install`".into()));
        }
        let mut vars = BTreeMap::new();
        match obj.get("vars") {
            None => {}
            Some(Value::Object(o)) => {
                for (k, v) in o {
                    let c = v
                        .as_str()
                        .ok_or_else(|| err(format!("`vars.{k}` must be a command string")))?;
                    vars.insert(k.clone(), c.to_string());
                }
            }
            Some(_) => return Err(err("`vars` must be a table of commands".into())),
        }
        let review = match obj.get("review") {
            None => None,
            Some(Value::Object(o)) => {
                let manifest = o
                    .get("manifest")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("`review.manifest` is required".into()))?
                    .to_string();
                let commands = o
                    .get("commands")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|c| c.as_str().map(String::from))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(|| err("`review.commands` is required".into()))?
                    .ok_or_else(|| err("`review.commands` must be strings".into()))?;
                Some(ReviewDef { manifest, commands })
            }
            Some(_) => return Err(err("`review` must be a table".into())),
        };
        let shell = text("shell")?;
        if let Some(s) = &shell
            && !matches!(s.as_str(), "bash" | "sh" | "pwsh")
        {
            return Err(err(format!("unknown shell `{s}` (want bash, sh or pwsh)")));
        }
        Ok(CustomDef {
            id: id.to_string(),
            shell,
            available: text("available")?,
            bootstrap: text("bootstrap")?,
            installed_cmd,
            parse,
            version: text("version")?,
            install,
            upgrade,
            uninstall: table("uninstall")?,
            latest: table("latest")?,
            vars,
            review,
            lock: text("lock")?,
            batch,
        })
    }
}

/// What `{source}` (and each entry of `{names}`) stands for: the `source` key of the package's
/// `[providers.<id>]` block (it reaches the spec as the `source` option), else the spec-level
/// source, else the native name.
fn source_of(spec: &Spec) -> &str {
    explicit_source(spec).unwrap_or(&spec.name)
}

/// The source the package declared, if it did.
fn explicit_source(spec: &Spec) -> Option<&str> {
    spec.get("source").or(spec.source.as_deref())
}

/// `(kind, rest)` of a source: `local:~/p/x` is `("local", "~/p/x")`, a url is `("url", url)`,
/// and a bare `owner/repo` is `("github", ...)`.
pub fn split_source(src: &str) -> (String, String) {
    if src.starts_with("http://") || src.starts_with("https://") {
        return ("url".into(), src.into());
    }
    if let Some((k, rest)) = src.split_once(':')
        && k.len() > 1
        && k.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return (k.into(), rest.into());
    }
    ("github".into(), src.into())
}

/// The source kind a command table is keyed by: `default` when the package has no source.
fn kind_of(spec: &Spec) -> String {
    explicit_source(spec).map_or_else(|| "default".to_string(), |s| split_source(s).0)
}

fn apply_filter(v: &str, filter: &str, vars: &BTreeMap<&str, String>) -> String {
    match filter.trim() {
        "repo" => v.splitn(3, '/').take(2).collect::<Vec<_>>().join("/"),
        "base" => v.rsplit('/').next().unwrap_or(v).to_string(),
        "kind" => vars.get("_kind").cloned().unwrap_or_default(),
        "path" => match v.strip_prefix("~/") {
            Some(rest) => format!("{}/{rest}", vars.get("home").cloned().unwrap_or_default()),
            None => v.to_string(),
        },
        f => match f.strip_prefix("strip:") {
            Some(p) => v.strip_prefix(p).unwrap_or(v).to_string(),
            None => v.to_string(),
        },
    }
}

/// Fill placeholders: `{key}`, `{version|default}`, `{key|filter|filter}` (`repo`, `base`,
/// `kind`, `path`, `strip:<prefix>`) and `{key:prefix}` (the prefix and the value, or nothing
/// when the value is empty or unknown: `{version:--ref }`).
fn expand(tpl: &str, vars: &BTreeMap<&str, String>, version: Option<&str>) -> Result<String> {
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let body = &after[..j];
        let known = |k: &str| k == "version" || vars.contains_key(k);
        // `{key:prefix}`
        if let Some((k, prefix)) = body.split_once(':')
            && !k.contains('|')
            && known(k.trim())
        {
            let k = k.trim();
            let value = if k == "version" {
                version.map(String::from)
            } else {
                vars.get(k).cloned()
            };
            if let Some(v) = value.filter(|v| !v.is_empty()) {
                out.push_str(prefix);
                out.push_str(&v);
            }
            rest = &after[j + 1..];
            continue;
        }
        let mut parts = body.split('|');
        let key = parts.next().unwrap_or_default().trim();
        let value = if key == "version" {
            let default = parts.next().map(str::trim);
            match (version, default) {
                (Some(v), _) => Some(v.to_string()),
                (None, Some(d)) => Some(d.to_string()),
                (None, None) => {
                    return Err(ProviderError::Other(format!(
                        "`{tpl}` needs a version, but none was given (use `{{version|latest}}` to default)"
                    )));
                }
            }
        } else {
            vars.get(key)
                .map(|v| parts.fold(v.clone(), |acc, f| apply_filter(&acc, f, vars)))
        };
        match value {
            Some(v) => {
                out.push_str(&v);
                rest = &after[j + 1..];
            }
            None => {
                // Not ours: keep the brace and move on.
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// A plain command line becomes an argv; anything with shell syntax runs under `sh -c`.
fn to_argv(line: &str, shell: Option<&str>) -> Vec<String> {
    let shelly = |c: char| "|&;<>()$`\\\"'*?[]{}~#!\n".contains(c);
    if line.chars().any(shelly) {
        let (sh, flags) = crate::script::shell_command(shell);
        let mut v = vec![sh.to_string_lossy().into_owned()];
        v.extend(flags.iter().map(|f| f.to_string()));
        v.push(line.to_string());
        v
    } else {
        line.split_whitespace().map(String::from).collect()
    }
}

pub struct CustomProvider {
    def: CustomDef,
    id: &'static str,
    facts: Facts,
    /// The context `available` is probed with when the resolver asks (it has no context of its
    /// own), and the answer, remembered for the run.
    probe: Option<Ctx>,
    probed: std::sync::Mutex<Option<Availability>>,
    /// `scripts = "deny"`: refuse a plugin whose manifest lists any command.
    scripts_deny: bool,
}

impl CustomProvider {
    /// The provider id comes from user config, so it is leaked once per provider to satisfy
    /// `Provider::id() -> &'static str`; providers live for the whole run.
    pub fn new(def: CustomDef, facts: &Facts) -> Self {
        let id: &'static str = Box::leak(def.id.clone().into_boxed_str());
        CustomProvider {
            def,
            id,
            facts: facts.clone(),
            probe: None,
            probed: std::sync::Mutex::new(None),
            scripts_deny: false,
        }
    }

    /// Let [`Provider::availability`] run the `available` command with `ctx` (its `PATH` and
    /// runner), so plan-time resolution sees the real answer: `Ready`, `Bootstrap` (the tool
    /// comes from another package in the same run) or `Unsupported`. Without it, only what the
    /// caller recorded in the facts counts.
    pub fn with_probe(mut self, ctx: Ctx) -> Self {
        self.probe = Some(ctx);
        self
    }

    /// `scripts = "deny"`: an install or upgrade of a plugin whose `review` manifest lists any
    /// command is refused (before anything runs).
    pub fn with_scripts_deny(mut self, deny: bool) -> Self {
        self.scripts_deny = deny;
        self
    }

    /// The provider's declaration.
    pub fn def(&self) -> &CustomDef {
        &self.def
    }

    /// The probed availability, run once per provider.
    fn probed_availability(&self, ctx: &Ctx) -> Availability {
        if let Ok(g) = self.probed.lock()
            && let Some(a) = g.as_ref()
        {
            return a.clone();
        }
        let a = self.availability_in(ctx, &self.facts);
        if let Ok(mut g) = self.probed.lock() {
            *g = Some(a.clone());
        }
        a
    }

    fn fact_vars(&self) -> BTreeMap<&'static str, String> {
        let f = &self.facts;
        BTreeMap::from([
            ("os", f.os.clone()),
            ("arch", f.arch.clone()),
            ("distro", f.distro.clone().unwrap_or_default()),
            ("home", f.home.clone()),
            ("user", f.user.clone()),
            ("hostname", f.hostname.clone()),
        ])
    }

    /// The placeholders of one package. `{source}` is the whole source, unless the command came
    /// from a table keyed by source kind: then the kind's prefix (`local:`) is dropped.
    fn op_vars(&self, spec: &Spec, by_kind: bool) -> BTreeMap<&'static str, String> {
        let mut v = self.fact_vars();
        // `name` is the provider-native name (the block's `name`, else the package's).
        v.insert("name", spec.name.clone());
        v.insert("bin", spec.name.clone());
        let source = source_of(spec);
        let (kind, rest) = match explicit_source(spec) {
            Some(s) => split_source(s),
            None => ("default".to_string(), source.to_string()),
        };
        v.insert("source", if by_kind { rest } else { source.to_string() });
        v.insert("_kind", kind);
        v
    }

    /// The line of `table` for `spec`'s source kind, with its placeholders.
    fn pick<'a>(
        &self,
        table: &'a CmdTable,
        spec: &Spec,
        what: &str,
    ) -> Result<(&'a str, BTreeMap<&'static str, String>)> {
        let kind = kind_of(spec);
        let line = table.pick(&kind).ok_or_else(|| {
            ProviderError::Other(format!(
                "`{}` has no `{what}` command for a `{kind}` source (it has: {})",
                self.def.id,
                match table {
                    CmdTable::ByKind(m) => m.keys().cloned().collect::<Vec<_>>().join(", "),
                    CmdTable::One(_) => String::new(),
                }
            ))
        })?;
        Ok((line, self.op_vars(spec, table.is_table())))
    }

    /// The version an op installs: its own, else the `version` of the package's provider block
    /// (a rev to pin to). `latest` means none.
    fn wanted_version(op: &Op) -> Option<String> {
        op.version
            .clone()
            .or_else(|| op.spec.get("version").map(String::from))
            .filter(|v| v != "latest")
    }

    /// The value of provider variable `name` (`vars.<name>`) for one package, `None` when the
    /// provider has no such variable. The command runs with the package's placeholders; its
    /// output (trimmed) is the value.
    pub fn resolve_var(&self, ctx: &Ctx, spec: &Spec, name: &str) -> Result<Option<String>> {
        let Some(tpl) = self.def.vars.get(name) else {
            return Ok(None);
        };
        let line = expand(tpl, &self.op_vars(spec, true), None)?;
        let out = ctx.runner.run(&self.sh(ctx, &line))?;
        let v = out.stdout.trim();
        if !out.success() || v.is_empty() {
            return Err(ProviderError::Other(format!(
                "`{}` variable `{name}` of `{}` has no value yet (is it installed?)",
                self.def.id, spec.name
            )));
        }
        Ok(Some(v.to_string()))
    }

    /// The commands installing `spec` at `rev` will run, read from the plugin's manifest
    /// (`review = { manifest, commands }`) before anything is installed. A `local:` source reads
    /// the file; a `github` one downloads it at the rev (the default branch when none). No
    /// `review` in the declaration, or a local plugin without a manifest, lists none.
    pub fn review(&self, ctx: &Ctx, spec: &Spec, rev: Option<&str>) -> Result<Vec<String>> {
        let Some(r) = &self.def.review else {
            return Ok(Vec::new());
        };
        let (kind, rest) = split_source(source_of(spec));
        let text = match kind.as_str() {
            "local" => {
                let dir = match rest.strip_prefix("~/") {
                    Some(t) => ctx.home.join(t),
                    None => PathBuf::from(&rest),
                };
                match fs::read_to_string(dir.join(&r.manifest)) {
                    Ok(t) => t,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(e) => {
                        return Err(ProviderError::Other(format!(
                            "cannot read {}: {e}",
                            dir.join(&r.manifest).display()
                        )));
                    }
                }
            }
            "github" => {
                let mut it = rest.splitn(3, '/');
                let (owner, repo) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                let sub = it.next().map(|s| format!("{s}/")).unwrap_or_default();
                let url = format!(
                    "https://raw.githubusercontent.com/{owner}/{repo}/{}/{sub}{}",
                    rev.unwrap_or("HEAD"),
                    r.manifest
                );
                let bytes = ctx.fetcher.fetch(&url)?;
                String::from_utf8_lossy(&bytes).into_owned()
            }
            other => {
                return Err(ProviderError::Other(format!(
                    "cannot read the manifest of a `{other}` source"
                )));
            }
        };
        let doc: Value = toml_edit::de::from_str(&text)
            .map_err(|e| ProviderError::Other(format!("{} is not valid TOML: {e}", r.manifest)))?;
        let mut found = Vec::new();
        for path in &r.commands {
            let Ok(nodes) = walk(&doc, &segments(path)) else {
                continue;
            };
            for n in nodes {
                match n {
                    Value::String(c) => found.push(c.clone()),
                    Value::Array(a) => {
                        let parts: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                        if !parts.is_empty() {
                            found.push(parts.join(" "));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(found)
    }

    /// The shell the command lines run in (`shell` in the declaration).
    fn sh_path(&self) -> PathBuf {
        crate::script::shell_command(self.def.shell.as_deref()).0
    }

    fn sh(&self, ctx: &Ctx, line: &str) -> Cmd {
        let (sh, flags) = crate::script::shell_command(self.def.shell.as_deref());
        Cmd::new(sh)
            .args(flags.iter().copied())
            .arg(line)
            .envs(&ctx.env)
    }

    fn log_path(&self, ctx: &Ctx, action: &Action) -> PathBuf {
        let who = match (self.def.batch, action.ops.as_slice()) {
            (false, [op]) => op.spec.name.replace(['/', '\\'], "_"),
            _ => self.id.to_string(),
        };
        let what = match action.kind {
            OpKind::Install => "install",
            OpKind::Upgrade => "upgrade",
            OpKind::Remove => "uninstall",
            _ => "action",
        };
        ctx.log_dir.join(format!("{who}.{what}.log"))
    }

    /// The command table an install or upgrade op uses (an upgrade without its own `upgrade`
    /// installs again).
    fn table_for(&self, kind: OpKind) -> &CmdTable {
        match kind {
            OpKind::Upgrade => self.def.upgrade.as_ref().unwrap_or(&self.def.install),
            _ => &self.def.install,
        }
    }

    fn parse_installed(&self, stdout: &str) -> Result<Vec<Entry>> {
        let mut found: Vec<Entry> = Vec::new();
        let entry = |name: String, version: Option<String>| Entry {
            name,
            version,
            source: None,
        };
        match &self.def.parse {
            Parse::Lines => {
                for l in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let mut it = l.split_whitespace();
                    let name = it.next().unwrap_or_default().to_string();
                    found.push(entry(name, it.next().map(String::from)));
                }
            }
            Parse::Regex(re) => {
                let re = regex::Regex::new(re)
                    .map_err(|e| ProviderError::Other(format!("invalid regex: {e}")))?;
                let named = re.capture_names().flatten().any(|n| n == "name");
                for line in stdout.lines() {
                    if let Some(c) = re.captures(line) {
                        let (n, v) = if named {
                            (c.name("name"), c.name("version"))
                        } else {
                            (c.get(1), c.get(2))
                        };
                        if let Some(n) = n {
                            found.push(entry(
                                n.as_str().to_string(),
                                v.map(|m| m.as_str().to_string()),
                            ));
                        }
                    }
                }
            }
            Parse::Json(path) | Parse::JsonProj(path, _) => {
                let root: Value = serde_json::from_str(stdout).map_err(|e| {
                    ProviderError::Other(format!("`{}` printed invalid JSON: {e}", self.def.id))
                })?;
                let segs = segments(path);
                let flattened = segs.iter().any(|s| s.1);
                let nodes = walk(&root, &segs).map_err(|seg| {
                    ProviderError::Other(format!("json path `{path}`: no `{seg}` in output"))
                })?;
                if let Parse::JsonProj(_, fields) = &self.def.parse {
                    // The nodes are the items (an array reached without `[]` is its items).
                    let items: Vec<&Value> = nodes
                        .into_iter()
                        .flat_map(|n| match n {
                            Value::Array(a) if !flattened => a.iter().collect(),
                            other => vec![other],
                        })
                        .collect();
                    let field = |item: &Value, key: &str| -> Option<Value> {
                        let p = fields.iter().find(|(k, _)| k == key)?;
                        let mut cur = item;
                        for seg in p.1.split('.').filter(|s| !s.is_empty()) {
                            cur = cur.get(seg)?;
                        }
                        Some(cur.clone())
                    };
                    let text = |v: Option<Value>| match v {
                        Some(Value::String(s)) if !s.is_empty() => Some(s),
                        Some(Value::Number(n)) => Some(n.to_string()),
                        _ => None,
                    };
                    for item in items {
                        let Some(name) = text(field(item, "id").or_else(|| field(item, "name")))
                        else {
                            continue;
                        };
                        let source = match field(item, "source") {
                            Some(Value::Object(o)) => ["url", "repo", "path"]
                                .iter()
                                .find_map(|k| o.get(*k).and_then(Value::as_str))
                                .map(String::from),
                            other => text(other),
                        };
                        found.push(Entry {
                            name,
                            version: text(field(item, "version")),
                            source,
                        });
                    }
                    return Ok(found);
                }
                let version_of = |v: &Value| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Object(o) => o.get("version").and_then(Value::as_str).map(String::from),
                    _ => None,
                };
                for cur in nodes {
                    match cur {
                        Value::Array(items) => {
                            for it in items {
                                match it {
                                    Value::String(s) => found.push(entry(s.clone(), None)),
                                    Value::Object(o) => {
                                        if let Some(n) = o.get("name").and_then(Value::as_str) {
                                            found.push(entry(n.to_string(), version_of(it)));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Value::Object(o) if flattened => {
                            if let Some(n) = o.get("name").and_then(Value::as_str) {
                                found.push(entry(n.to_string(), version_of(cur)));
                            }
                        }
                        Value::String(s) if flattened => found.push(entry(s.clone(), None)),
                        Value::Object(o) => {
                            for (k, v) in o {
                                found.push(entry(k.clone(), version_of(v)));
                            }
                        }
                        _ => {
                            return Err(ProviderError::Other(format!(
                                "json path `{path}` is neither an array nor an object"
                            )));
                        }
                    }
                }
            }
        }
        Ok(found)
    }
}

/// One package of an `installed` listing.
struct Entry {
    name: String,
    version: Option<String>,
    source: Option<String>,
}

/// A json path as `(key, flatten)` segments: `result.plugins[]` is `result`, `plugins[]`.
fn segments(path: &str) -> Vec<(String, bool)> {
    path.split('.')
        .filter(|s| !s.is_empty())
        .map(|s| match s.strip_suffix("[]") {
            Some(k) => (k.to_string(), true),
            None => (s.to_string(), false),
        })
        .collect()
}

/// The nodes `segs` lead to; `Err` carries the first key that is missing.
fn walk<'a>(
    root: &'a Value,
    segs: &[(String, bool)],
) -> std::result::Result<Vec<&'a Value>, String> {
    let mut cur = vec![root];
    for (key, each) in segs {
        let mut next = Vec::new();
        for v in cur {
            let c = if key.is_empty() {
                v
            } else {
                v.get(key.as_str()).ok_or_else(|| key.clone())?
            };
            if *each {
                match c.as_array() {
                    Some(a) => next.extend(a.iter()),
                    None => return Err(format!("{key}[]")),
                }
            } else {
                next.push(c);
            }
        }
        cur = next;
    }
    Ok(cur)
}

impl Provider for CustomProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: self.def.batch,
            exact_version: if self.def.install.mentions("{version")
                || self
                    .def
                    .upgrade
                    .as_ref()
                    .is_some_and(|u| u.mentions("{version"))
            {
                Support::Yes
            } else {
                Support::No
            },
            pin: false,
            needs_root: false,
            uninstall: self.def.uninstall.is_some(),
            exclusive_lock: false,
        }
    }

    /// Without a context nothing can be probed: use what the caller recorded in the facts.
    fn lock_key(&self) -> Option<String> {
        self.def.lock.clone()
    }

    fn availability(&self, facts: &Facts) -> Availability {
        if let Some(ctx) = &self.probe {
            return self.probed_availability(ctx);
        }
        if facts.providers.get(self.id) == Some(&true) {
            Availability::Ready {
                bin_path: self.sh_path(),
            }
        } else {
            Availability::Unsupported
        }
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        let Some(cmd) = &self.def.available else {
            return Availability::Ready {
                bin_path: self.sh_path(),
            };
        };
        match ctx.runner.run(&self.sh(ctx, cmd).cacheable()) {
            Ok(o) if o.success() => {
                let bin = o.stdout.lines().next().map(str::trim).unwrap_or("");
                let bin_path = if Path::new(bin).is_absolute() {
                    PathBuf::from(bin)
                } else {
                    self.sh_path()
                };
                Availability::Ready { bin_path }
            }
            _ => match &self.def.bootstrap {
                Some(pkg) => Availability::Bootstrap { pkg: pkg.clone() },
                None => Availability::Unsupported,
            },
        }
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        // A backend that is not there yet (it is installed by a package earlier in the run)
        // has nothing installed; running its listing command would only fail.
        if self.probe.is_some()
            && self.def.available.is_some()
            && !matches!(self.probed_availability(ctx), Availability::Ready { .. })
        {
            return Ok(BTreeMap::new());
        }
        let out = ctx.runner.run(&self.sh(ctx, &self.def.installed_cmd))?;
        if out.timed_out {
            return Err(ProviderError::Coded {
                code: "timeout",
                message: format!("`{}` installed query timed out", self.def.id),
                log: None,
            });
        }
        // A backend that has nothing installed yet may exit non-zero with empty output.
        if !out.success() && out.stdout.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut map = BTreeMap::new();
        for Entry {
            name,
            version,
            source,
        } in self.parse_installed(&out.stdout)?
        {
            let version = match (version, &self.def.version) {
                (Some(v), _) => v,
                (None, Some(tpl)) => {
                    let mut vars = self.fact_vars();
                    vars.insert("name", name.clone());
                    vars.insert("bin", name.clone());
                    // The listing only knows names: that is all a `version` command gets.
                    vars.insert("source", name.clone());
                    let line = expand(tpl, &vars, None)?;
                    let o = ctx.runner.run(&self.sh(ctx, &line))?;
                    o.stdout
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("unknown")
                        .to_string()
                }
                (None, None) => "unknown".to_string(),
            };
            map.insert(
                name,
                Installed {
                    version,
                    pinned: false,
                    source,
                },
            );
        }
        Ok(map)
    }

    /// Runs the `latest` command once per package (a package whose source kind has none, a
    /// failing command or an empty answer is left out).
    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut out = BTreeMap::new();
        let Some(table) = &self.def.latest else {
            return Ok(out);
        };
        if ctx.offline {
            return Ok(out);
        }
        for spec in specs {
            let Ok((tpl, vars)) = self.pick(table, spec, "latest") else {
                continue;
            };
            let line = expand(tpl, &vars, None)?;
            let o = ctx.runner.run(&self.sh(ctx, &line))?;
            if !o.success() {
                continue;
            }
            if let Some(v) = o
                .stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .and_then(|l| l.split_whitespace().next())
            {
                out.insert(
                    spec.name.clone(),
                    Latest {
                        version: v.to_string(),
                    },
                );
            }
        }
        Ok(out)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        for op in ops {
            if matches!(op.kind, OpKind::Pin | OpKind::Unpin) {
                return Err(ProviderError::Other(format!(
                    "custom provider `{}` cannot pin",
                    self.def.id
                )));
            }
            if op.kind == OpKind::Remove && self.def.uninstall.is_none() {
                return Err(ProviderError::Other(format!(
                    "cannot uninstall `{}`: custom provider `{}` declares no uninstall",
                    op.spec.name, self.def.id
                )));
            }
            if matches!(op.kind, OpKind::Install | OpKind::Upgrade)
                && op.version.is_some()
                && !self.table_for(op.kind).mentions("{version")
            {
                return Err(ProviderError::Other(format!(
                    "`{}` cannot install an exact version: its `install` has no `{{version}}`",
                    self.def.id
                )));
            }
        }
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        let action = |ops: Vec<Op>, line: String| Action {
            kind: ops[0].kind,
            ops,
            argv: to_argv(&line, self.def.shell.as_deref()),
            needs_root: false,
        };
        let mut actions = Vec::new();
        if self.def.batch {
            // One action per kind of op for all its packages (`{names}`); removals one by one.
            for kind in [OpKind::Install, OpKind::Upgrade] {
                let group: Vec<Op> = ops.iter().filter(|o| o.kind == kind).cloned().collect();
                if group.is_empty() {
                    continue;
                }
                let mut vars = self.fact_vars();
                let names: Vec<String> = group
                    .iter()
                    .map(|o| shell_quote(source_of(&o.spec)))
                    .collect();
                vars.insert("names", names.join(" "));
                let line = expand(
                    self.table_for(kind).pick("default").unwrap_or_default(),
                    &vars,
                    None,
                )?;
                actions.push(action(group, line));
            }
        } else {
            for op in ops.iter().filter(|o| o.kind != OpKind::Remove) {
                let (tpl, vars) = self.pick(self.table_for(op.kind), &op.spec, "install")?;
                let line = expand(tpl, &vars, Self::wanted_version(op).as_deref())?;
                actions.push(action(vec![op.clone()], line));
            }
        }
        if let Some(un) = &self.def.uninstall {
            for op in ops.iter().filter(|o| o.kind == OpKind::Remove) {
                let (tpl, vars) = self.pick(un, &op.spec, "uninstall")?;
                let line = expand(tpl, &vars, None)?;
                actions.push(action(vec![op.clone()], line));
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
        if self.scripts_deny
            && self.def.review.is_some()
            && matches!(action.kind, OpKind::Install | OpKind::Upgrade)
        {
            for op in &action.ops {
                let cmds = self.review(ctx, &op.spec, Self::wanted_version(op).as_deref())?;
                if let Some(first) = cmds.first() {
                    return Err(ProviderError::Coded {
                        code: "scripts-denied",
                        message: format!(
                            "`{}` is refused: its manifest runs `{first}` and scripts are denied",
                            op.spec.name
                        ),
                        log: None,
                    });
                }
            }
        }
        let log = self.log_path(ctx, action);
        fs::create_dir_all(&ctx.log_dir)
            .map_err(|e| ProviderError::Other(format!("cannot create log dir: {e}")))?;
        let cmd = Cmd::from_argv(&action.argv)
            .ok_or_else(|| ProviderError::Other("empty argv".into()))?
            .envs(&ctx.env);
        let out = ctx.runner.run(&cmd)?;
        let text = format!(
            "$ {}\n{}{}[dots] {}\n",
            cmd.line(),
            out.stdout,
            out.stderr,
            if out.timed_out {
                "killed: timeout".to_string()
            } else {
                format!("exit status {}", out.status)
            }
        );
        fs::write(&log, text)
            .map_err(|e| ProviderError::Other(format!("cannot write log: {e}")))?;
        if out.timed_out {
            return Err(ProviderError::Coded {
                code: "timeout",
                message: format!("`{}` exceeded its timeout", cmd.line()),
                log: Some(log),
            });
        }
        Ok(Outcome {
            success: out.success(),
            log: Some(log),
        })
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        // Declared `bins` of the package are the engine's job; no key in the declaration.
        Ok(Vec::new())
    }
}
