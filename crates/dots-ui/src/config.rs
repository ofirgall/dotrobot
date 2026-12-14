//! `~/.config/dots/ui.toml` (terminal-ui "UI preferences file").

use dots_core::report::Provenance;
use dots_core::{ColorChoice, Diagnostic};
use std::time::Duration;

use toml_edit::{DocumentMut, Item};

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

/// `[web] edit`: what the Edit button in `dots web` does by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WebEditMode {
    /// Edit in the page.
    #[default]
    Here,
    /// Open the file in an external editor.
    External,
}

/// `[web]`: preferences for `dots web`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebPrefs {
    pub edit: WebEditMode,
    /// The external editor command line; the file path is added as its last argument.
    pub editor: Option<String>,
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
    pub web: WebPrefs,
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
            web: WebPrefs::default(),
        }
    }
}

pub const KEYS: [&str; 12] = [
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
    "web",
];
const PREVIEWER_KEYS: [&str; 3] = ["markdown", "text", "diff"];
const CACHE_KEYS: [&str; 2] = ["installed", "latest"];
const WEB_KEYS: [&str; 2] = ["edit", "editor"];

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
        let is_key = |k: &str| {
            t.strip_prefix(k)
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        };
        if is_key(key) || is_key(&format!("\"{key}\"")) {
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
    /// Parse the file's text strictly: the first problem is the error. `file` is only used for
    /// diagnostics. Use [`UiConfig::parse_lenient`] to keep the valid keys of a flawed file.
    pub fn parse(text: &str, file: &str) -> Result<UiConfig, Diagnostic> {
        let (cfg, mut diags) = Self::parse_lenient(text, file);
        if diags.is_empty() {
            Ok(cfg)
        } else {
            Err(diags.swap_remove(0))
        }
    }

    /// Parse the file's text key by key. Every invalid or unknown key yields a diagnostic and
    /// its default; every valid key keeps its value. A TOML syntax error yields the defaults
    /// and one diagnostic.
    pub fn parse_lenient(text: &str, file: &str) -> (UiConfig, Vec<Diagnostic>) {
        let doc: DocumentMut = match text.parse() {
            Ok(d) => d,
            Err(e) => {
                let e: toml_edit::TomlError = e;
                let line = e.span().map_or(1, |s| line_of(text, s.start));
                let d = invalid("(syntax)", file, line, e.message(), "Fix the TOML syntax.");
                return (UiConfig::default(), vec![d]);
            }
        };
        let mut cfg = UiConfig::default();
        let mut diags = Vec::new();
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
                "color" => match str_of(item) {
                    Some("auto") => cfg.color = Some(ColorChoice::Auto),
                    Some("always") => cfg.color = Some(ColorChoice::Always),
                    Some("never") => cfg.color = Some(ColorChoice::Never),
                    _ => diags.push(bad("auto, always or never")),
                },
                "icons" => match str_of(item) {
                    Some("unicode") => cfg.icons = Some(IconSet::Unicode),
                    Some("nerd") => cfg.icons = Some(IconSet::Nerd),
                    Some("ascii") => cfg.icons = Some(IconSet::Ascii),
                    _ => diags.push(bad("unicode, nerd or ascii")),
                },
                "theme" => match str_of(item) {
                    Some("auto") => cfg.theme = ThemeChoice::Auto,
                    Some("dark") => cfg.theme = ThemeChoice::Dark,
                    Some("light") => cfg.theme = ThemeChoice::Light,
                    _ => diags.push(bad("auto, dark or light")),
                },
                "hyperlinks" => match (str_of(item), item.as_bool()) {
                    (Some("auto"), _) => cfg.hyperlinks = Toggle::Auto,
                    (Some("always"), _) | (_, Some(true)) => cfg.hyperlinks = Toggle::Always,
                    (Some("never"), _) | (_, Some(false)) => cfg.hyperlinks = Toggle::Never,
                    _ => diags.push(bad("auto, always, never, true or false")),
                },
                "notify" => match item.as_bool() {
                    Some(b) => cfg.notify = Some(b),
                    None => diags.push(bad("true or false")),
                },
                "pager" => match str_of(item) {
                    Some(p) => cfg.pager = Some(p.to_string()),
                    None => diags.push(bad("a command string")),
                },
                "mouse" => match item.as_bool() {
                    Some(b) => cfg.mouse = b,
                    None => diags.push(bad("true or false")),
                },
                "home" => match str_of(item) {
                    Some("dashboard") => cfg.home = HomeChoice::Dashboard,
                    Some("ui") => cfg.home = HomeChoice::Ui,
                    _ => diags.push(bad("dashboard or ui")),
                },
                "previewer" => match item.as_table() {
                    None => diags.push(bad("a [previewer] table")),
                    Some(t) => {
                        for (k, v) in t.iter() {
                            let line = nested_line(text, "previewer", k);
                            if !PREVIEWER_KEYS.contains(&k) {
                                diags.push(unknown_key(
                                    &format!("previewer.{k}"),
                                    file,
                                    line,
                                    &PREVIEWER_KEYS,
                                ));
                                continue;
                            }
                            let Some(cmd) = v.as_str() else {
                                diags.push(invalid(
                                    &format!("previewer.{k}"),
                                    file,
                                    line,
                                    "expected a command string",
                                    &format!("Set `{k}` to a command string."),
                                ));
                                continue;
                            };
                            let cmd = Some(cmd.to_string());
                            match k {
                                "markdown" => cfg.previewer.markdown = cmd,
                                "text" => cfg.previewer.text = cmd,
                                _ => cfg.previewer.diff = cmd,
                            }
                        }
                    }
                },
                "keys" => match item.as_table() {
                    None => diags.push(bad("a [keys] table")),
                    Some(t) => {
                        for (k, v) in t.iter() {
                            match v.as_str() {
                                Some(key) => cfg.keys.push((k.to_string(), key.to_string())),
                                None => diags.push(invalid(
                                    &format!("keys.{k}"),
                                    file,
                                    nested_line(text, "keys", k),
                                    "expected a key string",
                                    &format!("Set `{k}` to a key such as \"ctrl-r\"."),
                                )),
                            }
                        }
                    }
                },
                "cache" => match item.as_table() {
                    None => diags.push(bad("a [cache] table")),
                    Some(t) => {
                        for (k, v) in t.iter() {
                            let line = nested_line(text, "cache", k);
                            if !CACHE_KEYS.contains(&k) {
                                diags.push(unknown_key(
                                    &format!("cache.{k}"),
                                    file,
                                    line,
                                    &CACHE_KEYS,
                                ));
                                continue;
                            }
                            let Some(d) = v.as_str().and_then(parse_duration) else {
                                diags.push(invalid(
                                    &format!("cache.{k}"),
                                    file,
                                    line,
                                    "expected a duration such as 30s, 15m, 6h or 1d",
                                    &format!("Set `{k}` to a duration such as 15m."),
                                ));
                                continue;
                            };
                            match k {
                                "installed" => cfg.cache.installed = d,
                                _ => cfg.cache.latest = d,
                            }
                        }
                    }
                },
                "web" => match item.as_table() {
                    None => diags.push(bad("a [web] table")),
                    Some(t) => {
                        for (k, v) in t.iter() {
                            let line = nested_line(text, "web", k);
                            if !WEB_KEYS.contains(&k) {
                                diags.push(unknown_key(&format!("web.{k}"), file, line, &WEB_KEYS));
                                continue;
                            }
                            match (k, v.as_str()) {
                                ("edit", Some("here")) => cfg.web.edit = WebEditMode::Here,
                                ("edit", Some("external")) => cfg.web.edit = WebEditMode::External,
                                ("edit", _) => diags.push(invalid(
                                    "web.edit",
                                    file,
                                    line,
                                    "expected here or external",
                                    "Set `edit` to \"here\" or \"external\".",
                                )),
                                (_, Some(cmd)) if !cmd.trim().is_empty() => {
                                    cfg.web.editor = Some(cmd.to_string());
                                }
                                _ => diags.push(invalid(
                                    "web.editor",
                                    file,
                                    line,
                                    "expected a command string",
                                    "Set `editor` to a command such as \"code\".",
                                )),
                            }
                        }
                    }
                },
                other => diags.push(unknown_key(other, file, line, &KEYS)),
            }
        }
        (cfg, diags)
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

    #[test]
    fn a_bad_cache_value_keeps_the_other_valid_keys() {
        let text = "mouse = false\n[cache]\ninstalled = \"5m\"\nlatest = \"soon\"\n";
        let (c, diags) = UiConfig::parse_lenient(text, "ui.toml");
        assert!(!c.mouse);
        assert_eq!(c.cache.installed, Duration::from_secs(300));
        assert_eq!(c.cache.latest, Duration::from_secs(6 * 3600));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "schema-invalid-value");
        assert!(
            diags[0].message.contains("ui.toml:4"),
            "{}",
            diags[0].message
        );
    }

    #[test]
    fn unknown_previewer_key_keeps_the_valid_one() {
        let text = "[previewer]\nmarkdwn = \"x\"\nmarkdown = \"glow -\"\n";
        let (c, diags) = UiConfig::parse_lenient(text, "ui.toml");
        assert_eq!(c.previewer.markdown.as_deref(), Some("glow -"));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "schema-unknown-key");
        assert!(diags[0].hint.contains("`markdown`"), "{}", diags[0].hint);
    }

    #[test]
    fn every_bad_key_is_reported_and_older_keys_survive() {
        let text = "color = \"never\"\nicons = \"emoji\"\ntheme = \"light\"\nhome = \"x\"\ncolour = 1\nnotify = false\n";
        let (c, diags) = UiConfig::parse_lenient(text, "ui.toml");
        assert_eq!(c.color, Some(ColorChoice::Never));
        assert_eq!(c.icons, None);
        assert_eq!(c.theme, ThemeChoice::Light);
        assert_eq!(c.home, HomeChoice::Dashboard);
        assert_eq!(c.notify, Some(false));
        assert_eq!(diags.len(), 3);
    }

    #[test]
    fn a_syntax_error_falls_back_entirely() {
        let (c, diags) = UiConfig::parse_lenient("mouse = false\n[cache\n", "ui.toml");
        assert_eq!(c, UiConfig::default());
        assert_eq!(diags.len(), 1);
        assert!(
            diags[0].message.contains("ui.toml:"),
            "{}",
            diags[0].message
        );
    }

    #[test]
    fn web_defaults_and_valid_values() {
        let d = UiConfig::parse("", "ui.toml").unwrap();
        assert_eq!(d.web.edit, WebEditMode::Here);
        assert_eq!(d.web.editor, None);
        let c = UiConfig::parse(
            "[web]\nedit = \"external\"\neditor = \"zed --wait\"\n",
            "ui.toml",
        )
        .unwrap();
        assert_eq!(c.web.edit, WebEditMode::External);
        assert_eq!(c.web.editor.as_deref(), Some("zed --wait"));
    }

    #[test]
    fn web_invalid_edit_names_file_and_line_and_keeps_the_default() {
        let text = "mouse = false\n[web]\neditor = \"code\"\nedit = \"vim\"\n";
        let (c, diags) = UiConfig::parse_lenient(text, "ui.toml");
        assert_eq!(c.web.edit, WebEditMode::Here);
        assert_eq!(c.web.editor.as_deref(), Some("code"));
        assert!(!c.mouse);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "schema-invalid-value");
        assert!(
            diags[0].message.contains("ui.toml:4"),
            "{}",
            diags[0].message
        );
        assert!(
            diags[0].message.contains("web.edit"),
            "{}",
            diags[0].message
        );
    }

    #[test]
    fn web_unknown_key_and_bad_types() {
        let d = UiConfig::parse("[web]\nedt = \"here\"\n", "ui.toml").unwrap_err();
        assert_eq!(d.code, "schema-unknown-key");
        assert!(d.message.contains("ui.toml:2"), "{}", d.message);
        assert!(d.hint.contains("`edit`"), "{}", d.hint);
        for t in [
            "[web]\neditor = 3",
            "[web]\neditor = \"\"",
            "[web]\nedit = true",
            "web = 1",
        ] {
            let d = UiConfig::parse(t, "ui.toml").unwrap_err();
            assert_eq!(d.code, "schema-invalid-value", "{t}");
        }
    }

    #[test]
    fn the_readme_web_example_parses_cleanly() {
        let readme = include_str!("../../../README.md");
        let block = readme
            .split("```toml\n")
            .skip(1)
            .filter_map(|b| b.split("```").next())
            .find(|b| b.contains("[web]"))
            .expect("README has a [web] example");
        let (cfg, diags) = UiConfig::parse_lenient(block, "ui.toml");
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(cfg.web.edit, WebEditMode::Here);
        assert_eq!(cfg.web.editor.as_deref(), Some("code"));
    }
}
