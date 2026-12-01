//! Source addresses: the grammar of `dots add`, `dots search` and `[[upstream]] url`.
//!
//! ```text
//! owner/repo                        a GitHub repo (https)
//! github:owner/repo[@ref]           the same, with a branch, tag or commit
//! git+ssh://[user@]host/path[#ref]  any git server over ssh
//! git+https://host/path[#ref]       any git server over https
//! ./dir  ../dir  /abs  ~/dir        a local git repository
//! ```
//!
//! `#ref` on the `git+` forms is an addition to the spec grammar (it has no other way to say
//! which branch to follow); the `follow` key of `[[upstream]]` carries a ref in `dots.toml`.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use dots_core::Diagnostic;
use sha2::{Digest, Sha256};

/// What relative and `~` local paths resolve against.
#[derive(Debug, Clone, Copy)]
pub struct Base<'a> {
    pub home: &'a Path,
    pub cwd: &'a Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Github { owner: String, repo: String },
    Ssh { url: String },
    Https { url: String },
    Local { path: PathBuf },
}

/// A parsed source: where the repository is and, optionally, which ref the user named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub kind: Kind,
    /// A branch, tag or commit named in the address (`@ref` or `#ref`).
    pub git_ref: Option<String>,
}

fn invalid(input: &str, detail: &str) -> Diagnostic {
    Diagnostic::from_code("source-invalid", &[("input", input), ("detail", detail)])
}

fn ident_ok(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn ref_ok(r: &str) -> bool {
    !r.is_empty()
        && !r.starts_with('-')
        && !r.contains("..")
        && !r.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn looks_local(s: &str) -> bool {
    let b = s.as_bytes();
    s == "."
        || s == ".."
        || s == "~"
        || s.starts_with('/')
        || s.starts_with("./")
        || s.starts_with("../")
        || s.starts_with("~/")
        || s.starts_with('\\')
        || s.starts_with(".\\")
        || s.starts_with("..\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// Resolve `.`/`..` without touching the disk.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Split `<host-and-path>#ref` of a `git+` address.
fn split_fragment(rest: &str) -> (&str, Option<String>) {
    match rest.split_once('#') {
        Some((u, r)) => (u, Some(r.to_string())),
        None => (rest, None),
    }
}

impl Source {
    /// Parse one source address. Relative and `~` paths resolve against `base`.
    pub fn parse(input: &str, base: &Base<'_>) -> Result<Source, Diagnostic> {
        let input_t = input.trim();
        if input_t.is_empty() {
            return Err(invalid(input, "it is empty"));
        }
        if input_t.chars().any(|c| c.is_control()) {
            return Err(invalid(input, "it contains control characters"));
        }
        if let Some(rest) = input_t.strip_prefix("github:") {
            let (repo_part, git_ref) = match rest.split_once('@') {
                Some((r, g)) => (r, Some(g.to_string())),
                None => (rest, None),
            };
            return github(input, repo_part, git_ref);
        }
        if let Some(rest) = input_t.strip_prefix("git+ssh://") {
            let (url, git_ref) = split_fragment(rest);
            return remote(input, "ssh", url, git_ref);
        }
        if let Some(rest) = input_t.strip_prefix("git+https://") {
            let (url, git_ref) = split_fragment(rest);
            return remote(input, "https", url, git_ref);
        }
        if input_t.starts_with("git+") {
            return Err(invalid(
                input,
                "only `git+ssh://` and `git+https://` are supported",
            ));
        }
        if input_t.contains("://") {
            return Err(invalid(
                input,
                "write a URL as `git+https://…` or `git+ssh://…`",
            ));
        }
        if looks_local(input_t) {
            let expanded = if input_t == "~" {
                base.home.to_path_buf()
            } else if let Some(r) = input_t.strip_prefix("~/") {
                base.home.join(r)
            } else {
                PathBuf::from(input_t)
            };
            let abs = if expanded.is_absolute() {
                expanded
            } else {
                base.cwd.join(expanded)
            };
            return Ok(Source {
                kind: Kind::Local {
                    path: normalize(&abs),
                },
                git_ref: None,
            });
        }
        if input_t.contains('@') {
            return Err(invalid(
                input,
                "a ref goes after `github:owner/repo@`, as in `github:owner/repo@main`",
            ));
        }
        github(input, input_t, None)
    }

    /// The address as `dots.toml` should store it (no ref; that belongs in `follow`).
    pub fn canonical(&self) -> String {
        match &self.kind {
            Kind::Github { owner, repo } => format!("github:{owner}/{repo}"),
            Kind::Ssh { url } => format!("git+ssh://{url}"),
            Kind::Https { url } => format!("git+https://{url}"),
            Kind::Local { path } => path.to_string_lossy().into_owned(),
        }
    }

    /// The URL or path handed to `git clone`.
    pub fn clone_url(&self) -> String {
        match &self.kind {
            Kind::Github { owner, repo } => format!("https://github.com/{owner}/{repo}.git"),
            Kind::Ssh { url } => format!("ssh://{url}"),
            Kind::Https { url } => format!("https://{url}"),
            Kind::Local { path } => path.to_string_lossy().into_owned(),
        }
    }

    /// `github`, `ssh`, `https` or `local`.
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Github { .. } => "github",
            Kind::Ssh { .. } => "ssh",
            Kind::Https { .. } => "https",
            Kind::Local { .. } => "local",
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self.kind, Kind::Local { .. })
    }

    /// The same source with `git_ref` replaced.
    pub fn with_ref(mut self, git_ref: Option<String>) -> Source {
        self.git_ref = git_ref;
        self
    }

    /// The directory name of this source's mirror under `<cache>/remotes/`: readable, and
    /// unique per clone URL (the hash covers the whole address, so `a/b` over https and over
    /// ssh never share a mirror). The ref is not part of it: one mirror serves every ref.
    pub fn mirror_key(&self) -> String {
        let readable: String = match &self.kind {
            Kind::Github { owner, repo } => format!("github.com-{owner}-{repo}"),
            Kind::Ssh { url } | Kind::Https { url } => url.clone(),
            Kind::Local { path } => format!(
                "local-{}",
                path.file_name()
                    .map_or_else(|| "root".to_string(), |n| n.to_string_lossy().into_owned())
            ),
        }
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
        let readable: String = readable.chars().take(60).collect();
        let digest = Sha256::digest(self.clone_url().as_bytes());
        let hash: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
        format!("{}-{hash}", readable.trim_matches('-'))
    }
}

impl fmt::Display for Source {
    /// The address with its ref, in the `github:` spelling for GitHub.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.kind, &self.git_ref) {
            (Kind::Github { .. }, Some(r)) => write!(f, "{}@{r}", self.canonical()),
            (Kind::Ssh { .. } | Kind::Https { .. }, Some(r)) => {
                write!(f, "{}#{r}", self.canonical())
            }
            _ => write!(f, "{}", self.canonical()),
        }
    }
}

