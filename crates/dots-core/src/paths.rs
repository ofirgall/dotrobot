//! Config, state, cache and data directories and the state-dir layout (design D6).

use std::io;
use std::path::{Path, PathBuf};

use crate::env::Env;

/// The four dots directories plus the (possibly redirected) home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    pub home: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    pub data: PathBuf,
}

impl Dirs {
    /// Resolve the directories.
    ///
    /// `--home <dir>` wins over everything: it redirects `~` and all four dirs under `<dir>`
    /// (flags beat environment variables). Otherwise each dir is `DOTS_<KIND>_DIR`, then
    /// `$XDG_<KIND>_HOME/dots` (absolute values only), then the default under `~`.
    pub fn resolve(home_flag: Option<&Path>, env: &dyn Env) -> Dirs {
        if let Some(home) = home_flag {
            return Dirs::under(home.to_path_buf());
        }
        let home = env
            .get("HOME")
            .or_else(|| env.get("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let pick = |dots_var: &str, xdg_var: &str, default: &str| -> PathBuf {
            if let Some(p) = absolute(env.get(dots_var)) {
                return p;
            }
            if let Some(p) = absolute(env.get(xdg_var)) {
                return p.join("dots");
            }
            join_slashed(&home, default).join("dots")
        };
        Dirs {
            config: pick("DOTS_CONFIG_DIR", "XDG_CONFIG_HOME", ".config"),
            state: pick("DOTS_STATE_DIR", "XDG_STATE_HOME", ".local/state"),
            cache: pick("DOTS_CACHE_DIR", "XDG_CACHE_HOME", ".cache"),
            data: pick("DOTS_DATA_DIR", "XDG_DATA_HOME", ".local/share"),
            home,
        }
    }

    fn under(home: PathBuf) -> Dirs {
        Dirs {
            config: join_slashed(&home, ".config/dots"),
            state: join_slashed(&home, ".local/state/dots"),
            cache: join_slashed(&home, ".cache/dots"),
            data: join_slashed(&home, ".local/share/dots"),
            home,
        }
    }

    /// Create all four directories. Nothing else in dots creates them implicitly.
    pub fn ensure_all(&self) -> io::Result<()> {
        for d in [&self.config, &self.state, &self.cache, &self.data] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    // Config dir.
    pub fn machine_toml(&self, override_path: Option<&Path>) -> PathBuf {
        override_path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.config.join("machine.toml"))
    }
    pub fn ui_toml(&self) -> PathBuf {
        self.config.join("ui.toml")
    }

    // State dir.
    pub fn state_json(&self) -> PathBuf {
        self.state.join("state.json")
    }
    pub fn journal(&self) -> PathBuf {
        self.state.join("journal.jsonl")
    }
    pub fn run_lock(&self) -> PathBuf {
        self.state.join("run.lock")
    }
    pub fn logs(&self, run_id: &str) -> PathBuf {
        self.state.join("logs").join(run_id)
    }
    pub fn backup(&self, run_id: &str) -> PathBuf {
        self.state.join("backup").join(run_id)
    }
    pub fn gen_dir(&self, root_id: &str) -> PathBuf {
        self.state.join("gen").join(root_id)
    }
    /// The active-root symlink.
    pub fn active(&self) -> PathBuf {
        self.state.join("active")
    }
    /// Generated env file for a shell: `sh`, `fish` or `ps1`.
    pub fn env_file(&self, shell: &str) -> PathBuf {
        self.state.join(format!("env.{shell}"))
    }

    /// What this machine reviewed of an upstream's code (`<state>/reviews/<alias>.json`). It is
    /// per machine on purpose: another machine pulling the same lock has not reviewed it.
    pub fn review_record(&self, alias: &str) -> PathBuf {
        let safe: String = alias
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.state.join("reviews").join(format!("{safe}.json"))
    }

    // Data dir.
    pub fn upstream(&self, alias: &str, rev: &str) -> PathBuf {
        self.data.join("upstreams").join(alias).join(rev)
    }

    // Cache dir.
    pub fn remotes(&self) -> PathBuf {
        self.cache.join("remotes")
    }
    pub fn latest_cache(&self) -> PathBuf {
        self.cache.join("latest")
    }
    pub fn installed_cache(&self) -> PathBuf {
        self.cache.join("installed")
    }
    /// Answers of the read-only questions a report asks besides `installed()`
    /// (`<cache>/probes/<key>.json`): availability probes, service managers.
    pub fn probe_cache(&self) -> PathBuf {
        self.cache.join("probes")
    }
}

/// `base` plus a `/`-separated relative path, component by component, so the result has the
/// host's separator throughout.
pub fn join_slashed(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    p.extend(rel.split('/').filter(|c| !c.is_empty()));
    p
}

/// `p` as text with `/` separators on every OS, for anything shown to the user or written
/// to a file that travels between machines (on Windows `\\` becomes `/`; elsewhere a
/// backslash is a legal file-name character and stays).
pub fn slashed(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

/// `fs::canonicalize` without the `\\?\` verbatim prefix Windows adds to a drive path. That
/// prefix defeats comparisons with the same path written normally (`strip_prefix(home)`), and
/// is rejected by tools such as git and most shells. A UNC path keeps its prefix.
pub fn canonicalize(p: &Path) -> io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    Ok(strip_verbatim(c))
}

fn strip_verbatim(c: PathBuf) -> PathBuf {
    match simplify_str(&c.to_string_lossy()) {
        std::borrow::Cow::Owned(s) => PathBuf::from(s),
        std::borrow::Cow::Borrowed(_) => c,
    }
}

/// `s` without a leading `\\?\` verbatim drive prefix (Windows only; a UNC path keeps its
/// prefix). Use it on any path text handed to git or shown to a user.
pub fn simplify_str(s: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows)
        && let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with("UNC\\")
    {
        return std::borrow::Cow::Owned(rest.to_string());
    }
    std::borrow::Cow::Borrowed(s)
}

