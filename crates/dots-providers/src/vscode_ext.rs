//! The `vscode-ext` provider: VS Code extensions and those of its forks.
//!
//! * A package is an extension id, `publisher.name` (`[providers.vscode-ext] name = "..."`, or the
//!   package name). Ids are case-insensitive: the native name is the lowercase id, and
//!   `installed()` keys are lowercase.
//! * `installed()` makes ONE `<bin> --list-extensions --show-versions` call per binary. Instances
//!   made with [`VscodeExtProvider::for_bin`] and cloned share that one read, so ten packages for
//!   `cursor` cost one call; any `exec` drops it.
//! * `bin = "cursor"` (or `codium`, `code-insiders`, a path) selects a fork's CLI. The CLI is
//!   found in the editor's known install locations, never through `PATH`; on Windows it is the
//!   `code.cmd` launcher.
//! * Install is `--install-extension <id>[@<version>]`, a version being a pin (`--force` makes a
//!   different installed version give way); upgrade is `--install-extension <id> --force`;
//!   uninstall is `--uninstall-extension <id>`. VS Code has no way to hold an extension back, so
//!   `Caps::pin` is false.
//! * `vsix = "path"` installs a local `.vsix` file instead of a marketplace id (a relative path
//!   is relative to the package directory).
//! * `latest()` knows nothing: the marketplace has no CLI query, and VS Code updates
//!   extensions itself.
//!
//! # The `.vsix` hand-off from `archive`
//!
//! The `archive` provider downloads and verifies an asset, then picks the install step by asset
//! type. For a `.vsix` it calls [`VscodeExtProvider::install_vsix`] with the downloaded file and
//! the editor's CLI (default `code`). That entry point is the whole seam: it needs only a local
//! file. (`archive` was built in parallel and was not merged when this landed, so nothing calls
//! it yet beyond the tests.)

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_facts::Facts;

use crate::cargo::{command_env, exec_action};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// The CLI used when a package names none.
pub const DEFAULT_BIN: &str = "code";

type Listing = Arc<Mutex<Option<BTreeMap<String, Installed>>>>;

#[derive(Debug, Clone)]
pub struct VscodeExtProvider {
    /// The CLI as named: `code`, `cursor`, or a path.
    bin_name: String,
    /// `bin_name` resolved to a file, else the bare name.
    bin: PathBuf,
    /// The last successful listing; shared by clones, dropped by `exec`.
    listing: Listing,
}

impl Default for VscodeExtProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl VscodeExtProvider {
    /// A bare `code`, not resolved: fine for previews, not for `exec`.
    pub fn new() -> Self {
        Self::for_bin_name(DEFAULT_BIN)
    }

    fn for_bin_name(name: &str) -> Self {
        VscodeExtProvider {
            bin_name: name.to_string(),
            bin: PathBuf::from(name),
            listing: Listing::default(),
        }
    }

    /// The default CLI (`code`), found from the context.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        Self::for_bin(ctx, DEFAULT_BIN)
    }

    /// The CLI `bin` (`cursor`, `codium`, `code-insiders`, a path), found from the context. Clone
    /// the result for every package using it: clones share one `installed()` read.
    pub fn for_bin(ctx: &Ctx, bin: &str) -> Self {
        let mut p = Self::for_bin_name(bin);
        if let Some(found) = resolve_bin(&ctx.home, &ctx.env, bin) {
            p.bin = found;
        }
        p
    }

    /// The resolved CLI, when there is one on this machine.
    fn resolved(&self, ctx: &Ctx) -> Option<PathBuf> {
        if self.bin.is_absolute() {
            return Some(self.bin.clone());
        }
        resolve_bin(&ctx.home, &ctx.env, &self.bin_name)
    }

    fn run(&self, ctx: &Ctx, bin: PathBuf, args: &[&str]) -> Result<crate::Output> {
        let mut cmd = Cmd::new(bin)
            .args(args.iter().copied())
            .envs(&command_env(ctx, None));
        // An editor's CLI starts the editor's runtime: seconds, not milliseconds.
        cmd.timeout = Some(ctx.query_timeout.max(std::time::Duration::from_secs(120)));
        ctx.runner.run(&cmd)
    }

    /// Install a local `.vsix` file: `<bin> --install-extension <file> --force`.
    ///
    /// The entry point of the `archive` hand-off (see the module docs). Logs like any `exec`.
    pub fn install_vsix(&self, ctx: &Ctx, file: &Path) -> Result<Outcome> {
        if !ctx.dry_run && !file.is_file() {
            return Err(ProviderError::Other(format!(
                "vsix file {} does not exist",
                file.display()
            )));
        }
        let stem = file
            .file_stem()
            .map_or_else(|| "vsix".into(), |s| s.to_string_lossy().into_owned());
        let spec = Spec::new(&stem.to_lowercase()).opt("vsix", &file.to_string_lossy());
        let op = Op {
            kind: OpKind::Install,
            spec,
            version: None,
        };
        let actions = self.plan(&[op])?;
        self.exec(ctx, &actions[0])
    }

    /// The program a planned command starts: this instance's CLI, or the spec's own `bin`.
    fn program_for(&self, spec: &Spec) -> String {
        match spec.get("bin") {
            Some(b) if b != self.bin_name => b.to_string(),
            _ => self.bin.to_string_lossy().into_owned(),
        }
    }
}

