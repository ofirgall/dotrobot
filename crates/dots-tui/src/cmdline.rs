//! The `:` command line: CLI syntax split like a shell, and what kind of command it is.

/// How the TUI runs a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Only reads: its result opens as a column (and is cached like a panel query).
    Query,
    /// Changes something: runs in the background, the status bar shows it, data is refreshed.
    Action,
    /// Needs the terminal (progress, prompts, an editor): the TUI suspends around a child `dots`.
    Terminal,
}

/// Split a command line like a shell (`todo done "a b"`). A leading `dots` is dropped, so a line
/// pasted from a shell works too. `None` for unbalanced quotes.
pub fn split(line: &str) -> Option<Vec<String>> {
    let mut words = shlex::split(line)?;
    if words.first().is_some_and(|w| w == "dots") {
        words.remove(0);
    }
    Some(words)
}

/// The command line as a person would type it (`dots` not included).
pub fn display(argv: &[String]) -> String {
    argv.iter()
        .map(|w| {
            // `~/x` reads as typed: the shell or dots expands it, to the same path.
            if let Some(rest) = w.strip_prefix("~/")
                && shlex::try_quote(rest).is_ok_and(|q| q == rest)
            {
                return w.clone();
            }
            match shlex::try_quote(w) {
                Ok(q) => q.into_owned(),
                Err(_) => w.clone(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn kind(argv: &[String]) -> Kind {
    let cmd = argv.first().map(String::as_str).unwrap_or("");
    let sub = argv.get(1).map(String::as_str);
    match cmd {
        "apply" | "upgrade" | "init" | "migrate" | "try" | "use" | "pull" | "add" => {
            if argv.iter().any(|a| a == "--dry-run") && cmd != "upgrade" {
                Kind::Query
            } else {
                Kind::Terminal
            }
        }
        "status" | "outdated" | "why" | "which" | "bins" | "doctor" | "facts" | "show" | "log"
        | "verify" | "lint" | "questions" | "roots" | "sources" | "search" | "diff" | "plan" => {
            Kind::Query
        }
        "todo" => match sub {
            None | Some("show") => Kind::Query,
            _ => Kind::Action,
        },
        "override" => match sub {
            Some("edit") => Kind::Terminal,
            Some("list") | Some("diff") => Kind::Query,
            _ => Kind::Action,
        },
        "config" => match sub {
            Some("list") | Some("get") | Some("explain") => Kind::Query,
            _ => Kind::Action,
        },
        "skill" => match sub {
            Some("list") => Kind::Query,
            // The question about a skill is asked on the terminal; `--dry-run` only shows it.
            Some("accept") => {
                if argv.iter().any(|a| a == "--dry-run") {
                    Kind::Query
                } else {
                    Kind::Terminal
                }
            }
            _ => Kind::Action,
        },
        _ => Kind::Action,
    }
}

/// Commands whose data comes from TTL caches and accept `--refresh` (`Ctrl-r`).
pub fn supports_refresh(argv: &[String]) -> bool {
    match argv.first().map(String::as_str) {
        Some("status" | "outdated" | "doctor" | "bins" | "which") => true,
        // Only the list takes it, not `todo done <id>` and friends.
        Some("todo") => argv.get(1).is_none_or(|a| a.starts_with('-')),
        _ => false,
    }
}

/// `argv` plus `--refresh`, for the commands that take it.
pub fn with_refresh(argv: &[String]) -> Vec<String> {
    let mut a = argv.to_vec();
    if supports_refresh(argv) && !a.iter().any(|w| w == "--refresh") {
        a.push("--refresh".into());
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(split("upgrade bottom").unwrap(), v(&["upgrade", "bottom"]));
        assert_eq!(
            split("dots todo done a/b --note 'took a while'").unwrap(),
            v(&["todo", "done", "a/b", "--note", "took a while"])
        );
        assert_eq!(split("todo done \"x"), None);
        assert_eq!(display(&v(&["todo", "done", "a b"])), "todo done 'a b'");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind(&v(&["upgrade", "bottom"])), Kind::Terminal);
        assert_eq!(kind(&v(&["status", "ripgrep"])), Kind::Query);
        assert_eq!(kind(&v(&["todo"])), Kind::Query);
        assert_eq!(kind(&v(&["todo", "done", "x"])), Kind::Action);
        assert_eq!(kind(&v(&["override", "edit", "pkg:x"])), Kind::Terminal);
        assert_eq!(kind(&v(&["restore", "r-1"])), Kind::Action);
        // Accepting a skill asks on the terminal; reading it does not.
        assert_eq!(kind(&v(&["skill", "accept"])), Kind::Terminal);
        assert_eq!(kind(&v(&["skill", "accept", "--dry-run"])), Kind::Query);
        assert_eq!(kind(&v(&["skill", "list"])), Kind::Query);
        assert_eq!(kind(&v(&["skill", "install"])), Kind::Action);
        assert_eq!(kind(&v(&["add", "pkg", "x:y"])), Kind::Terminal);
        assert_eq!(kind(&v(&["pull"])), Kind::Terminal);
    }

    #[test]
    fn refresh_is_added_only_where_supported() {
        assert_eq!(
            with_refresh(&v(&["status", "--all"])),
            v(&["status", "--all", "--refresh"])
        );
        assert_eq!(with_refresh(&v(&["todo"])), v(&["todo", "--refresh"]));
        assert_eq!(
            with_refresh(&v(&["todo", "done", "x"])),
            v(&["todo", "done", "x"])
        );
        assert_eq!(with_refresh(&v(&["log"])), v(&["log"]));
    }
}
