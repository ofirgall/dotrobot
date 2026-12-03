//! Roots: the checkouts dots can apply from (ARCHITECTURE.md section 11).
//!
//! `<state>/active` is a symlink to the active checkout and every link dots makes goes through
//! it, so `dots use` switches the whole machine with one atomic swap of that pointer, then
//! reconciles the files that exist in only one of the two roots. `state.json` keeps the known
//! roots (`id -> path, name, branch, last used`) and the previous one for `dots use -`.
//!
//! The main root (machine.toml `root`) is always id and name `main`. Another root gets the id
//! `wt-<hash of its path>` and, as its name, its branch with `/` written as `-` (`try/zellij`
//! is `try-zellij`), so `dots use try-zellij`, `dots use zellij` and `dots use try/zellij` all
//! find it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use dots_core::{Diagnostic, Dirs};
use dots_engine::{RootRec, State, rfc3339};

/// Which root a `MachineCtx` is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootIdent {
    /// The key in `state.json` and in `gen/<id>/`.
    pub id: String,
    /// What `dots use` accepts and the journal records.
    pub name: String,
    /// The active root's directory is gone (the root in use is `main` instead).
    pub missing: Option<PathBuf>,
}

impl RootIdent {
    pub fn main() -> Self {
        RootIdent {
            id: "main".into(),
            name: "main".into(),
            missing: None,
        }
    }
}

pub fn canon(p: &Path) -> PathBuf {
    dots_core::paths::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn same(a: &Path, b: &Path) -> bool {
    a == b || canon(a) == canon(b)
}

/// Where `<state>/active` points, if it is a link.
pub fn active_target(dirs: &Dirs) -> Option<PathBuf> {
    let link = dirs.active();
    let t = std::fs::read_link(&link).ok()?;
    Some(if t.is_absolute() {
        t
    } else {
        link.parent().map_or(t.clone(), |p| p.join(&t))
    })
}

pub enum Selected {
    /// The pointer is not one dots switched, or is absent: use the main root.
    Main,
    Use(PathBuf),
    /// A root dots switched to, whose directory is gone.
    Missing(PathBuf),
}

/// The root to use when nothing says otherwise. `<state>/active` is also created lazily by the
/// first `apply`, pointing at the main root; a pointer to anything dots did not register (a
/// checkout moved by hand, an old `--root` run) is ignored so machine.toml `root` keeps
/// deciding.
pub fn selected(dirs: &Dirs, state: &State, main: &Path) -> Selected {
    let Some(t) = active_target(dirs) else {
        return Selected::Main;
    };
    if same(&t, main) {
        return Selected::Main;
    }
    if !state.roots.values().any(|r| same(Path::new(&r.path), &t)) {
        return Selected::Main;
    }
    if t.is_dir() {
        Selected::Use(t)
    } else {
        Selected::Missing(t)
    }
}

pub fn identify(state: &State, main: &Path, root: &Path) -> RootIdent {
    if same(root, main) {
        return RootIdent::main();
    }
    match state
        .roots
        .iter()
        .find(|(_, r)| same(Path::new(&r.path), root))
    {
        Some((id, r)) => RootIdent {
            id: id.clone(),
            name: r.name.clone(),
            missing: None,
        },
        None => RootIdent::main(),
    }
}

pub fn missing_warning(state: &State, gone: &Path) -> Diagnostic {
    let name = state
        .roots
        .values()
        .find(|r| same(Path::new(&r.path), gone))
        .map_or("the active root", |r| r.name.as_str());
    Diagnostic::from_code(
        "active-root-missing",
        &[("name", name), ("path", &gone.display().to_string())],
    )
}

// -------------------------------------------------------------------------------------- git

/// Run git in `dir`; the trimmed stdout, or what git said on stderr.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        Err(if err.is_empty() {
            format!("git {} failed", args.join(" "))
        } else {
            err.to_string()
        })
    }
}

pub fn branch_of(dir: &Path) -> Option<String> {
    git(dir, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .filter(|b| !b.is_empty())
}

/// Every worktree of the repo at `main` (the main checkout first): path and branch.
pub fn worktrees(main: &Path) -> Vec<(PathBuf, Option<String>)> {
    let Ok(text) = git(main, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, Option<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            out.push((PathBuf::from(p), None));
        } else if let Some(b) = line.strip_prefix("branch ")
            && let Some(last) = out.last_mut()
        {
            last.1 = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
        }
    }
    out
}

// ---------------------------------------------------------------------------------- registry

/// The name a branch gives its root: `try/zellij` is `try-zellij`.
pub fn name_for(branch: Option<&str>, path: &Path) -> String {
    match branch {
        Some(b) => b.replace('/', "-"),
        None => path
            .file_name()
            .map_or("root".into(), |n| n.to_string_lossy().into_owned()),
    }
}

fn id_for(path: &Path) -> String {
    let h = dots_files::sha256_hex(canon(path).to_string_lossy().as_bytes());
    format!("wt-{}", &h[..8])
}

