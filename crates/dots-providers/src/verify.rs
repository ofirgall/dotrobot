//! Download verification (specs/integrity, "Download hashes"). Anything dots downloads (a script
//! `fetch` installer, an `archive` release asset, a browser extension package) goes through
//! [`verify_download`] before it is extracted or run.
//!
//! The expectations, in order of preference:
//! 1. the package's own `sha256` ([`Basis::Pinned`]);
//! 2. the publisher's checksum file ([`Basis::Publisher`], see [`parse_checksum_file`]);
//! 3. the hash `dots.lock` recorded on first use ([`Basis::Lock`]).
//!
//! Every expectation that is supplied must hold (a locked hash that disagrees with a pinned one
//! is still a changed download). With none, the download is trusted on first use: the result
//! is [`Basis::FirstUse`] and the caller records [`Verified::sha256`] in the lock
//! (`ContentRow { item, url, sha256 }`, `Lock::set_content`) so later downloads are checked.

use sha2::{Digest, Sha256};

use crate::ProviderError;

/// Where the hash a download was checked against came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Pinned,
    Publisher,
    Lock,
    /// Nothing to check against: the hash is new and should be recorded in the lock.
    FirstUse,
}

impl Basis {
    /// How `dots verify` names the source of an expectation.
    pub fn describe(self) -> &'static str {
        match self {
            Basis::Pinned => "the package's sha256",
            Basis::Publisher => "the publisher's checksum file",
            Basis::Lock => "dots.lock (recorded on first use)",
            Basis::FirstUse => "first use (nothing to compare with)",
        }
    }
}

/// The publisher's checksum file for a download: its text, where it came from, and the name
/// of the downloaded file inside it.
#[derive(Debug, Clone, Copy)]
pub struct Publisher<'a> {
    pub source: &'a str,
    pub text: &'a str,
    pub name: &'a str,
}

/// What a download must match. Hashes may carry a `sha256:` prefix.
#[derive(Debug, Clone, Copy, Default)]
pub struct DownloadCheck<'a> {
    /// Shown in errors: the url (or asset name).
    pub subject: &'a str,
    pub pinned: Option<&'a str>,
    pub publisher: Option<Publisher<'a>>,
    pub locked: Option<&'a str>,
}

/// A download that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// Lowercase hex, no prefix.
    pub sha256: String,
    /// The most preferred expectation that was checked.
    pub basis: Basis,
}

impl Verified {
    /// Should the caller record the hash in `dots.lock`?
    pub fn record_in_lock(&self) -> bool {
        self.basis == Basis::FirstUse
    }
}

pub fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A 64-digit hex hash, with or without `sha256:`, as lowercase hex.
pub fn normalize_hash(h: &str) -> Option<String> {
    let h = h.trim().strip_prefix("sha256:").unwrap_or(h.trim());
    (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
}

/// The hash listed for `name` in a publisher's checksum file: `sha256sum` lines
/// (`<hash>  <name>` or `<hash> *<name>`), BSD lines (`SHA256 (<name>) = <hash>`), or a file
/// holding one bare hash.
pub fn parse_checksum_file(text: &str, name: &str) -> Option<String> {
    let mut bare = None;
    let mut lines = 0;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        lines += 1;
        if let Some(rest) = line.strip_prefix("SHA256 (")
            && let Some((n, h)) = rest.split_once(") = ")
        {
            if n == name {
                return normalize_hash(h);
            }
            continue;
        }
        let mut it = line.splitn(2, char::is_whitespace);
        let (h, n) = (it.next().unwrap_or(""), it.next().map(str::trim));
        match (normalize_hash(h), n) {
            (Some(h), Some(n)) if n.trim_start_matches(['*', ' ']) == name => return Some(h),
            (Some(h), None) => bare = Some(h),
            _ => {}
        }
    }
    if lines == 1 { bare } else { None }
}

fn mismatch(subject: &str, expected: &str, got: &str, basis: Basis) -> ProviderError {
    ProviderError::Coded {
        code: "integrity-mismatch",
        message: format!(
            "checksum mismatch for `{subject}`: expected {expected} (from {}), got {got}",
            basis.describe()
        ),
        log: None,
    }
}

