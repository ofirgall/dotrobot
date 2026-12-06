//! What the `browser-ext` provider knows about each browser: where it keeps its profiles, its
//! external-extension files and its policies on each OS, and how to read a profile's
//! extensions. Everything is a pure function of `(os, home, env, sysroot)`, so tests run it
//! against fixture directories.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Every browser the provider supports, in the order targets are tried.
pub const BROWSERS: [&str; 5] = ["chrome", "brave", "edge", "chromium", "firefox"];

/// The Chrome Web Store update service (also used by Brave and Chromium).
pub const CHROME_UPDATE_URL: &str = "https://clients2.google.com/service/update2/crx";
/// The Edge Add-ons update service.
pub const EDGE_UPDATE_URL: &str = "https://edge.microsoft.com/extensionwebstorebase/v1/crx";

pub fn is_chromium(browser: &str) -> bool {
    matches!(browser, "chrome" | "brave" | "edge" | "chromium")
}

pub fn is_browser(browser: &str) -> bool {
    BROWSERS.contains(&browser)
}

/// The machine a path is computed for. `sysroot` redirects every machine-wide path
/// (`/etc/...`, `/Library/...`, `/usr/share/...`, `/Applications/...`) into a directory, so
/// tests and sandboxed runs never touch the real system locations.
#[derive(Debug, Clone)]
pub struct Machine<'a> {
    pub os: &'a str,
    pub home: &'a Path,
    pub env: &'a BTreeMap<String, String>,
    pub sysroot: Option<&'a Path>,
}