/// [`simplify_str`] for a path.
pub fn simplify(p: &Path) -> PathBuf {
    strip_verbatim(p.to_path_buf())
}

fn absolute(v: Option<std::ffi::OsString>) -> Option<PathBuf> {
    v.map(PathBuf::from).filter(|p| p.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::MapEnv;

    #[test]
    fn defaults_under_home() {
        let d = Dirs::resolve(None, &MapEnv::new().with("HOME", "/h"));
        assert_eq!(d.config, Path::new("/h/.config/dots"));
        assert_eq!(d.state, Path::new("/h/.local/state/dots"));
        assert_eq!(d.cache, Path::new("/h/.cache/dots"));
        assert_eq!(d.data, Path::new("/h/.local/share/dots"));
    }

    #[test]
    fn xdg_then_dots_vars() {
        // Absolute means a drive letter on Windows.
        let abs = |p: &str| {
            if cfg!(windows) {
                format!("C:{p}")
            } else {
                p.to_string()
            }
        };
        let env = MapEnv::new()
            .with("HOME", "/h")
            .with("XDG_STATE_HOME", abs("/x/state"))
            .with("XDG_CONFIG_HOME", "relative-is-ignored")
            .with("DOTS_CACHE_DIR", abs("/c"));
        let d = Dirs::resolve(None, &env);
        assert_eq!(d.state, Path::new(&abs("/x/state/dots")));
        assert_eq!(d.config, Path::new("/h/.config/dots"));
        assert_eq!(d.cache, Path::new(&abs("/c")));
        let env = env.with("DOTS_STATE_DIR", abs("/s"));
        assert_eq!(Dirs::resolve(None, &env).state, Path::new(&abs("/s")));
    }

    #[test]
    fn canonicalize_has_no_verbatim_prefix() {
        let d = tempfile::tempdir().unwrap();
        let c = canonicalize(d.path()).unwrap();
        assert!(!c.to_string_lossy().starts_with(r"\\?\"), "{c:?}");
        assert!(c.is_dir());
        // The same directory reached through the plain path compares equal.
        assert_eq!(c, canonicalize(&c).unwrap());
    }

    #[test]
    fn home_flag_beats_env() {
        let env = MapEnv::new()
            .with("HOME", "/h")
            .with("DOTS_STATE_DIR", "/s");
        let d = Dirs::resolve(Some(Path::new("/tmp/x")), &env);
        assert_eq!(d.home, Path::new("/tmp/x"));
        for p in [&d.config, &d.state, &d.cache, &d.data] {
            assert!(p.starts_with("/tmp/x"), "{p:?}");
        }
    }

    #[test]
    fn ensure_all_stays_inside_home() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("h");
        let d = Dirs::resolve(Some(&home), &MapEnv::new().with("HOME", "/nonexistent"));
        d.ensure_all().unwrap();
        assert!(d.state.is_dir() && d.config.is_dir() && d.cache.is_dir() && d.data.is_dir());
        let top: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().collect();
        assert_eq!(top.len(), 1);
    }

    #[test]
    fn layout_names() {
        let d = Dirs::resolve(Some(Path::new("/h")), &MapEnv::new());
        assert_eq!(d.state_json(), Path::new("/h/.local/state/dots/state.json"));
        assert_eq!(
            d.env_file("fish"),
            Path::new("/h/.local/state/dots/env.fish")
        );
        assert_eq!(
            d.upstream("a", "r"),
            Path::new("/h/.local/share/dots/upstreams/a/r")
        );
        assert_eq!(d.latest_cache(), Path::new("/h/.cache/dots/latest"));
        assert_eq!(
            d.review_record("friend"),
            Path::new("/h/.local/state/dots/reviews/friend.json")
        );
        // An alias never escapes the directory.
        assert_eq!(
            d.review_record("../x/y"),
            Path::new("/h/.local/state/dots/reviews/.._x_y.json")
        );
    }
}