/// The names a CLI goes by on disk.
fn file_names(bin: &str, windows: bool) -> Vec<String> {
    if windows {
        vec![format!("{bin}.cmd"), format!("{bin}.exe")]
    } else {
        vec![bin.to_string()]
    }
}

/// Where each editor's CLI lives: the app bundle (macOS), the package's own directory (Linux),
/// the install directory (Windows), then the places a user links it to.
fn candidates(
    home: &Path,
    env: &BTreeMap<String, String>,
    bin: &str,
    windows: bool,
) -> Vec<PathBuf> {
    let var = |k: &str, fallback: PathBuf| -> PathBuf {
        env.get(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                if windows {
                    std::env::var_os(k).map(PathBuf::from)
                } else {
                    None
                }
            })
            .unwrap_or(fallback)
    };
    // (macOS app, Linux dir under /usr/share and /opt, Windows install dir under Programs).
    let (app, share, win): (&str, &str, &str) = match bin {
        "code" => ("Visual Studio Code", "code", "Microsoft VS Code"),
        "code-insiders" => (
            "Visual Studio Code - Insiders",
            "code-insiders",
            "Microsoft VS Code Insiders",
        ),
        "codium" => ("VSCodium", "codium", "VSCodium"),
        "cursor" => ("Cursor", "cursor", "cursor"),
        "windsurf" => ("Windsurf", "windsurf", "Windsurf"),
        _ => ("", "", ""),
    };
    let names = file_names(bin, windows);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if !app.is_empty() {
        for apps in [PathBuf::from("/Applications"), home.join("Applications")] {
            dirs.push(apps.join(format!("{app}.app/Contents/Resources/app/bin")));
        }
        for root in ["/usr/share", "/opt"] {
            dirs.push(Path::new(root).join(share).join("bin"));
        }
        let local = var("LOCALAPPDATA", home.join("AppData/Local")).join("Programs");
        let files = var("ProgramFiles", PathBuf::from("C:/Program Files"));
        for base in [local, files] {
            // VS Code and VSCodium put the launcher in `bin`; Cursor under `resources/app/bin`.
            dirs.push(base.join(win).join("bin"));
            dirs.push(base.join(win).join("resources/app/bin"));
        }
    }
    for d in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/snap/bin",
    ] {
        dirs.push(PathBuf::from(d));
    }
    dirs.push(home.join(".local/bin"));
    dirs.push(home.join("bin"));
    dirs.into_iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .collect()
}

/// The CLI `bin` names: a path as it is, else the first known install location that has it.
/// Never found through `PATH`.
fn resolve_bin(home: &Path, env: &BTreeMap<String, String>, bin: &str) -> Option<PathBuf> {
    let direct = Path::new(bin);
    if direct.components().count() > 1 || direct.is_absolute() {
        return direct.is_file().then(|| crate::cargo::native(direct));
    }
    candidates(home, env, bin, cfg!(windows))
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| crate::cargo::native(&p))
}

/// The editor whose package bootstraps a missing CLI, for the ones with a conventional package.
fn bootstrap_pkg(bin: &str) -> Option<&'static str> {
    match bin {
        "code" => Some("vscode"),
        "cursor" => Some("cursor"),
        "codium" => Some("vscodium"),
        _ => None,
    }
}