fn github(input: &str, repo_part: &str, git_ref: Option<String>) -> Result<Source, Diagnostic> {
    let Some((owner, repo)) = repo_part.split_once('/') else {
        return Err(invalid(input, "expected `owner/repo`"));
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if !ident_ok(owner) || !ident_ok(repo) {
        return Err(invalid(
            input,
            "owner and repo use letters, digits, `-`, `_` and `.`",
        ));
    }
    if let Some(r) = &git_ref
        && !ref_ok(r)
    {
        return Err(invalid(
            input,
            "the ref after `@` is not a usable branch, tag or commit",
        ));
    }
    Ok(Source {
        kind: Kind::Github {
            owner: owner.to_string(),
            repo: repo.to_string(),
        },
        git_ref,
    })
}

fn remote(
    input: &str,
    scheme: &str,
    url: &str,
    git_ref: Option<String>,
) -> Result<Source, Diagnostic> {
    let host_path = url.rsplit_once('@').map_or(url, |(_, h)| h);
    let Some((host, path)) = host_path.split_once('/') else {
        return Err(invalid(input, "expected `host/path` after the scheme"));
    };
    if host.is_empty() || host.starts_with('-') || path.is_empty() {
        return Err(invalid(input, "expected `host/path` after the scheme"));
    }
    if url.chars().any(|c| c.is_whitespace()) {
        return Err(invalid(input, "it contains whitespace"));
    }
    if let Some(r) = &git_ref
        && !ref_ok(r)
    {
        return Err(invalid(
            input,
            "the ref after `#` is not a usable branch, tag or commit",
        ));
    }
    let url = url.to_string();
    Ok(Source {
        kind: if scheme == "ssh" {
            Kind::Ssh { url }
        } else {
            Kind::Https { url }
        },
        git_ref,
    })
}

/// Is `s` usable as an item name (`cli`, `ghostty`, `g++`)?
pub fn is_item_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
}

