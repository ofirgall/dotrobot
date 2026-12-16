//! Per-source policies: `trust` and `scripts` of an `[[upstream]]` (design D10).

use dots_core::Diagnostic;
use dots_model::Upstream;

/// `trust`: what a source's code needs before it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trust {
    /// New and changed code is shown and needs a confirmation (`--yes` accepts it). The default.
    #[default]
    Review,
    /// The user vouches for the source: the code is still listed, with no confirmation.
    Trusted,
}

impl Trust {
    pub fn word(self) -> &'static str {
        match self {
            Trust::Review => "review",
            Trust::Trusted => "trusted",
        }
    }
}

/// `scripts`: may the source's script packages, hooks and render-time commands run?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scripts {
    #[default]
    Allow,
    /// The source's script-provider packages, hooks, check commands and render-time commands
    /// are dropped and show `blocked-by-policy`.
    Deny,
}

impl Scripts {
    pub fn word(self) -> &'static str {
        match self {
            Scripts::Allow => "allow",
            Scripts::Deny => "deny",
        }
    }
}

/// `skills`: what happens to the agent skills of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Skills {
    /// Held until the user accepts their exact content (`dots skill accept`). The default.
    #[default]
    Ask,
    /// Every skill of the source stays off the machine, whatever was accepted, and nothing is
    /// asked: they show `blocked-by-policy`.
    Deny,
}

impl Skills {
    pub fn word(self) -> &'static str {
        match self {
            Skills::Ask => "ask",
            Skills::Deny => "deny",
        }
    }

    /// The value of an `[[upstream]]` `skills` key (`None` is the default, `ask`); anything
    /// else is `upstream-policy-invalid` naming `alias`.
    pub fn parse(value: Option<&str>, alias: &str) -> Result<Skills, Diagnostic> {
        match value {
            None | Some("ask") => Ok(Skills::Ask),
            Some("deny") => Ok(Skills::Deny),
            Some(other) => Err(Diagnostic::from_code(
                "upstream-policy-invalid",
                &[("key", "skills"), ("value", other), ("alias", alias)],
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Policy {
    pub trust: Trust,
    pub scripts: Scripts,
    pub skills: Skills,
}

impl Policy {
    /// The policy of one `[[upstream]]` entry: absent keys take the defaults, an unknown value
    /// is `upstream-policy-invalid`.
    pub fn from_upstream(up: &Upstream) -> Result<Policy, Diagnostic> {
        let alias = up.alias.as_deref().unwrap_or(&up.url);
        let bad = |key: &str, value: &str| {
            Diagnostic::from_code(
                "upstream-policy-invalid",
                &[("key", key), ("value", value), ("alias", alias)],
            )
        };
        let trust = match up.trust.as_deref() {
            None | Some("review") => Trust::Review,
            Some("trusted") => Trust::Trusted,
            Some(other) => return Err(bad("trust", other)),
        };
        let scripts = match up.scripts.as_deref() {
            None | Some("allow") => Scripts::Allow,
            Some("deny") => Scripts::Deny,
            Some(other) => return Err(bad("scripts", other)),
        };
        let skills = Skills::parse(up.skills.as_deref(), alias)?;
        Ok(Policy {
            trust,
            scripts,
            skills,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(trust: Option<&str>, scripts: Option<&str>) -> Upstream {
        Upstream {
            alias: Some("friend".into()),
            url: "github:o/r".into(),
            trust: trust.map(Into::into),
            scripts: scripts.map(Into::into),
            ..Upstream::default()
        }
    }

    #[test]
    fn skills_default_to_ask_and_unknown_values_are_policy_errors() {
        let mut u = up(None, None);
        assert_eq!(Policy::from_upstream(&u).unwrap().skills, Skills::Ask);
        u.skills = Some("deny".into());
        assert_eq!(Policy::from_upstream(&u).unwrap().skills, Skills::Deny);
        u.skills = Some("ask".into());
        assert_eq!(Policy::from_upstream(&u).unwrap().skills, Skills::Ask);
        u.skills = Some("allow".into());
        let e = Policy::from_upstream(&u).unwrap_err();
        assert_eq!(e.code, "upstream-policy-invalid");
        assert!(e.message.contains("skills") && e.message.contains("allow"));
        assert!(e.message.contains("friend"), "{}", e.message);
    }

    #[test]
    fn defaults_are_review_and_allow() {
        let p = Policy::from_upstream(&up(None, None)).unwrap();
        assert_eq!(p, Policy::default());
        assert_eq!((p.trust.word(), p.scripts.word()), ("review", "allow"));
    }

    #[test]
    fn values_parse_and_unknown_ones_name_the_key() {
        let p = Policy::from_upstream(&up(Some("trusted"), Some("deny"))).unwrap();
        assert_eq!((p.trust, p.scripts), (Trust::Trusted, Scripts::Deny));
        let e = Policy::from_upstream(&up(Some("yolo"), None)).unwrap_err();
        assert_eq!(e.code, "upstream-policy-invalid");
        assert!(e.message.contains("trust") && e.message.contains("friend"));
        assert!(Policy::from_upstream(&up(None, Some("maybe"))).is_err());
    }
}
