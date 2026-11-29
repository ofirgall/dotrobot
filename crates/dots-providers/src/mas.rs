//! The `mas` provider (Mac App Store, macOS only).
//!
//! * Packages are named by their App Store id (`[providers.mas] id = "497799835"`).
//! * `installed()` is one `mas list` (`497799835  Xcode  (15.4)`).
//! * `latest()` is one `mas outdated` (`497799835  Xcode  (15.4 -> 16.0)`); an app it does not
//!   list is not known to be newer.
//! * `mas install <id>` and `mas upgrade <id>`. The store has no old versions, so an exact
//!   version cannot be installed, and `mas` cannot uninstall.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_facts::Facts;

use crate::cargo::{command_env, exec_action, first_file, resolve_bare};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

fn resolve_bin(home: &Path) -> Option<PathBuf> {
    first_file([
        PathBuf::from("/opt/homebrew/bin/mas"),
        PathBuf::from("/usr/local/bin/mas"),
        home.join(".local/bin/mas"),
    ])
}

fn availability(home: &Path, os: &str) -> Availability {
    if os != "macos" {
        return Availability::Unsupported;
    }
    match resolve_bin(home) {
        Some(bin_path) => Availability::Ready { bin_path },
        None => Availability::Bootstrap { pkg: "mas".into() },
    }
}

#[derive(Debug, Clone)]
pub struct MasProvider {
    bin: PathBuf,
}

impl Default for MasProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MasProvider {
    /// Plans a bare `mas` (not absolute): fine for previews, not for `exec`.
    pub fn new() -> Self {
        MasProvider {
            bin: PathBuf::from("mas"),
        }
    }

    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        MasProvider { bin: bin.into() }
    }

    pub fn for_ctx(ctx: &Ctx) -> Self {
        match resolve_bin(&ctx.home) {
            Some(b) => Self::with_bin(b),
            None => Self::new(),
        }
    }

    fn require(&self, ctx: &Ctx) -> Result<PathBuf> {
        resolve_bin(&ctx.home).ok_or_else(|| ProviderError::Unavailable {
            provider: "mas".into(),
            reason: "mas not found (brew install mas)".into(),
        })
    }

    fn query(&self, ctx: &Ctx, sub: &str) -> Result<crate::Output> {
        let bin = self.require(ctx)?;
        let cmd = Cmd::new(&bin)
            .args([sub])
            .envs(&command_env(ctx, bin.parent()));
        let out = ctx.runner.run(&cmd)?;
        if !out.success() {
            return Err(ProviderError::CommandFailed {
                command: cmd.line(),
                status: out.status,
            });
        }
        Ok(out)
    }
}

impl Provider for MasProvider {
    fn id(&self) -> &'static str {
        "mas"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::No,
            pin: false,
            needs_root: false,
            uninstall: false,
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        availability(Path::new(&facts.home), &facts.os)
    }

    fn availability_in(&self, ctx: &Ctx, facts: &Facts) -> Availability {
        availability(&ctx.home, &facts.os)
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        Ok(parse_list(&self.query(ctx, "list")?.stdout)
            .into_iter()
            .map(|(id, (_, v))| {
                (
                    id,
                    Installed {
                        version: v,
                        pinned: false,
                        source: None,
                    },
                )
            })
            .collect())
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        if ctx.offline || specs.is_empty() {
            return Ok(BTreeMap::new());
        }
        let out = self.query(ctx, "outdated")?;
        Ok(parse_outdated(&out.stdout)
            .into_iter()
            .filter(|(id, _)| specs.iter().any(|s| &s.name == id))
            .map(|(id, version)| (id, Latest { version }))
            .collect())
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let bin = self.bin.to_string_lossy().into_owned();
        ops.iter()
            .map(|op| {
                let id = &op.spec.name;
                if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
                    return Err(ProviderError::Other(format!(
                        "mas: `{id}` is not an App Store id (digits, e.g. id = \"497799835\")"
                    )));
                }
                let verb = match op.kind {
                    OpKind::Install | OpKind::Upgrade => {
                        if op.version.is_some() {
                            return Err(ProviderError::Other(
                                "mas cannot install a specific version: the App Store only \
                                 offers the latest"
                                    .into(),
                            ));
                        }
                        if op.kind == OpKind::Install {
                            "install"
                        } else {
                            "upgrade"
                        }
                    }
                    OpKind::Remove => {
                        return Err(ProviderError::Other(format!(
                            "mas cannot uninstall `{id}`: remove the app by hand"
                        )));
                    }
                    OpKind::Pin | OpKind::Unpin => {
                        return Err(ProviderError::Other("mas cannot pin apps".into()));
                    }
                };
                Ok(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv: vec![bin.clone(), verb.into(), id.clone()],
                    needs_root: false,
                })
            })
            .collect()
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let action = &resolve_bare(action, 0, "mas", resolve_bin(&ctx.home))?;
        let bin = Path::new(&action.argv[0]).parent().map(Path::to_path_buf);
        exec_action(ctx, action, bin.as_deref(), &[])
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        Ok(Vec::new())
    }
}

/// `497799835  Xcode                 (15.4)`: id, name, `(version)`. Returns id -> (name, version).
fn parse_list(text: &str) -> BTreeMap<String, (String, String)> {
    let mut map = BTreeMap::new();
    for l in text.lines() {
        let l = l.trim();
        let Some((id, rest)) = l.split_once(char::is_whitespace) else {
            continue;
        };
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let rest = rest.trim();
        let (name, version) = match rest.rfind('(') {
            Some(i) if rest.ends_with(')') => (
                rest[..i].trim().to_string(),
                rest[i + 1..rest.len() - 1].trim().to_string(),
            ),
            _ => (rest.to_string(), "unknown".to_string()),
        };
        map.insert(id.to_string(), (name, version));
    }
    map
}

/// `497799835  Xcode (15.4 -> 16.0)`: id -> the new version.
fn parse_outdated(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (id, rest) = l.split_once(char::is_whitespace)?;
            if !id.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let inner = rest.trim().strip_suffix(')')?;
            let (_, vers) = inner.rsplit_once('(')?;
            let (_, new) = vers.split_once("->")?;
            Some((id.to_string(), new.trim().to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_lines() {
        let m = parse_list(
            "497799835  Xcode                   (15.4)\n1295203466  Microsoft Remote Desktop  (10.9.9)\nnoise\n",
        );
        assert_eq!(m["497799835"], ("Xcode".into(), "15.4".into()));
        assert_eq!(m["1295203466"].0, "Microsoft Remote Desktop");
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn outdated_lines() {
        let v = parse_outdated("497799835 Xcode (15.4 -> 16.0)\n");
        assert_eq!(v, [("497799835".to_string(), "16.0".to_string())]);
    }
}