/// Add (or refresh) `path` in the registry; the id.
pub fn register(state: &mut State, main: &Path, path: &Path, branch: Option<String>) -> String {
    let id = if same(path, main) {
        "main".to_string()
    } else {
        state
            .roots
            .iter()
            .find(|(_, r)| same(Path::new(&r.path), path))
            .map_or_else(|| id_for(path), |(id, _)| id.clone())
    };
    let name = if id == "main" {
        "main".to_string()
    } else {
        state.roots.get(&id).map_or_else(
            || {
                let base = name_for(branch.as_deref(), path);
                let taken = |n: &str| state.roots.values().any(|r| r.name == n) || n == "main";
                let mut n = base.clone();
                let mut i = 2;
                while taken(&n) {
                    n = format!("{base}-{i}");
                    i += 1;
                }
                n
            },
            |r| r.name.clone(),
        )
    };
    let last_used = state.roots.get(&id).and_then(|r| r.last_used.clone());
    state.roots.insert(
        id.clone(),
        RootRec {
            path: path.display().to_string(),
            name,
            branch,
            last_used,
        },
    );
    id
}

pub fn touch(state: &mut State, id: &str) {
    if let Some(r) = state.roots.get_mut(id) {
        r.last_used = Some(rfc3339(SystemTime::now()));
    }
}

/// One root `dots use` could switch to.
#[derive(Debug, Clone)]
pub struct Known {
    pub id: Option<String>,
    pub name: String,
    pub path: PathBuf,
    pub branch: Option<String>,
    pub last_used: Option<String>,
}

/// The registry plus the worktrees git knows that dots has not used yet. The main root is
/// always first.
pub fn known(state: &State, main: &Path) -> Vec<Known> {
    let mut out: Vec<Known> = Vec::new();
    let rec = state.roots.get("main");
    out.push(Known {
        id: Some("main".into()),
        name: "main".into(),
        path: main.to_path_buf(),
        branch: branch_of(main).or_else(|| rec.and_then(|r| r.branch.clone())),
        last_used: rec.and_then(|r| r.last_used.clone()),
    });
    for (id, r) in &state.roots {
        if id == "main" {
            continue;
        }
        out.push(Known {
            id: Some(id.clone()),
            name: r.name.clone(),
            path: PathBuf::from(&r.path),
            branch: r.branch.clone(),
            last_used: r.last_used.clone(),
        });
    }
    for (path, branch) in worktrees(main) {
        if out.iter().any(|k| same(&k.path, &path)) {
            continue;
        }
        let mut name = name_for(branch.as_deref(), &path);
        if out.iter().any(|k| k.name == name) {
            name = format!("{name}-{}", &id_for(&path)[3..7]);
        }
        out.push(Known {
            id: None,
            name,
            path,
            branch,
            last_used: None,
        });
    }
    out
}

fn expand_path(spec: &str, home: &Path) -> PathBuf {
    match spec {
        "~" => home.to_path_buf(),
        s => match s.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(s),
        },
    }
}

/// A root named on the command line (`use`, `diff`): a known name or branch, `try/x` or just
/// `x` for a trial, or a path to a checkout. `-` is the previous root.
pub fn resolve(
    dirs: &Dirs,
    state: &State,
    main: &Path,
    spec: &str,
) -> Result<Known, Box<Diagnostic>> {
    let all = known(state, main);
    if spec == "-" {
        let prev = state
            .previous_root
            .as_deref()
            .and_then(|id| all.iter().find(|k| k.id.as_deref() == Some(id)));
        return prev
            .cloned()
            .ok_or_else(|| Box::new(Diagnostic::from_code("no-previous-root", &[])));
    }
    let by = |f: &dyn Fn(&Known) -> bool| all.iter().find(|k| f(k)).cloned();
    let basename = |k: &Known| {
        k.path
            .file_name()
            .is_some_and(|n| n.to_string_lossy() == spec)
    };
    let found = by(&|k| k.name == spec || k.id.as_deref() == Some(spec))
        .or_else(|| by(&|k| k.branch.as_deref() == Some(spec)))
        .or_else(|| by(&|k| k.branch.as_deref() == Some(&format!("try/{spec}"))))
        .or_else(|| by(&|k| k.name == format!("try-{spec}")))
        .or_else(|| by(&basename));
    if let Some(k) = found {
        return Ok(k);
    }
    // A path to a checkout.
    let p = expand_path(spec, &dirs.home);
    if p.is_dir() {
        let path = std::path::absolute(&p).unwrap_or(p);
        if let Some(k) = all.iter().find(|k| same(&k.path, &path)) {
            return Ok(k.clone());
        }
        let branch = branch_of(&path);
        return Ok(Known {
            id: None,
            name: name_for(branch.as_deref(), &path),
            path,
            branch,
            last_used: None,
        });
    }
    let names: Vec<String> = all.iter().map(|k| k.name.clone()).collect();
    Err(Box::new(Diagnostic::from_code(
        "unknown-root",
        &[("name", spec), ("known", &names.join(", "))],
    )))
}
