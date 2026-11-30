//! `~/.config/dots/ui.toml` (terminal-ui "UI preferences file").

use dots_core::report::Provenance;
use dots_core::{ColorChoice, Diagnostic};
use std::time::Duration;

use toml_edit::{DocumentMut, Item, Table};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSet {
    #[default]
    Unicode,
    Nerd,
    Ascii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    Auto,
    Dark,
    Light,
}

/// `auto|always|never`; `true`/`false` are accepted for the boolean-looking keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Toggle {
    #[default]
    Auto,
    Always,
    Never,
}

/// What bare `dots` does on a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeChoice {
    #[default]
    Dashboard,
    Ui,
}

/// `[previewer]`: commands that render a preview body read from stdin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Previewers {
    pub markdown: Option<String>,
    pub text: Option<String>,
    pub diff: Option<String>,
}

/// `[cache]`: how long installed and latest versions are reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheTtls {
    pub installed: Duration,
    pub latest: Duration,
}

impl Default for CacheTtls {
    fn default() -> Self {
        CacheTtls {
            installed: Duration::from_secs(15 * 60),
            latest: Duration::from_secs(6 * 60 * 60),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiConfig {
    pub color: Option<ColorChoice>,
    pub icons: Option<IconSet>,
    pub theme: ThemeChoice,
    pub hyperlinks: Toggle,
    pub notify: Option<bool>,
    /// `Some("")` disables paging.
    pub pager: Option<String>,
    /// Mouse capture in `dots ui` (default true).
    pub mouse: bool,
    pub home: HomeChoice,
    pub previewer: Previewers,
    /// `[keys]`: action name to key string, in file order. Names are validated by the TUI.
    pub keys: Vec<(String, String)>,
    pub cache: CacheTtls,
}

impl Default for UiConfig {
    fn default() -> Self {
        UiConfig {
            color: None,
            icons: None,
            theme: ThemeChoice::default(),
            hyperlinks: Toggle::default(),
            notify: None,
            pager: None,
            mouse: true,
            home: HomeChoice::default(),
            previewer: Previewers::default(),
            keys: Vec::new(),
            cache: CacheTtls::default(),
        }
    }
}

pub const KEYS: [&str; 11] = [
    "color",
    "icons",
    "theme",
    "hyperlinks",
    "notify",
    "pager",
    "mouse",
    "home",
    "previewer",
    "keys",
    "cache",
];
const PREVIEWER_KEYS: [&str; 3] = ["markdown", "text", "diff"];
const CACHE_KEYS: [&str; 2] = ["installed", "latest"];

/// `30s`, `15m`, `6h` or `1d`.
pub fn parse_duration(s: &str) -> Option<Duration> {
    let (n, unit) = s.split_at(s.len().checked_sub(1)?);
    let n: u64 = n.parse().ok()?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return None,
    };
    n.checked_mul(mult).map(Duration::from_secs)
}

/// The line (1-based) of `key` inside `[table]`, or of the table header, or 1.
fn nested_line(text: &str, table: &str, key: &str) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    let Some(head) = lines.iter().position(|l| l.trim() == format!("[{table}]")) else {
        return 1;
    };
    for (i, l) in lines.iter().enumerate().skip(head + 1) {
        let t = l.trim_start();
        if t.starts_with('[') {
            break;
        }
        if t.starts_with(key) || t.starts_with(&format!("\"{key}\"")) {
            return i + 1;
        }
    }
    head + 1
}

fn closest(key: &str, keys: &[&str]) -> String {
    fn dist(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push(
                    (prev[j] + usize::from(ca != *cb))
                        .min(prev[j + 1] + 1)
                        .min(cur[j] + 1),
                );
            }
            prev = cur;
        }
        prev[b.len()]
    }
    keys.iter()
        .min_by_key(|k| dist(key, k))
        .map(|k| k.to_string())
        .unwrap_or_default()
}