impl Provider for VscodeExtProvider {
    fn id(&self) -> &'static str {
        "vscode-ext"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::Yes,
            // VS Code updates extensions on its own; there is no way to hold one back.
            pin: false,
            needs_root: false,
            uninstall: true,
            // Two CLI invocations racing on the extensions directory can corrupt it.
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        let found = resolve_bin(Path::new(&facts.home), &BTreeMap::new(), &self.bin_name);
        self.availability_of(found)
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        self.availability_of(self.resolved(ctx))
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        if let Ok(guard) = self.listing.lock()
            && let Some(map) = guard.as_ref()
        {
            return Ok(map.clone());
        }
        // No editor yet, so no extensions: its package is what makes the CLI appear.
        let Some(bin) = self.resolved(ctx) else {
            return Ok(BTreeMap::new());
        };
        let out = self.run(ctx, bin, &["--list-extensions", "--show-versions"])?;
        if !out.success() {
            return Err(ProviderError::CommandFailed {
                command: format!("{} --list-extensions --show-versions", self.bin_name),
                status: out.status,
            });
        }
        let map = parse_list(&out.stdout);
        if let Ok(mut guard) = self.listing.lock() {
            *guard = Some(map.clone());
        }
        Ok(map)
    }

    fn latest(&self, _ctx: &Ctx, _specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        Ok(BTreeMap::new())
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        ops.iter()
            .map(|op| {
                let id = op.spec.name.to_lowercase();
                let mut a = vec![self.program_for(&op.spec)];
                match op.kind {
                    OpKind::Install | OpKind::Upgrade => {
                        a.push("--install-extension".into());
                        let vsix = op.spec.get("vsix").map(|f| {
                            let f = Path::new(f);
                            match op.spec.get("pkg_dir") {
                                Some(d) if f.is_relative() => Path::new(d).join(f),
                                _ => f.to_path_buf(),
                            }
                        });
                        let force = match (&vsix, &op.version) {
                            (Some(f), _) => {
                                a.push(f.to_string_lossy().into_owned());
                                true
                            }
                            (None, Some(v)) => {
                                a.push(format!("{id}@{v}"));
                                true
                            }
                            (None, None) => {
                                a.push(id);
                                false
                            }
                        };
                        if force || op.kind == OpKind::Upgrade {
                            a.push("--force".into());
                        }
                    }
                    OpKind::Remove => a.extend(["--uninstall-extension".into(), id]),
                    OpKind::Pin | OpKind::Unpin => {
                        return Err(ProviderError::Other(
                            "vscode-ext cannot pin: VS Code has no way to hold an extension back; pin a version with `version` instead".into(),
                        ));
                    }
                }
                Ok(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv: a,
                    needs_root: false,
                })
            })
            .collect()
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let mut action = action.clone();
        // A planned bare name (a preview, or a spec's own `bin`) resolves now.
        if let Some(first) = action.argv.first().cloned()
            && Path::new(&first).components().count() == 1
        {
            match resolve_bin(&ctx.home, &ctx.env, &first) {
                Some(b) => action.argv[0] = b.to_string_lossy().into_owned(),
                None if ctx.dry_run => {}
                None => {
                    return Err(ProviderError::Unavailable {
                        provider: "vscode-ext".into(),
                        reason: format!("`{first}` not found in its known locations"),
                    });
                }
            }
        }
        if !ctx.dry_run
            && let Ok(mut guard) = self.listing.lock()
        {
            *guard = None;
        }
        exec_action(ctx, &action, None, &[])
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        // An extension puts nothing on PATH.
        Ok(Vec::new())
    }
}

impl VscodeExtProvider {
    fn availability_of(&self, found: Option<PathBuf>) -> Availability {
        match (found, bootstrap_pkg(&self.bin_name)) {
            (Some(bin_path), _) => Availability::Ready { bin_path },
            (None, Some(pkg)) => Availability::Bootstrap { pkg: pkg.into() },
            (None, None) => Availability::Unsupported,
        }
    }
}

/// `--list-extensions --show-versions`: one `publisher.name@version` per line. Lines that are not
/// that (a warning the CLI printed to stdout) are skipped.
fn parse_list(text: &str) -> BTreeMap<String, Installed> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((id, rest)) = line.split_once('@') else {
            continue;
        };
        let version = rest.split('@').next().unwrap_or("");
        if id.is_empty() || version.is_empty() || line.contains(char::is_whitespace) {
            continue;
        }
        map.insert(
            id.to_lowercase(),
            Installed {
                version: version.to_string(),
                pinned: false,
                source: None,
            },
        );
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_is_lowercased_and_skips_noise() {
        let m = parse_list(
            "Warning: something\nms-python.python@2024.1.1\nGitHub.copilot@1.2.3@linux-x64\n\n",
        );
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(m["ms-python.python"].version, "2024.1.1");
        assert_eq!(m["github.copilot"].version, "1.2.3");
    }

    #[test]
    fn windows_launchers_are_cmd_files() {
        let env = BTreeMap::from([(
            "LOCALAPPDATA".to_string(),
            r"C:\Users\x\AppData\Local".into(),
        )]);
        let c = candidates(Path::new(r"C:\Users\x"), &env, "code", true);
        assert!(
            c.iter()
                .any(|p| p.ends_with("Microsoft VS Code/bin/code.cmd")),
            "{c:?}"
        );
        assert!(c.iter().all(|p| p.extension().is_some()));
        let cursor = candidates(Path::new("/h"), &BTreeMap::new(), "cursor", true);
        assert!(
            cursor
                .iter()
                .any(|p| p.ends_with("cursor/resources/app/bin/cursor.cmd"))
        );
    }

    #[test]
    fn macos_app_bundles_are_known() {
        let c = candidates(Path::new("/h"), &BTreeMap::new(), "cursor", false);
        assert!(c.contains(&PathBuf::from(
            "/Applications/Cursor.app/Contents/Resources/app/bin/cursor"
        )));
    }
}
