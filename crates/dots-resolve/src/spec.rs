//! The one place a `[providers.<id>]` table becomes a provider [`Spec`].

use std::path::Path;

use dots_model::ProviderConfig;
use dots_providers::Spec;

/// The provider-native package (`native` is the `name` override or the package name) with its
/// typed options. `cfg` is `None` for a package that names no `[providers.<id>]` table.
pub fn spec_for(native: &str, cfg: Option<&ProviderConfig>) -> Spec {
    spec_for_in(native, cfg, None)
}

/// Like [`spec_for`], with the package directory (`pkg_dir` option) that a cargo or uv `path`
/// source is relative to.
pub fn spec_for_in(native: &str, cfg: Option<&ProviderConfig>, pkg_dir: Option<&Path>) -> Spec {
    let mut s = Spec::new(native);
    let b = |v: bool| if v { "true" } else { "false" };
    match cfg {
        Some(ProviderConfig::Brew(c)) => {
            if c.cask {
                s = s.opt("cask", "true");
            }
            if let Some(t) = &c.tap {
                s = s.source(t);
            }
        }
        Some(ProviderConfig::Apt(c)) => {
            if let Some(p) = &c.ppa {
                s = s.source(p);
            }
            if let Some(r) = &c.repo {
                for (k, v) in [
                    ("repo.ppa", &r.ppa),
                    ("repo.url", &r.url),
                    ("repo.suite", &r.suite),
                    ("repo.key", &r.key),
                    ("repo.fingerprint", &r.fingerprint),
                ] {
                    if let Some(v) = v {
                        s = s.opt(k, v);
                    }
                }
                match &r.components {
                    Some(c) if c.is_empty() => s = s.opt("repo.flat", "true"),
                    Some(c) => s = s.opt("repo.components", &c.join(",")),
                    None => {}
                }
                if r.flat {
                    s = s.opt("repo.flat", "true");
                }
            }
            if let Some(p) = &c.pin {
                if let Some(o) = &p.origin {
                    s = s.opt("pin.origin", o);
                }
                if let Some(n) = p.priority {
                    s = s.opt("pin.priority", &n.to_string());
                }
            }
        }
        Some(ProviderConfig::Cargo(c)) => {
            if let Some(l) = c.locked {
                s = s.opt("locked", b(l));
            }
            if let Some(g) = &c.git {
                s = s.opt("git", g);
            }
            if let Some(r) = &c.rev {
                s = s.opt("rev", r);
            }
            if let Some(br) = &c.branch {
                s = s.opt("branch", br);
            }
            if !c.features.is_empty() {
                s = s.opt("features", &c.features.join(","));
            }
            if let Some(p) = &c.path {
                s = s.opt("path", p);
            }
            if c.git_fetch_with_cli {
                s = s.opt("git_fetch_with_cli", "true");
            }
            if let Some(m) = &c.min_rev {
                s = s.opt("min_rev", m);
            }
            if c.pin_on_commit {
                s = s.opt("pin_on_commit", "true");
            }
        }
        Some(ProviderConfig::Uv(c)) => {
            if let Some(k) = &c.kind {
                s = s.opt("kind", k);
            }
            if let Some(p) = &c.python {
                s = s.opt("python", p);
            }
            if let Some(r) = &c.requirements {
                s = s.opt("requirements", r);
            }
            if let Some(p) = &c.path {
                s = s.opt("path", p);
            }
            if let Some(g) = &c.git {
                s = s.opt("git", g);
            }
            if let Some(r) = &c.rev {
                s = s.opt("rev", r);
            }
            if c.git_fetch_with_cli {
                s = s.opt("git_fetch_with_cli", "true");
            }
            if c.break_system_packages {
                s = s.opt("break_system_packages", "true");
            }
        }
        Some(ProviderConfig::Plain { config: c, .. }) => {
            if let Some(b) = &c.bucket {
                s = s.source(b);
            }
            if let Some(u) = &c.bucket_url {
                s = s.opt("bucket_url", u);
            }
            if let Some(o) = &c.installer_override {
                s = s.opt("override", o);
            }
            if !c.args.is_empty() {
                // Unit separator: arguments may contain any visible character.
                s = s.opt("args", &c.args.join("\u{1f}"));
            }
        }
        Some(ProviderConfig::VscodeExt(c)) => {
            if let Some(b) = &c.bin {
                s = s.opt("bin", b);
            }
            if let Some(v) = &c.vsix {
                s = s.opt("vsix", v);
            }
        }
        // `plugin` is always set (default: the native name). `source_kind` is `github` or
        // `directory` and `source` the repo or the raw path (`~` kept); `ref` only for github.
        Some(ProviderConfig::ClaudePlugin(c)) => {
            // `native` is the plugin id `<plugin>@<marketplace>` once the loader has set it.
            let default = native.split_once('@').map_or(native, |(p, _)| p);
            s = s.opt("plugin", c.plugin.as_deref().unwrap_or(default));
            if let Some(m) = &c.marketplace {
                s = s.opt("marketplace", m);
            }
            if let Some(src) = &c.source {
                match (&src.github, &src.directory) {
                    (Some(g), None) => {
                        s = s.opt("source_kind", "github").opt("source", g);
                        if let Some(r) = &src.git_ref {
                            s = s.opt("ref", r);
                        }
                    }
                    (None, Some(d)) => {
                        s = s.opt("source_kind", "directory").opt("source", d);
                    }
                    // Both or neither: `dots lint` rejects it; forward nothing.
                    _ => {}
                }
            }
            s = s.opt("enabled", b(c.enabled.unwrap_or(true)));
            if let Some(m) = &c.min_rev {
                s = s.opt("min_rev", m);
            }
            if c.pin_on_commit {
                s = s.opt("pin_on_commit", "true");
            }
        }
        Some(ProviderConfig::BrowserExt(c)) => {
            let sep = dots_providers::font::LIST_SEP.to_string();
            for (k, v) in [
                ("chrome", &c.chrome),
                ("edge", &c.edge),
                ("firefox", &c.firefox),
                ("brave", &c.brave),
                ("chromium", &c.chromium),
                ("method", &c.method),
            ] {
                if let Some(v) = v {
                    s = s.opt(k, v);
                }
            }
            if !c.browsers.is_empty() {
                s = s.opt("browsers", &c.browsers.join(&sep));
            }
            if !c.profiles.is_empty() {
                s = s.opt("profiles", &c.profiles.join(&sep));
            }
            if !c.managed.is_empty() {
                let table: serde_json::Map<String, serde_json::Value> = c
                    .managed
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                s = s.opt("managed", &serde_json::Value::Object(table).to_string());
            }
        }
        Some(ProviderConfig::Font(c)) => {
            let sep = dots_providers::font::LIST_SEP.to_string();
            for (k, v) in [
                ("src", &c.src),
                ("url", &c.url),
                ("source", &c.source),
                ("asset", &c.asset),
                ("sha256", &c.sha256),
                ("version", &c.version),
            ] {
                if let Some(v) = v {
                    s = s.opt(k, v);
                }
            }
            if !c.files.is_empty() {
                s = s.opt("files", &c.files.join(&sep));
            }
            if !c.exclude.is_empty() {
                s = s.opt("exclude", &c.exclude.join(&sep));
            }
        }
        Some(ProviderConfig::Git(c)) => {
            if let Some(u) = &c.url {
                s = s.opt("url", u);
            }
            if let Some(r) = &c.rev {
                s = s.opt("rev", r);
            }
            // The working-copy keys: a clone the user edits, built after each update.
            for (k, v) in [
                ("branch", &c.branch),
                ("build", &c.build),
                ("check", &c.check),
                ("uninstall", &c.uninstall),
                ("shell", &c.shell),
                ("timeout", &c.timeout),
            ] {
                if let Some(v) = v {
                    s = s.opt(k, v);
                }
            }
            if let Some(m) = &c.min_rev {
                s = s.opt("min_rev", m);
            }
            if c.pin_on_commit {
                s = s.opt("pin_on_commit", "true");
            }
        }
        Some(ProviderConfig::Script(c)) => {
            if let Some(r) = &c.repo {
                s = s.opt("repo", r);
            }
            if let Some(m) = &c.min_rev {
                s = s.opt("min_rev", m);
            }
            if c.pin_on_commit {
                s = s.opt("pin_on_commit", "true");
            }
        }
        // A user-defined provider: its block's own keys (`source`, ...) are options the
        // declaration's placeholders read. The common keys are handled elsewhere.
        Some(ProviderConfig::Custom { table, .. }) => {
            for (k, v) in table.as_object().into_iter().flatten() {
                if matches!(k.as_str(), "name" | "bin" | "bins" | "shim" | "when") {
                    continue;
                }
                match v {
                    serde_json::Value::String(t) => s = s.opt(k, t),
                    serde_json::Value::Bool(x) => s = s.opt(k, b(*x)),
                    serde_json::Value::Number(n) => s = s.opt(k, &n.to_string()),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    if let Some(d) = pkg_dir
        && (s.opts.contains_key("path")
            || s.opts.contains_key("requirements")
            || s.opts.contains_key("vsix")
            || s.opts.contains_key("src"))
    {
        s = s.opt("pkg_dir", &d.to_string_lossy());
    }
    s
}
