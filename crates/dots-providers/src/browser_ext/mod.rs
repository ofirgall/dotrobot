//! The `browser-ext` provider: browser extensions installed through the files and policies the
//! browsers themselves read. No browser automation, no store scraping (ARCHITECTURE 5.2.1).
//!
//! * A package is an extension. Per-package options (`Spec::opts`, from `[providers.browser-ext]`):
//!   the ids `chrome`, `edge`, `brave`, `chromium`, `firefox` (a Chromium-family browser without
//!   its own key reuses the `chrome` id), `browsers` and `profiles` (lists joined with
//!   [`LIST_SEP`]), `method` (`external`, the default, or `policy`) and `managed` (a JSON
//!   object, rendered into the policy as the extension's managed storage).
//! * `external` writes the browser's external-extension file (`<id>.json` with an
//!   `external_update_url`; the registry on Windows). `policy` adds the extension to the ONE
//!   dots-owned policy document of each browser: a `dots.json` (Linux Chromium family), managed
//!   preferences (macOS Chromium family), `policies.json` (Firefox) or the `HKLM` policy key
//!   (Windows). The document is edited in place: other policies in it are never touched, and the
//!   file is deleted with its last extension. Firefox has no `external`: it is a
//!   `method-unsupported` error that suggests `policy`.
//! * Machine-wide writes need root. Their actions are `needs_root`; `exec` writes directly when
//!   it can and, when the engine runs the action under `sudo` (the marker is `sudo` leading
//!   `argv`), stages the file in the cache directory and installs it with `sudo -n`. A sandbox
//!   (`DOTS_SYSTEM_ROOT`, or [`BrowserExtProvider::with_sysroot`]) redirects every machine-wide
//!   path into a directory.
//! * Ownership ledger `<state>/browser-ext.json`: per package the files and registry values
//!   written. `installed()` reads it, checks that each file (and policy entry) is still there,
//!   and takes the version from the browser profiles when they show the extension, else
//!   `pending`. It runs no process.
//! * Install happens on the browser's next launch: [`Provider::pending_restart`] names the
//!   browsers whose profiles do not list the extension yet, and [`BrowserExtProvider::enabled`]
//!   is the check of the "Enable <name> in <browser>" manual action.
//! * Only `latest` is a version: `plan` refuses any other (`version-unsupported`), and `latest()`
//!   knows only Firefox (the AMO API).

pub mod browsers;
pub mod policy;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_facts::Facts;
use serde_json::{Value, json};

use crate::cargo::command_env;
use crate::font::{LIST_SEP, tool};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};
use browsers::{BROWSERS, CHROME_UPDATE_URL, EDGE_UPDATE_URL, Machine, is_browser, is_chromium};

/// What `exec` redirects machine-wide paths into (sandboxed runs and tests).
pub const SYSROOT_VAR: &str = "DOTS_SYSTEM_ROOT";

const SUDO: &str = "/usr/bin/sudo";

#[derive(Debug, Clone, Default)]
pub struct BrowserExtProvider {
    os: Option<String>,
    sysroot: Option<PathBuf>,
    /// Options registered per package, for specs that carry none (tests, previews).
    packages: BTreeMap<String, BTreeMap<String, String>>,
}

/// One browser an extension is installed into.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    browser: &'static str,
    id: String,
    url: String,
}

/// One thing dots wrote for a package, recorded in the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Write {
    browser: String,
    id: String,
    /// `external` or `policy`.
    kind: String,
    /// The file, or the registry key.
    target: String,
    /// The registry value name (Windows lists).
    value: Option<String>,
    managed: bool,
}

#[derive(Debug, Clone, Default)]
struct LedgerEntry {
    version: String,
    profiles: Vec<String>,
    writes: Vec<Write>,
}

type Ledger = BTreeMap<String, LedgerEntry>;