/// Split `<source>:<name>` (the argument of `dots add`) at the last `:` whose right side is
/// an item name. `git+ssh://host:22/path` and `github:owner/repo` have no such colon, so
/// they come back whole with no name.
pub fn split_source_name(arg: &str) -> (&str, Option<&str>) {
    match arg.rsplit_once(':') {
        Some((src, name)) if !src.is_empty() && is_item_name(name) && !src.ends_with(':') => {
            // `github:owner` is a scheme, not a source with an item called `owner`: a source
            // is never just a scheme.
            if matches!(src, "github" | "git+ssh" | "git+https") {
                (arg, None)
            } else {
                (src, Some(name))
            }
        }
        _ => (arg, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Base<'static> {
        Base {
            home: Path::new("/home/me"),
            cwd: Path::new("/work/dir"),
        }
    }

    fn p(s: &str) -> Source {
        Source::parse(s, &base()).unwrap()
    }

    #[test]
    fn owner_repo_is_github() {
        let s = p("ofirgall/dotfiles");
        assert_eq!(s.canonical(), "github:ofirgall/dotfiles");
        assert_eq!(s.clone_url(), "https://github.com/ofirgall/dotfiles.git");
        assert_eq!(s.git_ref, None);
    }

    #[test]
    fn github_prefix_takes_a_ref_with_slashes() {
        let s = p("github:ofirgall/dotfiles@feature/x");
        assert_eq!(s.git_ref.as_deref(), Some("feature/x"));
        assert_eq!(s.to_string(), "github:ofirgall/dotfiles@feature/x");
    }

    #[test]
    fn git_urls() {
        let s = p("git+ssh://git@example.com/team/dots.git#v2");
        assert_eq!(s.clone_url(), "ssh://git@example.com/team/dots.git");
        assert_eq!(s.git_ref.as_deref(), Some("v2"));
        assert_eq!(s.canonical(), "git+ssh://git@example.com/team/dots.git");
        let h = p("git+https://example.com/team/dots");
        assert_eq!(h.clone_url(), "https://example.com/team/dots");
    }

    #[test]
    fn local_paths_resolve() {
        assert_eq!(p("/srv/repo").canonical(), "/srv/repo");
        assert_eq!(p("~/dots").canonical(), "/home/me/dots");
        assert_eq!(p("../other/./x").canonical(), "/work/other/x");
        assert!(p("./a").is_local());
    }

    #[test]
    fn bad_sources_are_source_invalid() {
        for bad in [
            "",
            "justaname",
            "a/b/c",
            "https://github.com/a/b",
            "git+ftp://x/y",
            "o/r@main",
            "github:o/r@",
            "github:o/r@-x",
            "git+ssh://-oProxyCommand=x/y",
        ] {
            let e = Source::parse(bad, &base());
            assert_eq!(e.unwrap_err().code, "source-invalid", "{bad:?}");
        }
    }

    #[test]
    fn mirror_keys_differ_by_url_not_by_ref() {
        let a = p("github:o/r@x").mirror_key();
        let b = p("github:o/r@y").mirror_key();
        let c = p("git+https://github.com/o/r").mirror_key();
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("github.com-o-r-"));
    }

    #[test]
    fn source_name_split() {
        assert_eq!(
            split_source_name("ofirgall/dotfiles:cli"),
            ("ofirgall/dotfiles", Some("cli"))
        );
        assert_eq!(
            split_source_name("github:o/r@main:cli"),
            ("github:o/r@main", Some("cli"))
        );
        assert_eq!(split_source_name("github:o/r"), ("github:o/r", None));
        assert_eq!(
            split_source_name("git+ssh://h:22/x.git"),
            ("git+ssh://h:22/x.git", None)
        );
        assert_eq!(split_source_name("/srv/r:fzf"), ("/srv/r", Some("fzf")));
        assert_eq!(split_source_name("cli"), ("cli", None));
    }
}