/// Check `bytes` against everything in `check`. `integrity-mismatch` on the first expectation
/// that does not hold; nothing may be extracted or run from `bytes` before this returns `Ok`.
pub fn verify_download(bytes: &[u8], check: &DownloadCheck<'_>) -> Result<Verified, ProviderError> {
    let got = hex_sha256(bytes);
    let publisher = check
        .publisher
        .and_then(|p| parse_checksum_file(p.text, p.name));
    let expectations = [
        (check.pinned.and_then(normalize_hash), Basis::Pinned),
        (publisher, Basis::Publisher),
        (check.locked.and_then(normalize_hash), Basis::Lock),
    ];
    let mut basis = Basis::FirstUse;
    for (expected, b) in expectations {
        let Some(expected) = expected else { continue };
        if expected != got {
            return Err(mismatch(check.subject, &expected, &got, b));
        }
        if basis == Basis::FirstUse {
            basis = b;
        }
    }
    // A checksum file that does not list the asset is not a pass.
    if let Some(p) = check.publisher
        && parse_checksum_file(p.text, p.name).is_none()
    {
        return Err(ProviderError::Coded {
            code: "integrity-mismatch",
            message: format!(
                "the checksum file {} does not list `{}`; refusing the download of `{}`",
                p.source, p.name, check.subject
            ),
            log: None,
        });
    }
    Ok(Verified { sha256: got, basis })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    fn check<'a>() -> DownloadCheck<'a> {
        DownloadCheck {
            subject: "https://x/a.tgz",
            ..Default::default()
        }
    }

    #[test]
    fn first_use_records_and_later_downloads_are_checked() {
        let v = verify_download(b"hello", &check()).unwrap();
        assert_eq!((v.sha256.as_str(), v.basis), (HELLO, Basis::FirstUse));
        assert!(v.record_in_lock());
        let locked = DownloadCheck {
            locked: Some(HELLO),
            ..check()
        };
        assert_eq!(
            verify_download(b"hello", &locked).unwrap().basis,
            Basis::Lock
        );
        assert!(verify_download(b"hellO", &locked).is_err());
    }

    #[test]
    fn preference_order_and_every_expectation_must_hold() {
        let both = DownloadCheck {
            pinned: Some(&format!("sha256:{}", HELLO.to_uppercase())),
            locked: Some(HELLO),
            ..check()
        };
        assert_eq!(
            verify_download(b"hello", &both).unwrap().basis,
            Basis::Pinned
        );
        let stale_lock = DownloadCheck {
            pinned: Some(HELLO),
            locked: Some(&"0".repeat(64)),
            ..check()
        };
        let e = verify_download(b"hello", &stale_lock).unwrap_err();
        assert!(e.to_string().contains("dots.lock"), "{e}");
    }

    #[test]
    fn publisher_checksum_files() {
        let text = format!("{HELLO}  a.tgz\n{}  b.tgz\n", "1".repeat(64));
        let pubd = |name| DownloadCheck {
            publisher: Some(Publisher {
                source: "https://x/SHA256SUMS",
                text: &text,
                name,
            }),
            ..check()
        };
        assert_eq!(
            verify_download(b"hello", &pubd("a.tgz")).unwrap().basis,
            Basis::Publisher
        );
        assert!(verify_download(b"hello", &pubd("b.tgz")).is_err());
        let unlisted = verify_download(b"hello", &pubd("c.tgz")).unwrap_err();
        assert!(unlisted.to_string().contains("does not list"));
        assert_eq!(
            parse_checksum_file(&format!("SHA256 (a.tgz) = {HELLO}\n"), "a.tgz").as_deref(),
            Some(HELLO)
        );
        assert_eq!(
            parse_checksum_file(&format!("{HELLO} *a.tgz"), "a.tgz").as_deref(),
            Some(HELLO)
        );
        assert_eq!(
            parse_checksum_file(HELLO, "anything").as_deref(),
            Some(HELLO)
        );
    }
}