impl BrowserExtProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// A provider for this context: the sandbox root comes from `DOTS_SYSTEM_ROOT`.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        BrowserExtProvider {
            sysroot: ctx
                .env
                .get(SYSROOT_VAR)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            ..Self::default()
        }
    }

    /// Act as `os` (`macos`, `linux`, `windows`) instead of the host.
    pub fn with_os(mut self, os: &str) -> Self {
        self.os = Some(os.to_string());
        self
    }

    /// Redirect machine-wide paths (`/etc`, `/Library`, `/usr/share`, `/Applications`) into
    /// `dir`.
    pub fn with_sysroot(mut self, dir: impl Into<PathBuf>) -> Self {
        self.sysroot = Some(dir.into());
        self
    }

    /// Register a package's options so a bare `Spec::new(name)` resolves.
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

    fn machine<'a>(&'a self, ctx: &'a Ctx) -> Machine<'a> {
        Machine {
            os: self.os(),
            home: &ctx.home,
            env: &ctx.env,
            sysroot: self.sysroot.as_deref(),
        }
    }

    fn opt<'a>(&'a self, spec: &'a Spec, key: &str) -> Option<&'a str> {
        spec.get(key)
            .or_else(|| self.packages.get(&spec.name)?.get(key).map(String::as_str))
    }

    fn list(&self, spec: &Spec, key: &str) -> Vec<String> {
        self.opt(spec, key)
            .map(|v| {
                v.split(LIST_SEP)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn method<'a>(&'a self, spec: &'a Spec) -> &'a str {
        self.opt(spec, "method").unwrap_or("external")
    }

    /// The id and update url of `browser` for this package.
    fn id_for(&self, spec: &Spec, browser: &'static str) -> Option<(String, String)> {
        let own = self.opt(spec, browser).filter(|s| !s.is_empty());
        if browser == "firefox" {
            return own.map(|g| {
                (
                    g.to_string(),
                    format!("https://addons.mozilla.org/firefox/downloads/latest/{g}/latest.xpi"),
                )
            });
        }
        if let Some(id) = own {
            let url = if browser == "edge" {
                EDGE_UPDATE_URL
            } else {
                CHROME_UPDATE_URL
            };
            return Some((id.to_string(), url.to_string()));
        }
        // The Chrome id is the one for the whole Chromium family.
        self.opt(spec, "chrome")
            .filter(|s| !s.is_empty())
            .map(|id| (id.to_string(), CHROME_UPDATE_URL.to_string()))
    }

    /// Does the package target Firefox by name (so `external` is an error), without looking at
    /// the machine?
    fn names_firefox(&self, spec: &Spec) -> bool {
        let browsers = self.list(spec, "browsers");
        browsers.iter().any(|b| b == "firefox")
            || (browsers.is_empty()
                && self.id_for(spec, "firefox").is_some()
                && !BROWSERS
                    .iter()
                    .any(|b| is_chromium(b) && self.id_for(spec, b).is_some()))
    }

    /// Static checks of a spec, with no look at the machine: the method, the browsers, and
    /// Firefox with `external` (`method-unsupported`).
    pub fn validate(&self, spec: &Spec) -> Result<()> {
        let method = self.method(spec);
        if !matches!(method, "external" | "policy") {
            return Err(ProviderError::Other(format!(
                "`{method}` is not a browser-ext method; use `external` or `policy`"
            )));
        }
        for b in self.list(spec, "browsers") {
            if !is_browser(&b) {
                return Err(ProviderError::Other(format!(
                    "`{b}` is not a supported browser; use one of {}",
                    BROWSERS.join(", ")
                )));
            }
        }
        if method == "external" && self.names_firefox(spec) {
            return Err(ProviderError::Coded {
                code: "method-unsupported",
                message: format!(
                    "`external` is not supported by `browser-ext` for Firefox (`{}`): Firefox no \
                     longer sideloads from external locations; use `method = \"policy\"`",
                    spec.name
                ),
                log: None,
            });
        }
        if method == "external" && self.opt(spec, "managed").is_some() {
            return Err(ProviderError::Other(format!(
                "`{}` sets `managed`, which is only rendered with `method = \"policy\"`",
                spec.name
            )));
        }
        Ok(())
    }

    /// Does installing `spec` write somewhere only root can?
    fn spec_needs_root(&self, spec: &Spec) -> bool {
        match self.method(spec) {
            "policy" => true,
            _ => {
                self.os() == "linux" && {
                    let browsers = self.list(spec, "browsers");
                    if browsers.is_empty() {
                        BROWSERS
                            .iter()
                            .any(|b| is_chromium(b) && self.id_for(spec, b).is_some())
                    } else {
                        browsers.iter().any(|b| is_chromium(b))
                    }
                }
            }
        }
    }

    /// The browsers to install into on this machine.
    fn targets(&self, m: &Machine, spec: &Spec, log: &mut String) -> Result<Vec<Target>> {
        self.validate(spec)?;
        let explicit = self.list(spec, "browsers");
        let external = self.method(spec) == "external";
        let mut out = Vec::new();
        let names: Vec<&str> = if explicit.is_empty() {
            BROWSERS.to_vec()
        } else {
            explicit.iter().map(String::as_str).collect()
        };
        for b in names {
            let Some(browser) = BROWSERS.iter().copied().find(|x| *x == b) else {
                continue;
            };
            let Some((id, url)) = self.id_for(spec, browser) else {
                if !explicit.is_empty() {
                    return Err(ProviderError::Other(format!(
                        "`{}` targets {browser} but declares no id for it",
                        spec.name
                    )));
                }
                continue;
            };
            if explicit.is_empty() && browser == "firefox" && external {
                log.push_str("firefox: skipped (`external` is not available for Firefox)\n");
                continue;
            }
            if !m.present(browser) {
                if !explicit.is_empty() {
                    log.push_str(&format!("{browser}: skipped (not installed)\n"));
                }
                continue;
            }
            out.push(Target { browser, id, url });
        }
        if out.is_empty() {
            return Err(ProviderError::Other(format!(
                "`{}`: none of its browsers is installed on this machine",
                spec.name
            )));
        }
        Ok(out)
    }

    fn managed(&self, spec: &Spec) -> Result<Option<Value>> {
        match self.opt(spec, "managed") {
            None => Ok(None),
            Some(text) => serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_object)
                .map(Some)
                .ok_or_else(|| {
                    ProviderError::Other(format!("`managed` of `{}` is not a table", spec.name))
                }),
        }
    }

    // ------------------------------------------------------------------------- public reads

    /// Is `browser` on this machine?
    pub fn browser_present(&self, ctx: &Ctx, browser: &str) -> bool {
        self.machine(ctx).present(browser)
    }

    /// Does a profile list `id` as installed and enabled? The check of the "Enable <name> in
    /// <browser>" manual action. `profiles` restricts the profiles (empty: all).
    pub fn enabled(&self, ctx: &Ctx, browser: &str, id: &str, profiles: &[String]) -> bool {
        browsers::seen(&self.machine(ctx), browser, id, profiles).is_some_and(|s| s.enabled)
    }

    // -------------------------------------------------------------------------- the ledger

    fn ledger_path(ctx: &Ctx) -> PathBuf {
        let dir = if ctx.state_dir.as_os_str().is_empty() {
            ctx.home.join(".local/state/dots")
        } else {
            ctx.state_dir.clone()
        };
        dir.join("browser-ext.json")
    }

    fn read_ledger(ctx: &Ctx) -> Result<Ledger> {
        let path = Self::ledger_path(ctx);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Ledger::new()),
            Err(e) => return Err(ProviderError::Other(format!("{}: {e}", path.display()))),
        };
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::Other(format!("{}: {e}", path.display())))?;
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let mut out = Ledger::new();
        for (name, e) in v
            .get("packages")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let writes = e
                .get("writes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|w| {
                    Some(Write {
                        browser: s(w, "browser")?,
                        id: s(w, "id")?,
                        kind: s(w, "kind")?,
                        target: s(w, "target")?,
                        value: s(w, "value"),
                        managed: w.get("managed").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect();
            out.insert(
                name.clone(),
                LedgerEntry {
                    version: s(e, "version").unwrap_or_default(),
                    profiles: e
                        .get("profiles")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p.as_str().map(str::to_string))
                        .collect(),
                    writes,
                },
            );
        }
        Ok(out)
    }

    fn write_ledger(ctx: &Ctx, ledger: &Ledger) -> Result<()> {
        let path = Self::ledger_path(ctx);
        let packages: serde_json::Map<String, Value> = ledger
            .iter()
            .map(|(n, e)| {
                let writes: Vec<Value> = e
                    .writes
                    .iter()
                    .map(|w| {
                        json!({
                            "browser": w.browser, "id": w.id, "kind": w.kind,
                            "target": w.target, "value": w.value, "managed": w.managed,
                        })
                    })
                    .collect();
                (
                    n.clone(),
                    json!({ "version": e.version, "profiles": e.profiles, "writes": writes }),
                )
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({ "packages": packages }))
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| ProviderError::Other(format!("{}: {e}", dir.display())))?;
        }
        std::fs::write(&path, text)
            .map_err(|e| ProviderError::Other(format!("{}: {e}", path.display())))
    }

    // -------------------------------------------------------------------- policy documents

    fn read_doc(&self, path: &Path, browser: &str) -> Result<Value> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
            Err(e) => return Err(ProviderError::Other(format!("{}: {e}", path.display()))),
        };
        if text.trim().is_empty() {
            return Ok(json!({}));
        }
        let parsed = if is_plist(path, browser) {
            policy::from_plist(&text)
        } else {
            serde_json::from_str(&text).map_err(|e| e.to_string())
        };
        parsed.map_err(|e| {
            ProviderError::Other(format!(
                "{} is not a policy file dots can edit ({e}); dots leaves it alone",
                path.display()
            ))
        })
    }

    fn render_doc(path: &Path, browser: &str, doc: &Value) -> Vec<u8> {
        if is_plist(path, browser) {
            policy::to_plist(doc).into_bytes()
        } else {
            let mut s = serde_json::to_string_pretty(doc).unwrap_or_default();
            s.push('\n');
            s.into_bytes()
        }
    }

    // ---------------------------------------------------------------- privileged file system

    fn put(&self, ctx: &Ctx, sudo: bool, dest: &Path, data: &[u8], log: &mut String) -> Result<()> {
        let direct = dest
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(dest, data));
        match direct {
            Ok(()) => {
                log.push_str(&format!("wrote {}\n", dest.display()));
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && sudo => {
                let cache = if ctx.cache_dir.as_os_str().is_empty() {
                    ctx.home.join(".cache/dots")
                } else {
                    ctx.cache_dir.clone()
                };
                let stage = cache.join("browser-ext-stage");
                std::fs::create_dir_all(&stage)
                    .and_then(|()| std::fs::write(stage.join("file"), data))
                    .map_err(|e| ProviderError::Other(format!("cannot stage the file: {e}")))?;
                let stage_file = stage.join("file").to_string_lossy().into_owned();
                let dest_s = dest.to_string_lossy().into_owned();
                if let Some(dir) = dest.parent() {
                    self.sudo(ctx, &["mkdir", "-p", &dir.to_string_lossy()], log)?;
                }
                self.sudo(ctx, &["install", "-m", "644", &stage_file, &dest_s], log)
            }
            Err(e) => Err(denied(dest, &e, sudo)),
        }
    }

    fn del(&self, ctx: &Ctx, sudo: bool, dest: &Path, log: &mut String) -> Result<()> {
        match std::fs::remove_file(dest) {
            Ok(()) => {
                log.push_str(&format!("removed {}\n", dest.display()));
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && sudo => {
                self.sudo(ctx, &["rm", "-f", &dest.to_string_lossy()], log)
            }
            Err(e) => Err(denied(dest, &e, sudo)),
        }
    }

    fn sudo(&self, ctx: &Ctx, args: &[&str], log: &mut String) -> Result<()> {
        let mut full = vec!["-n"];
        full.extend_from_slice(args);
        let cmd = Cmd::new(SUDO)
            .args(full.iter().copied())
            .envs(&command_env(ctx, None));
        log.push_str(&format!("$ {}\n", cmd.line()));
        let out = ctx.runner.run(&cmd)?;
        log.push_str(&out.stdout);
        log.push_str(&out.stderr);
        if out.success() {
            Ok(())
        } else {
            Err(ProviderError::CommandFailed {
                command: cmd.line(),
                status: out.status,
            })
        }
    }

    // ------------------------------------------------------------------------- the registry

    fn reg(&self, ctx: &Ctx, args: &[&str], log: &mut String) -> Result<crate::Output> {
        let bin = tool(ctx, "reg").ok_or_else(|| ProviderError::Unavailable {
            provider: "browser-ext".into(),
            reason: "`reg` not found".into(),
        })?;
        let cmd = Cmd::new(bin)
            .args(args.iter().copied())
            .envs(&command_env(ctx, None));
        log.push_str(&format!("$ {}\n", cmd.line()));
        let out = ctx.runner.run(&cmd)?;
        log.push_str(&out.stdout);
        log.push_str(&out.stderr);
        Ok(out)
    }

    fn reg_ok(&self, ctx: &Ctx, args: &[&str], log: &mut String) -> Result<()> {
        let out = self.reg(ctx, args, log)?;
        if out.success() {
            Ok(())
        } else {
            Err(ProviderError::Other(format!(
                "`reg {}` failed ({}); machine-wide policy needs an elevated shell",
                args.join(" "),
                out.status
            )))
        }
    }

    /// The rows under `key` (empty when the key does not exist).
    fn reg_rows(
        &self,
        ctx: &Ctx,
        key: &str,
        value: Option<&str>,
        log: &mut String,
    ) -> Result<Vec<(String, String)>> {
        let mut args = vec!["query", key];
        if let Some(v) = value {
            args.extend(["/v", v]);
        }
        let out = self.reg(ctx, &args, log)?;
        Ok(if out.success() {
            policy::reg_values(&out.stdout.replace("\r\n", "\n"))
        } else {
            Vec::new()
        })
    }

    // ------------------------------------------------------------------------ install steps

    fn place_external(
        &self,
        ctx: &Ctx,
        m: &Machine,
        sudo: bool,
        t: &Target,
        log: &mut String,
    ) -> Result<Write> {
        let mut w = Write {
            browser: t.browser.into(),
            id: t.id.clone(),
            kind: "external".into(),
            target: String::new(),
            value: None,
            managed: false,
        };
        match m.external_dir(t.browser) {
            Some(dir) => {
                let file = dir.join(format!("{}.json", t.id));
                let body = format!(
                    "{}\n",
                    serde_json::to_string_pretty(&json!({ "external_update_url": t.url }))
                        .unwrap_or_default()
                );
                self.put(ctx, sudo, &file, body.as_bytes(), log)?;
                w.target = file.to_string_lossy().into_owned();
            }
            None => {
                let key = Machine::external_reg_key(t.browser, &t.id);
                self.reg_ok(
                    ctx,
                    &[
                        "add",
                        &key,
                        "/v",
                        "update_url",
                        "/t",
                        "REG_SZ",
                        "/d",
                        &t.url,
                        "/f",
                    ],
                    log,
                )?;
                w.target = key;
            }
        }
        Ok(w)
    }

    fn place_policy(
        &self,
        ctx: &Ctx,
        m: &Machine,
        sudo: bool,
        t: &Target,
        managed: Option<&Value>,
        log: &mut String,
    ) -> Result<Write> {
        let mut w = Write {
            browser: t.browser.into(),
            id: t.id.clone(),
            kind: "policy".into(),
            target: String::new(),
            value: None,
            managed: managed.is_some(),
        };
        match m.policy_file(t.browser) {
            Some(file) => {
                let mut doc = self.read_doc(&file, t.browser)?;
                policy::add(t.browser, &mut doc, &t.id, &t.url, managed);
                let bytes = Self::render_doc(&file, t.browser, &doc);
                self.put(ctx, sudo, &file, &bytes, log)?;
                w.target = file.to_string_lossy().into_owned();
            }
            None => {
                if managed.is_some() {
                    return Err(ProviderError::Other(
                        "`managed` settings are not supported on Windows yet".into(),
                    ));
                }
                let vendor = Machine::reg_policy_vendor(t.browser);
                if is_chromium(t.browser) {
                    let key = format!(r"HKLM\SOFTWARE\Policies\{vendor}\ExtensionInstallForcelist");
                    let rows = self.reg_rows(ctx, &key, None, log)?;
                    let prefix = format!("{};", t.id);
                    let name = rows
                        .iter()
                        .find(|(_, d)| d.starts_with(&prefix))
                        .map(|(n, _)| n.clone())
                        .unwrap_or_else(|| {
                            (1..)
                                .map(|i| i.to_string())
                                .find(|n| !rows.iter().any(|(r, _)| r == n))
                                .unwrap_or_default()
                        });
                    let data = format!("{};{}", t.id, t.url);
                    self.reg_ok(
                        ctx,
                        &["add", &key, "/v", &name, "/t", "REG_SZ", "/d", &data, "/f"],
                        log,
                    )?;
                    w.target = key;
                    w.value = Some(name);
                } else {
                    let key = format!(r"HKLM\SOFTWARE\Policies\{vendor}");
                    let mut settings = self.firefox_reg_settings(ctx, &key, log)?;
                    let mut doc = json!({ "policies": { "ExtensionSettings": settings } });
                    policy::add("firefox", &mut doc, &t.id, &t.url, None);
                    settings = doc["policies"]["ExtensionSettings"].take();
                    self.reg_ok(
                        ctx,
                        &[
                            "add",
                            &key,
                            "/v",
                            "ExtensionSettings",
                            "/t",
                            "REG_SZ",
                            "/d",
                            &settings.to_string(),
                            "/f",
                        ],
                        log,
                    )?;
                    w.target = key;
                    w.value = Some("ExtensionSettings".into());
                }
            }
        }
        Ok(w)
    }

    fn firefox_reg_settings(&self, ctx: &Ctx, key: &str, log: &mut String) -> Result<Value> {
        let rows = self.reg_rows(ctx, key, Some("ExtensionSettings"), log)?;
        Ok(rows
            .first()
            .and_then(|(_, d)| serde_json::from_str::<Value>(d).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({})))
    }

    /// Undo one recorded write.
    fn unplace(&self, ctx: &Ctx, sudo: bool, w: &Write, log: &mut String) -> Result<()> {
        let path = PathBuf::from(&w.target);
        let on_windows = w.target.starts_with("HK");
        match (w.kind.as_str(), on_windows) {
            ("external", false) => self.del(ctx, sudo, &path, log),
            ("external", true) => self.reg_ok(ctx, &["delete", &w.target, "/f"], log),
            ("policy", false) => {
                let mut doc = self.read_doc(&path, &w.browser)?;
                policy::remove(&w.browser, &mut doc, &w.id, w.managed);
                if policy::is_empty(&doc) {
                    self.del(ctx, sudo, &path, log)
                } else {
                    let bytes = Self::render_doc(&path, &w.browser, &doc);
                    self.put(ctx, sudo, &path, &bytes, log)
                }
            }
            (_, true) if is_chromium(&w.browser) => {
                let rows = self.reg_rows(ctx, &w.target, None, log)?;
                let prefix = format!("{};", w.id);
                for (name, _) in rows.iter().filter(|(_, d)| d.starts_with(&prefix)) {
                    self.reg_ok(ctx, &["delete", &w.target, "/v", name, "/f"], log)?;
                }
                Ok(())
            }
            _ => {
                let mut settings = self.firefox_reg_settings(ctx, &w.target, log)?;
                if let Some(o) = settings.as_object_mut() {
                    o.remove(&w.id);
                }
                if settings.as_object().is_some_and(|o| o.is_empty()) {
                    self.reg_ok(
                        ctx,
                        &["delete", &w.target, "/v", "ExtensionSettings", "/f"],
                        log,
                    )
                } else {
                    self.reg_ok(
                        ctx,
                        &[
                            "add",
                            &w.target,
                            "/v",
                            "ExtensionSettings",
                            "/t",
                            "REG_SZ",
                            "/d",
                            &settings.to_string(),
                            "/f",
                        ],
                        log,
                    )
                }
            }
        }
    }

    fn install_one(
        &self,
        ctx: &Ctx,
        sudo: bool,
        op: &Op,
        ledger: &mut Ledger,
        log: &mut String,
    ) -> Result<()> {
        let m = self.machine(ctx);
        let spec = &op.spec;
        let targets = self.targets(&m, spec, log)?;
        let managed = self.managed(spec)?;
        let policy = self.method(spec) == "policy";
        let mut writes: Vec<Write> = Vec::new();
        for t in &targets {
            let w = if policy {
                self.place_policy(ctx, &m, sudo, t, managed.as_ref(), log)?
            } else {
                self.place_external(ctx, &m, sudo, t, log)?
            };
            writes.push(w);
        }
        // What an earlier install wrote and this one no longer does (a changed method, a
        // browser dropped from the list).
        if let Some(old) = ledger.get(&spec.name) {
            for w in old.writes.iter().filter(|w| !writes.contains(w)) {
                let same_slot = writes
                    .iter()
                    .any(|n| n.target == w.target && n.id == w.id && n.kind == w.kind);
                if !same_slot {
                    self.unplace(ctx, sudo, w, log)?;
                }
            }
        }
        let version = writes
            .iter()
            .find_map(|w| browsers::seen(&m, &w.browser, &w.id, &self.list(spec, "profiles")))
            .and_then(|s| s.version)
            .unwrap_or_default();
        ledger.insert(
            spec.name.clone(),
            LedgerEntry {
                version,
                profiles: self.list(spec, "profiles"),
                writes,
            },
        );
        Ok(())
    }

    fn remove_one(
        &self,
        ctx: &Ctx,
        sudo: bool,
        name: &str,
        ledger: &mut Ledger,
        log: &mut String,
    ) -> Result<()> {
        let Some(entry) = ledger.get(name).cloned() else {
            log.push_str("nothing recorded: nothing to remove\n");
            return Ok(());
        };
        for w in &entry.writes {
            self.unplace(ctx, sudo, w, log)?;
        }
        ledger.remove(name);
        Ok(())
    }

    /// Is the thing the ledger says dots wrote still in place?
    fn write_in_place(&self, w: &Write) -> bool {
        if w.target.starts_with("HK") {
            // The registry is not read here (no process in `installed()`).
            return true;
        }
        let path = Path::new(&w.target);
        match w.kind.as_str() {
            "external" => path.is_file(),
            _ => self
                .read_doc(path, &w.browser)
                .map(|d| policy::has(&w.browser, &d, &w.id))
                .unwrap_or(false),
        }
    }
}