impl UiConfig {
    /// Parse the file's text. `file` is only used for diagnostics.
    pub fn parse(text: &str, file: &str) -> Result<UiConfig, Diagnostic> {
        let doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
            let line = e.span().map_or(1, |s| line_of(text, s.start));
            invalid("(syntax)", file, line, e.message(), "Fix the TOML syntax.")
        })?;
        let mut cfg = UiConfig::default();
        for (key, item) in doc.iter() {
            let line = text
                .lines()
                .position(|l| l.trim_start().starts_with(key))
                .map_or(1, |i| i + 1);
            let bad = |expected: &str| {
                invalid(
                    key,
                    file,
                    line,
                    &format!("expected {expected}"),
                    &format!("Set `{key}` to {expected}."),
                )
            };
            match key {
                "color" => {
                    cfg.color = Some(match str_of(item) {
                        Some("auto") => ColorChoice::Auto,
                        Some("always") => ColorChoice::Always,
                        Some("never") => ColorChoice::Never,
                        _ => return Err(bad("auto, always or never")),
                    })
                }
                "icons" => {
                    cfg.icons = Some(match str_of(item) {
                        Some("unicode") => IconSet::Unicode,
                        Some("nerd") => IconSet::Nerd,
                        Some("ascii") => IconSet::Ascii,
                        _ => return Err(bad("unicode, nerd or ascii")),
                    })
                }
                "theme" => {
                    cfg.theme = match str_of(item) {
                        Some("auto") => ThemeChoice::Auto,
                        Some("dark") => ThemeChoice::Dark,
                        Some("light") => ThemeChoice::Light,
                        _ => return Err(bad("auto, dark or light")),
                    }
                }
                "hyperlinks" => {
                    cfg.hyperlinks = match (str_of(item), item.as_bool()) {
                        (Some("auto"), _) => Toggle::Auto,
                        (Some("always"), _) | (_, Some(true)) => Toggle::Always,
                        (Some("never"), _) | (_, Some(false)) => Toggle::Never,
                        _ => return Err(bad("auto, always, never, true or false")),
                    }
                }
                "notify" => {
                    cfg.notify = Some(item.as_bool().ok_or_else(|| bad("true or false"))?);
                }
                "pager" => {
                    cfg.pager = Some(
                        str_of(item)
                            .ok_or_else(|| bad("a command string"))?
                            .to_string(),
                    );
                }
                "mouse" => {
                    cfg.mouse = item.as_bool().ok_or_else(|| bad("true or false"))?;
                }
                "home" => {
                    cfg.home = match str_of(item) {
                        Some("dashboard") => HomeChoice::Dashboard,
                        Some("ui") => HomeChoice::Ui,
                        _ => return Err(bad("dashboard or ui")),
                    }
                }
                "previewer" => {
                    let t = item.as_table().ok_or_else(|| bad("a [previewer] table"))?;
                    check_keys(t, "previewer", &PREVIEWER_KEYS, text, file)?;
                    for (k, v) in t.iter() {
                        let line = nested_line(text, "previewer", k);
                        let cmd = v
                            .as_str()
                            .ok_or_else(|| {
                                invalid(
                                    &format!("previewer.{k}"),
                                    file,
                                    line,
                                    "expected a command string",
                                    &format!("Set `{k}` to a command string."),
                                )
                            })?
                            .to_string();
                        match k {
                            "markdown" => cfg.previewer.markdown = Some(cmd),
                            "text" => cfg.previewer.text = Some(cmd),
                            _ => cfg.previewer.diff = Some(cmd),
                        }
                    }
                }
                "keys" => {
                    let t = item.as_table().ok_or_else(|| bad("a [keys] table"))?;
                    for (k, v) in t.iter() {
                        let line = nested_line(text, "keys", k);
                        let key = v.as_str().ok_or_else(|| {
                            invalid(
                                &format!("keys.{k}"),
                                file,
                                line,
                                "expected a key string",
                                &format!("Set `{k}` to a key such as \"ctrl-r\"."),
                            )
                        })?;
                        cfg.keys.push((k.to_string(), key.to_string()));
                    }
                }
                "cache" => {
                    let t = item.as_table().ok_or_else(|| bad("a [cache] table"))?;
                    check_keys(t, "cache", &CACHE_KEYS, text, file)?;
                    for (k, v) in t.iter() {
                        let line = nested_line(text, "cache", k);
                        let d = v.as_str().and_then(parse_duration).ok_or_else(|| {
                            invalid(
                                &format!("cache.{k}"),
                                file,
                                line,
                                "expected a duration such as 30s, 15m, 6h or 1d",
                                &format!("Set `{k}` to a duration such as 15m."),
                            )
                        })?;
                        match k {
                            "installed" => cfg.cache.installed = d,
                            _ => cfg.cache.latest = d,
                        }
                    }
                }
                other => return Err(unknown_key(other, file, line, &KEYS)),
            }
        }
        Ok(cfg)
    }
}

fn unknown_key(key: &str, file: &str, line: usize, known: &[&str]) -> Diagnostic {
    let mut d = Diagnostic::from_code(
        "schema-unknown-key",
        &[
            ("key", key),
            ("file", file),
            ("line", &line.to_string()),
            ("suggestion", &closest(key, known)),
        ],
    );
    d.provenance.push(prov(file, line));
    d
}

fn check_keys(
    t: &Table,
    name: &str,
    known: &[&str],
    text: &str,
    file: &str,
) -> Result<(), Diagnostic> {
    match t.iter().find(|(k, _)| !known.contains(k)) {
        Some((k, _)) => Err(unknown_key(
            &format!("{name}.{k}"),
            file,
            nested_line(text, name, k),
            known,
        )),
        None => Ok(()),
    }
}

