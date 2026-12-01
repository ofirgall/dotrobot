//! What the caller decides for the TUI: terminal capabilities and the user's preferences
//! (`ui.toml` `mouse`, `[keys]`, `[previewer]`, once `dots-cli` reads them).

pub use crate::theme::{ColorMode, ThemeKind};

/// External previewer commands (`ui.toml` `[previewer]`). `{width}` is replaced by the preview
/// width; the content goes to stdin. `None` uses the built-in renderer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Previewers {
    pub markdown: Option<String>,
    pub text: Option<String>,
    pub diff: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiOptions {
    /// Capture the mouse (`--no-mouse` / `ui.toml` `mouse = false` turn it off).
    pub mouse: bool,
    pub color: ColorMode,
    pub theme: ThemeKind,
    /// ASCII symbols instead of unicode (non-UTF-8 locale, `icons = "ascii"`).
    pub ascii: bool,
    /// `[keys]` overrides: action name -> key spec (`tick = "x"`, several keys space-separated).
    pub keys: Vec<(String, String)>,
    pub previewer: Previewers,
    /// Problems found while reading the preferences, shown in the status bar at start.
    pub config_errors: Vec<String>,
    /// The local time zone, in seconds east of UTC (History shows local times).
    pub utc_offset: i64,
    /// `$VISUAL`/`$EDITOR`, as a command line (`e` edits sources with it).
    pub editor: Option<String>,
    /// `$DOTS_PAGER`/`$PAGER` (`p` pages the preview with it; `less -R` when unset).
    pub pager: Option<String>,
    /// The home directory `~` stands for in paths the reports print (`--home` when given).
    pub home: Option<std::path::PathBuf>,
    /// Where the launch snapshot lives and what it must match (`None`: no snapshot).
    pub snapshot: Option<crate::snapshot::SnapshotKey>,
    /// How long the cursor must rest on a row before its details are asked for.
    pub detail_delay: std::time::Duration,
}

impl Default for TuiOptions {
    fn default() -> TuiOptions {
        TuiOptions {
            mouse: true,
            color: ColorMode::Rich,
            theme: ThemeKind::Dark,
            ascii: false,
            keys: Vec::new(),
            previewer: Previewers::default(),
            config_errors: Vec::new(),
            utc_offset: 0,
            editor: None,
            pager: None,
            home: None,
            snapshot: None,
            detail_delay: std::time::Duration::from_millis(100),
        }
    }
}