impl Machine<'_> {
    /// A machine-wide path, under the sysroot when there is one.
    pub fn sys(&self, path: &str) -> PathBuf {
        match self.sysroot {
            Some(root) => root.join(path.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(path),
        }
    }

    fn var(&self, key: &str, fallback: PathBuf) -> PathBuf {
        self.env
            .get(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or(fallback)
    }

    fn local_app_data(&self) -> PathBuf {
        self.var("LOCALAPPDATA", self.home.join("AppData/Local"))
    }

    fn app_data(&self) -> PathBuf {
        self.var("APPDATA", self.home.join("AppData/Roaming"))
    }

    /// The browser's user data directory, which holds its profiles.
    pub fn profile_root(&self, browser: &str) -> PathBuf {
        let h = self.home;
        match (self.os, browser) {
            ("macos", b) => {
                let sup = h.join("Library/Application Support");
                match b {
                    "chrome" => sup.join("Google/Chrome"),
                    "brave" => sup.join("BraveSoftware/Brave-Browser"),
                    "edge" => sup.join("Microsoft Edge"),
                    "chromium" => sup.join("Chromium"),
                    _ => sup.join("Firefox"),
                }
            }
            ("windows", b) => {
                let local = self.local_app_data();
                match b {
                    "chrome" => local.join("Google/Chrome/User Data"),
                    "brave" => local.join("BraveSoftware/Brave-Browser/User Data"),
                    "edge" => local.join("Microsoft/Edge/User Data"),
                    "chromium" => local.join("Chromium/User Data"),
                    _ => self.app_data().join("Mozilla/Firefox"),
                }
            }
            (_, b) => {
                let cfg = self.var("XDG_CONFIG_HOME", h.join(".config"));
                match b {
                    "chrome" => cfg.join("google-chrome"),
                    "brave" => cfg.join("BraveSoftware/Brave-Browser"),
                    "edge" => cfg.join("microsoft-edge"),
                    "chromium" => cfg.join("chromium"),
                    _ => h.join(".mozilla/firefox"),
                }
            }
        }
    }

    /// Is the browser on this machine: its application, or a profile it created. An empty
    /// user data directory is not enough: other apps create it (1Password writes its native
    /// messaging host under `Microsoft Edge/` whether or not Edge was ever installed).
    pub fn present(&self, browser: &str) -> bool {
        self.app_candidates(browser).iter().any(|p| p.exists()) || self.has_profile_data(browser)
    }

    /// Does the browser's user data directory hold profile data the browser itself writes.
    fn has_profile_data(&self, browser: &str) -> bool {
        let root = self.profile_root(browser);
        if is_chromium(browser) {
            root.join("Local State").is_file() || !chromium_profiles(&root).is_empty()
        } else {
            root.join("profiles.ini").is_file()
        }
    }

    fn app_candidates(&self, browser: &str) -> Vec<PathBuf> {
        match self.os {
            "macos" => {
                let app = match browser {
                    "chrome" => "Google Chrome",
                    "brave" => "Brave Browser",
                    "edge" => "Microsoft Edge",
                    "chromium" => "Chromium",
                    _ => "Firefox",
                };
                vec![
                    self.sys(&format!("/Applications/{app}.app")),
                    self.home.join(format!("Applications/{app}.app")),
                ]
            }
            "windows" => {
                let pf = self.var("ProgramFiles", PathBuf::from("C:/Program Files"));
                let pf86 = self.var("ProgramFiles(x86)", PathBuf::from("C:/Program Files (x86)"));
                let local = self.local_app_data();
                let rel = match browser {
                    "chrome" => "Google/Chrome/Application/chrome.exe",
                    "brave" => "BraveSoftware/Brave-Browser/Application/brave.exe",
                    "edge" => "Microsoft/Edge/Application/msedge.exe",
                    "chromium" => "Chromium/Application/chrome.exe",
                    _ => "Mozilla Firefox/firefox.exe",
                };
                [pf, pf86, local].into_iter().map(|b| b.join(rel)).collect()
            }
            _ => {
                let bins: &[&str] = match browser {
                    "chrome" => &["google-chrome", "google-chrome-stable"],
                    "brave" => &["brave-browser", "brave"],
                    "edge" => &["microsoft-edge", "microsoft-edge-stable"],
                    "chromium" => &["chromium", "chromium-browser"],
                    _ => &["firefox"],
                };
                let mut v = Vec::new();
                for dir in ["/usr/bin", "/usr/local/bin", "/snap/bin", "/opt/bin"] {
                    for b in bins {
                        v.push(self.sys(&format!("{dir}/{b}")));
                    }
                }
                v
            }
        }
    }

    /// Where a Chromium-family browser reads `<id>.json` external-extension files. `None` on
    /// Windows, which uses the registry.
    pub fn external_dir(&self, browser: &str) -> Option<PathBuf> {
        if !is_chromium(browser) {
            return None;
        }
        match self.os {
            "macos" => Some(self.profile_root(browser).join("External Extensions")),
            "windows" => None,
            _ => Some(self.sys(match browser {
                "chrome" => "/usr/share/google-chrome/extensions",
                "brave" => "/opt/brave.com/brave/extensions",
                "edge" => "/usr/share/microsoft-edge/extensions",
                _ => "/usr/share/chromium/extensions",
            })),
        }
    }

    /// The registry vendor path a browser keeps its policies under: `Software\Policies\<this>`.
    pub fn reg_policy_vendor(browser: &str) -> &'static str {
        match browser {
            "chrome" => r"Google\Chrome",
            "brave" => r"BraveSoftware\Brave",
            "edge" => r"Microsoft\Edge",
            "chromium" => "Chromium",
            _ => r"Mozilla\Firefox",
        }
    }

    /// `HKCU\Software\<vendor>\Extensions\<id>`: the external method on Windows.
    pub fn external_reg_key(browser: &str, id: &str) -> String {
        let vendor = match browser {
            "brave" => r"BraveSoftware\Brave-Browser",
            b => Self::reg_policy_vendor(b),
        };
        format!(r"HKCU\Software\{vendor}\Extensions\{id}")
    }

    /// Where the policy file lives (macOS and Linux). `None` on Windows (HKLM).
    pub fn policy_file(&self, browser: &str) -> Option<PathBuf> {
        match (self.os, browser) {
            ("windows", _) => None,
            ("macos", "firefox") => Some(
                self.sys("/Applications/Firefox.app/Contents/Resources/distribution/policies.json"),
            ),
            ("macos", b) => Some(self.sys(&format!(
                "/Library/Managed Preferences/{}.plist",
                match b {
                    "chrome" => "com.google.Chrome",
                    "brave" => "com.brave.Browser",
                    "edge" => "com.microsoft.Edge",
                    _ => "org.chromium.Chromium",
                }
            ))),
            (_, "firefox") => Some(self.sys("/etc/firefox/policies/policies.json")),
            (_, b) => Some(self.sys(&format!(
                "{}/policies/managed/dots.json",
                match b {
                    "chrome" => "/etc/opt/chrome",
                    "brave" => "/etc/brave",
                    "edge" => "/etc/opt/edge",
                    _ => "/etc/chromium",
                }
            ))),
        }
    }

    /// The profile directories of `browser`, restricted to `only` (directory names, or Chromium
    /// display names) when it is not empty.
    pub fn profiles(&self, browser: &str, only: &[String]) -> Vec<PathBuf> {
        let root = self.profile_root(browser);
        let all = if is_chromium(browser) {
            chromium_profiles(&root)
        } else {
            firefox_profiles(&root)
        };
        all.into_iter()
            .filter(|p| {
                let dir = p.dir.file_name().map(|n| n.to_string_lossy().into_owned());
                only.is_empty()
                    || only
                        .iter()
                        .any(|o| Some(o) == dir.as_ref() || Some(o) == p.name.as_ref())
            })
            .map(|p| p.dir)
            .collect()
    }
}