fn is_plist(path: &Path, browser: &str) -> bool {
    is_chromium(browser) && path.extension().is_some_and(|e| e == "plist")
}

fn denied(dest: &Path, e: &std::io::Error, sudo: bool) -> ProviderError {
    let hint = if e.kind() == std::io::ErrorKind::PermissionDenied && !sudo {
        "; this needs root: run `dots apply --with-sudo`"
    } else {
        ""
    };
    ProviderError::Other(format!("{}: {e}{hint}", dest.display()))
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
        .map_or("browser-ext", |o| o.spec.name.as_str());
    let p = ctx
        .log_dir
        .join(format!("{first}.{}.log", verb(action.kind)));
    std::fs::write(&p, text).ok()?;
    Some(p)
}

impl BrowserExtProvider {
    /// The packages dots wrote (the ledger) whose files are still in place.
    fn installed_by_dots(&self, ctx: &Ctx, m: &Machine) -> Result<BTreeMap<String, Installed>> {
        Ok(Self::read_ledger(ctx)?
            .into_iter()
            .filter(|(_, e)| {
                !e.writes.is_empty() && e.writes.iter().all(|w| self.write_in_place(w))
            })
            .map(|(name, e)| {
                let seen = e
                    .writes
                    .iter()
                    .find_map(|w| browsers::seen(m, &w.browser, &w.id, &e.profiles))
                    .and_then(|s| s.version);
                let version = seen
                    .or_else(|| (!e.version.is_empty()).then(|| e.version.clone()))
                    .unwrap_or_else(|| "unknown".into());
                (
                    name,
                    Installed {
                        version,
                        pinned: false,
                        source: None,
                    },
                )
            })
            .collect())
    }