fn str_of(item: &Item) -> Option<&str> {
    item.as_str()
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

fn prov(file: &str, line: usize) -> Provenance {
    Provenance {
        source: "ui.toml".into(),
        file: Some(file.to_string()),
        line: u32::try_from(line).ok(),
        col: None,
    }
}

fn invalid(key: &str, file: &str, line: usize, detail: &str, hint: &str) -> Diagnostic {
    let mut d = Diagnostic::from_code(
        "schema-invalid-value",
        &[
            ("key", key),
            ("file", file),
            ("line", &line.to_string()),
            ("detail", detail),
            ("hint", hint),
        ],
    );
    d.provenance.push(prov(file, line));
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_keys() {
        let c = UiConfig::parse(
            "color = \"never\"\nicons = \"nerd\"\ntheme = \"light\"\nhyperlinks = false\nnotify = false\npager = \"bat\"\n",
            "ui.toml",
        )
        .unwrap();
        assert_eq!(c.color, Some(ColorChoice::Never));
        assert_eq!(c.icons, Some(IconSet::Nerd));
        assert_eq!(c.theme, ThemeChoice::Light);
        assert_eq!(c.hyperlinks, Toggle::Never);
        assert_eq!(c.notify, Some(false));
        assert_eq!(c.pager.as_deref(), Some("bat"));
    }

    #[test]
    fn unknown_key_is_a_registered_error_with_suggestion() {
        let d = UiConfig::parse("# c\ncolour = \"auto\"\n", "ui.toml").unwrap_err();
        assert_eq!(d.code, "schema-unknown-key");
        assert!(d.message.contains("ui.toml:2"), "{}", d.message);
        assert!(d.hint.contains("`color`"), "{}", d.hint);
    }

    #[test]
    fn tui_keys_default_and_parse() {
        let d = UiConfig::parse("", "ui.toml").unwrap();
        assert!(d.mouse);
        assert_eq!(d.home, HomeChoice::Dashboard);
        assert_eq!(d.cache.installed, Duration::from_secs(900));
        assert_eq!(d.cache.latest, Duration::from_secs(21600));
        assert!(d.keys.is_empty());
        let c = UiConfig::parse(
            "mouse = false\nhome = \"ui\"\n[previewer]\nmarkdown = \"glow -\"\ndiff = \"delta\"\n[keys]\nrefresh = \"ctrl-r\"\nquit = \"Q\"\n[cache]\ninstalled = \"30s\"\nlatest = \"1d\"\n",
            "ui.toml",
        )
        .unwrap();
        assert!(!c.mouse);
        assert_eq!(c.home, HomeChoice::Ui);
        assert_eq!(c.previewer.markdown.as_deref(), Some("glow -"));
        assert_eq!(c.previewer.text, None);
        assert_eq!(c.previewer.diff.as_deref(), Some("delta"));
        assert_eq!(
            c.keys,
            vec![
                ("refresh".to_string(), "ctrl-r".to_string()),
                ("quit".to_string(), "Q".to_string())
            ]
        );
        assert_eq!(c.cache.installed, Duration::from_secs(30));
        assert_eq!(c.cache.latest, Duration::from_secs(86400));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("15m"), Some(Duration::from_secs(900)));
        assert_eq!(parse_duration("6h"), Some(Duration::from_secs(21600)));
        for bad in ["", "soon", "15", "m", "1.5h", "-1h", "10w"] {
            assert_eq!(parse_duration(bad), None, "{bad}");
        }
    }

    #[test]
    fn invalid_duration_names_file_and_line() {
        let d = UiConfig::parse(
            "mouse = true\n[cache]\ninstalled = \"1m\"\nlatest = \"soon\"\n",
            "ui.toml",
        )
        .unwrap_err();
        assert_eq!(d.code, "schema-invalid-value");
        assert!(d.message.contains("ui.toml:4"), "{}", d.message);
        assert!(d.message.contains("cache.latest"), "{}", d.message);
    }

    #[test]
    fn unknown_key_in_a_table_has_a_line_and_suggestion() {
        let d = UiConfig::parse("[previewer]\nmarkdwn = \"x\"\n", "ui.toml").unwrap_err();
        assert_eq!(d.code, "schema-unknown-key");
        assert!(d.message.contains("ui.toml:2"), "{}", d.message);
        assert!(d.hint.contains("`markdown`"), "{}", d.hint);
        let d = UiConfig::parse("[cache]\ninstaled = \"1m\"\n", "ui.toml").unwrap_err();
        assert!(d.hint.contains("`installed`"), "{}", d.hint);
    }

    #[test]
    fn wrong_types_are_reported() {
        for t in [
            "mouse = \"yes\"",
            "home = \"tui\"",
            "[keys]\nquit = 3",
            "[previewer]\ntext = 1",
        ] {
            let d = UiConfig::parse(t, "ui.toml").unwrap_err();
            assert_eq!(d.code, "schema-invalid-value", "{t}");
        }
    }

    #[test]
    fn bad_value_is_reported() {
        let d = UiConfig::parse("icons = \"emoji\"", "ui.toml").unwrap_err();
        assert_eq!(d.code, "schema-invalid-value");
    }
}