struct Profile {
    dir: PathBuf,
    /// The display name (Chromium `Local State`), when known.
    name: Option<String>,
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Chromium profiles: `Local State` -> `profile.info_cache`, else `Default` and `Profile N`.
fn chromium_profiles(root: &Path) -> Vec<Profile> {
    let mut out: Vec<Profile> = Vec::new();
    if let Some(cache) = read_json(&root.join("Local State"))
        .as_ref()
        .and_then(|v| v.pointer("/profile/info_cache"))
        .and_then(Value::as_object)
    {
        for (dir, info) in cache {
            let p = root.join(dir);
            if p.is_dir() {
                out.push(Profile {
                    dir: p,
                    name: info.get("name").and_then(Value::as_str).map(str::to_string),
                });
            }
        }
    }
    if out.is_empty()
        && let Ok(rd) = std::fs::read_dir(root)
    {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && (n == "Default" || n.starts_with("Profile ")) {
                out.push(Profile {
                    dir: e.path(),
                    name: None,
                });
            }
        }
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

/// Firefox profiles from `profiles.ini` (`Path=`, relative to the root unless `IsRelative=0`).
fn firefox_profiles(root: &Path) -> Vec<Profile> {
    let Ok(text) = std::fs::read_to_string(root.join("profiles.ini")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut path: Option<String> = None;
    let mut relative = true;
    let mut flush = |path: &mut Option<String>, relative: &mut bool| {
        if let Some(p) = path.take() {
            let dir = if *relative {
                root.join(&p)
            } else {
                PathBuf::from(&p)
            };
            if dir.is_dir() {
                out.push(Profile { dir, name: None });
            }
        }
        *relative = true;
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            flush(&mut path, &mut relative);
        } else if let Some(v) = line.strip_prefix("Path=") {
            path = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("IsRelative=") {
            relative = v.trim() != "0";
        }
    }
    flush(&mut path, &mut relative);
    out
}

/// What one profile shows of an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub version: Option<String>,
    pub enabled: bool,
}

/// The extension `id` in one profile directory, if the profile lists it.
pub fn seen_in_profile(browser: &str, profile: &Path, id: &str) -> Option<Seen> {
    if is_chromium(browser) {
        seen_chromium(profile, id)
    } else {
        seen_firefox(profile, id)
    }
}

fn seen_chromium(profile: &Path, id: &str) -> Option<Seen> {
    // `Secure Preferences` holds the extension entries of recent versions, `Preferences` the
    // older ones; the entry may be in either.
    for file in ["Secure Preferences", "Preferences"] {
        let Some(doc) = read_json(&profile.join(file)) else {
            continue;
        };
        let Some(entry) = doc.pointer(&format!("/extensions/settings/{id}")) else {
            continue;
        };
        let state_on = entry.get("state").and_then(Value::as_i64) == Some(1);
        let reasons = match entry.get("disable_reasons") {
            None | Some(Value::Null) => false,
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
            Some(Value::Array(a)) => !a.is_empty(),
            Some(_) => true,
        };
        let version = entry
            .pointer("/manifest/version")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| newest_installed_dir(&profile.join("Extensions").join(id)));
        return Some(Seen {
            version,
            enabled: state_on && !reasons,
        });
    }
    // Unpacked copies without an entry in the preferences (Brave, a profile whose preferences
    // were rewritten): the extension is on disk, but nothing says it is enabled.
    newest_installed_dir(&profile.join("Extensions").join(id)).map(|v| Seen {
        version: Some(v),
        enabled: false,
    })
}

/// `Extensions/<id>/<version>_<n>`: the version of the newest unpacked copy.
fn newest_installed_dir(dir: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let last = names.pop()?;
    Some(
        last.rsplit_once('_')
            .map_or(last.clone(), |(v, _)| v.to_string()),
    )
}

fn seen_firefox(profile: &Path, id: &str) -> Option<Seen> {
    let doc = read_json(&profile.join("extensions.json"))?;
    let addon = doc
        .get("addons")?
        .as_array()?
        .iter()
        .find(|a| a.get("id").and_then(Value::as_str) == Some(id))?;
    let active = addon
        .get("active")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let disabled = addon
        .get("userDisabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(Seen {
        version: addon
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_string),
        enabled: active && !disabled,
    })
}

/// What a browser's profiles show of `id`: `None` when no profile lists it; else the newest
/// version seen and whether it is enabled in every profile that lists it.
pub fn seen(m: &Machine, browser: &str, id: &str, only: &[String]) -> Option<Seen> {
    let found: Vec<Seen> = m
        .profiles(browser, only)
        .iter()
        .filter_map(|p| seen_in_profile(browser, p, id))
        .collect();
    if found.is_empty() {
        return None;
    }
    Some(Seen {
        version: found.iter().filter_map(|s| s.version.clone()).max(),
        enabled: found.iter().all(|s| s.enabled),
    })
}
