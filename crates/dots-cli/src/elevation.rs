//! The elevated-session problem (Windows).
//!
//! A process at High integrity (an elevated shell, or an ssh session on an admin account)
//! cannot follow a symlink a Medium-integrity process created: Windows answers
//! `ERROR_UNTRUSTED_MOUNT_POINT` (448), which programs report as "failed to stat ..." on the
//! link. Everything dots linked from a normal shell then looks broken to an elevated one, so
//! `plan` and `apply` refuse with `elevated-untrusted-links` when this process is elevated and
//! a link dots owns fails that way. `DOTS_ALLOW_ELEVATED=1` is the escape hatch. `doctor`
//! reports the same links.

use std::path::{Path, PathBuf};

use dots_core::{Diagnostic, Dirs, Env};

/// `ERROR_UNTRUSTED_MOUNT_POINT`.
pub const UNTRUSTED_MOUNT_POINT: i32 = 448;

/// Is this process elevated? `whoami /groups` lists the High mandatory level (`S-1-16-12288`)
/// for an elevated token.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    std::process::Command::new("whoami")
        .arg("/groups")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("S-1-16-12288"))
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// The destinations of owned symlinks (`link`/`render`) this process cannot follow: the link is
/// there, its target cannot be reached, and the system says why with the untrusted-mount-point
/// error.
pub fn untrusted_links(dirs: &Dirs) -> Vec<PathBuf> {
    let led = dots_files::Ledger::load(&dirs.state);
    led.owned
        .values()
        .filter(|r| {
            r.link_kind.is_symlink()
                && matches!(r.mode, dots_files::Mode::Link | dots_files::Mode::Render)
        })
        .filter(|r| is_untrusted(&r.dst))
        .map(|r| r.dst.clone())
        .collect()
}

fn is_untrusted(dst: &Path) -> bool {
    std::fs::symlink_metadata(dst).is_ok_and(|m| m.file_type().is_symlink())
        && std::fs::metadata(dst).is_err_and(|e| e.raw_os_error() == Some(UNTRUSTED_MOUNT_POINT))
}

/// The refusal for an elevated process facing links it cannot follow; `None` to go on.
pub fn decide(elevated: bool, untrusted: &[String], env: &dyn Env) -> Option<Diagnostic> {
    if !elevated || untrusted.is_empty() {
        return None;
    }
    let allowed = env
        .get_str("DOTS_ALLOW_ELEVATED")
        .is_some_and(|v| !matches!(v.as_str(), "" | "0" | "false" | "no"));
    if allowed {
        return None;
    }
    let mut list = untrusted
        .iter()
        .take(5)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if untrusted.len() > 5 {
        list.push_str(&format!(", and {} more", untrusted.len() - 5));
    }
    Some(Diagnostic::from_code(
        "elevated-untrusted-links",
        &[("links", &list)],
    ))
}

/// Check the real process: elevated, with owned links it cannot follow.
pub fn refuse(dirs: &Dirs, env: &dyn Env) -> Option<Diagnostic> {
    if !is_elevated() {
        return None;
    }
    let links: Vec<String> = untrusted_links(dirs)
        .iter()
        .map(|p| crate::inspect::tilde(p, &dirs.home))
        .collect();
    decide(true, &links, env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dots_core::MapEnv;

    fn links() -> Vec<String> {
        vec!["~/.gitconfig".into(), "~/.zshrc".into()]
    }

    #[test]
    fn a_normal_shell_or_no_broken_links_goes_on() {
        assert!(decide(false, &links(), &MapEnv::new()).is_none());
        assert!(decide(true, &[], &MapEnv::new()).is_none());
    }

    #[test]
    fn elevated_with_untrusted_links_is_refused_with_the_fix() {
        let d = decide(true, &links(), &MapEnv::new()).unwrap();
        assert_eq!(d.code, "elevated-untrusted-links");
        assert!(
            d.message.contains("~/.gitconfig, ~/.zshrc"),
            "{}",
            d.message
        );
        assert!(d.hint.contains("normal shell") && d.hint.contains("--with-sudo"));
    }

    #[test]
    fn the_escape_hatch_allows_it() {
        let on = MapEnv::new().with("DOTS_ALLOW_ELEVATED", "1");
        assert!(decide(true, &links(), &on).is_none());
        let off = MapEnv::new().with("DOTS_ALLOW_ELEVATED", "0");
        assert!(decide(true, &links(), &off).is_some());
    }

    #[test]
    fn long_lists_are_cut() {
        let many: Vec<String> = (0..8).map(|i| format!("~/f{i}")).collect();
        let d = decide(true, &many, &MapEnv::new()).unwrap();
        assert!(d.message.contains("and 3 more"), "{}", d.message);
    }

    #[test]
    fn a_missing_or_plain_path_is_not_untrusted() {
        let t = tempfile::tempdir().unwrap();
        assert!(!is_untrusted(&t.path().join("nope")));
        let f = t.path().join("f");
        std::fs::write(&f, "x").unwrap();
        assert!(!is_untrusted(&f));
    }
}