    /// `spec`'s extension is listed by the profiles of every browser it targets here (and
    /// there is at least one), though dots did not install it. Never for `policy` or `managed`.
    fn in_profiles(&self, m: &Machine, spec: &Spec) -> Option<Installed> {
        if self.method(spec) != "external" || self.opt(spec, "managed").is_some() {
            return None;
        }
        let profiles = self.list(spec, "profiles");
        let targets = self.targets(m, spec, &mut String::new()).ok()?;
        let mut version: Option<String> = None;
        for t in &targets {
            let s = browsers::seen(m, t.browser, &t.id, &profiles)?;
            version = version.max(s.version);
        }
        Some(Installed {
            version: version.unwrap_or_else(|| "unknown".into()),
            pinned: false,
            source: None,
        })
    }
}

impl Provider for BrowserExtProvider {
    fn id(&self) -> &'static str {
        "browser-ext"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: true,
            // Stores auto-update: `latest` is the only version.
            exact_version: Support::No,
            pin: false,
            // Only the machine-wide writes need root; those actions say so themselves.
            needs_root: false,
            uninstall: true,
            // One policy document is shared by every extension of a browser.
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        let env = BTreeMap::new();
        let home = PathBuf::from(&facts.home);
        let os = self.os.as_deref().unwrap_or(facts.os.as_str());
        let m = Machine {
            os,
            home: &home,
            env: &env,
            sysroot: self.sysroot.as_deref(),
        };
        self.found(&m)
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        self.found(&self.machine(ctx))
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let m = self.machine(ctx);
        let mut out = self.installed_by_dots(ctx, &m)?;
        // An extension the browser already has (installed from the store by hand): installed.
        // Only for plain `external` packages: `policy` and `managed` write a policy document
        // that the user's own install does not provide.
        for name in self.packages.keys() {
            if out.contains_key(name) {
                continue;
            }
            if let Some(i) = self.in_profiles(&m, &Spec::new(name)) {
                out.insert(name.clone(), i);
            }
        }
        Ok(out)
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut out = BTreeMap::new();
        if ctx.offline {
            return Ok(out);
        }
        for spec in specs {
            let Some(guid) = self.opt(spec, "firefox").filter(|g| !g.is_empty()) else {
                continue;
            };
            let url = format!("https://addons.mozilla.org/api/v5/addons/addon/{guid}/");
            let Ok(body) = ctx.fetcher.fetch(&url) else {
                continue;
            };
            if let Some(v) = serde_json::from_slice::<Value>(&body).ok().and_then(|d| {
                d.pointer("/current_version/version")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            }) {
                out.insert(spec.name.clone(), Latest { version: v });
            }
        }
        Ok(out)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let mut actions: Vec<Action> = Vec::new();
        for op in ops {
            if let Some(v) = op.version.as_deref().filter(|v| *v != "latest") {
                return Err(ProviderError::Coded {
                    code: "version-unsupported",
                    message: format!(
                        "`browser-ext` cannot install the version `{v}` of `{}`: extensions \
                         always track the store (only `latest`)",
                        op.spec.name
                    ),
                    log: None,
                });
            }
            let word = match op.kind {
                OpKind::Install | OpKind::Upgrade | OpKind::Remove => verb(op.kind),
                OpKind::Pin | OpKind::Unpin => {
                    return Err(ProviderError::Other(
                        "browser-ext cannot pin: the browser updates extensions itself".into(),
                    ));
                }
            };
            if op.kind != OpKind::Remove {
                self.validate(&op.spec)?;
            }
            let root = self.spec_needs_root(&op.spec);
            match actions
                .iter_mut()
                .find(|a| a.kind == op.kind && a.needs_root == root)
            {
                Some(a) => {
                    a.argv.push(op.spec.name.clone());
                    a.ops.push(op.clone());
                }
                None => actions.push(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv: vec!["browser-ext".into(), word.into(), op.spec.name.clone()],
                    needs_root: root,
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
        let sudo = action
            .argv
            .first()
            .is_some_and(|a| Path::new(a).file_name().is_some_and(|n| n == "sudo"));
        let mut ledger = Self::read_ledger(ctx)?;
        let mut log = String::new();
        let mut failures: Vec<String> = Vec::new();
        let mut coded: Option<&'static str> = None;
        for op in &action.ops {
            let name = &op.spec.name;
            log.push_str(&format!("== {} {name}\n", verb(op.kind)));
            let res = match op.kind {
                OpKind::Remove => self.remove_one(ctx, sudo, name, &mut ledger, &mut log),
                _ => self.install_one(ctx, sudo, op, &mut ledger, &mut log),
            };
            if let Err(e) = res {
                if let ProviderError::Coded { code, .. } = &e {
                    coded = Some(code);
                }
                log.push_str(&format!("failed: {e}\n"));
                failures.push(format!("{name}: {e}"));
            }
        }
        Self::write_ledger(ctx, &ledger)?;
        let log_path = write_log(ctx, action, &log);
        if failures.is_empty() {
            Ok(Outcome {
                success: true,
                log: log_path,
            })
        } else {
            Err(ProviderError::Coded {
                code: coded
                    .filter(|_| failures.len() == 1)
                    .unwrap_or("browser-ext-failed"),
                message: failures.join("; "),
                log: log_path,
            })
        }
    }

    fn stale_reason(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let entry = Self::read_ledger(ctx).ok()?.remove(&spec.name)?;
        let m = self.machine(ctx);
        let targets = self.targets(&m, spec, &mut String::new()).ok()?;
        let kind = self.method(spec);
        let missing: Vec<&str> = targets
            .iter()
            .filter(|t| {
                !entry
                    .writes
                    .iter()
                    .any(|w| w.browser == t.browser && w.id == t.id && w.kind == kind)
            })
            .map(|t| t.browser)
            .collect();
        if !missing.is_empty() {
            return Some(format!("not set up for {}", missing.join(", ")));
        }
        // Writes for a browser the package no longer targets (dropped from `browsers`, or no
        // longer installed): reinstalling removes them.
        let mut extra: Vec<&str> = Vec::new();
        for w in &entry.writes {
            let wanted = targets
                .iter()
                .any(|t| w.browser == t.browser && w.id == t.id && w.kind == kind);
            if !wanted && !extra.contains(&w.browser.as_str()) {
                extra.push(&w.browser);
            }
        }
        (!extra.is_empty()).then(|| format!("still set up for {}", extra.join(", ")))
    }

    fn pending_restart(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let entry = Self::read_ledger(ctx).ok()?.remove(&spec.name)?;
        let m = self.machine(ctx);
        let mut waiting: Vec<&str> = Vec::new();
        for w in &entry.writes {
            if browsers::seen(&m, &w.browser, &w.id, &entry.profiles).is_none()
                && !waiting.contains(&w.browser.as_str())
            {
                waiting.push(&w.browser);
            }
        }
        (!waiting.is_empty()).then(|| format!("restart {}", waiting.join(", ")))
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        Ok(Vec::new())
    }

    fn owner_of(&self, ctx: &Ctx, paths: &[PathBuf]) -> Result<BTreeMap<PathBuf, String>> {
        let ledger = Self::read_ledger(ctx)?;
        Ok(paths
            .iter()
            .filter_map(|p| {
                ledger
                    .iter()
                    .find(|(_, e)| e.writes.iter().any(|w| Path::new(&w.target) == p))
                    .map(|(n, _)| (p.clone(), n.clone()))
            })
            .collect())
    }
}

impl BrowserExtProvider {
    fn found(&self, m: &Machine) -> Availability {
        BROWSERS
            .iter()
            .find(|b| m.present(b))
            .map_or(Availability::Unsupported, |b| Availability::Ready {
                bin_path: m.profile_root(b),
            })
    }
}
