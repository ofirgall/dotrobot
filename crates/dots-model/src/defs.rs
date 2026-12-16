//! The schema of every file kind, as data for [`crate::schema`].

use crate::schema::Ty;

const STRS: Ty = Ty::List(&Ty::Str);
const STR_OR_PLATFORM_MAP: Ty = Ty::Alt(&[Ty::Str, Ty::Map(&Ty::Str)]);
const SETTING_VALUES: Ty = Ty::Map(&Ty::Map(&Ty::Any));

const FILE_MODES: &[&str] = &[
    "link", "copy", "render", "inject", "fragment", "git", "dir", "terminfo", "reverse",
];
const FORMATS: &[&str] = &[
    "toml",
    "json",
    "jsonc",
    "yaml",
    "ini",
    "gitconfig",
    "markdown",
    "text",
];
const SETTING_TYPES: &[&str] = &[
    "bool",
    "int",
    "float",
    "string",
    "enum",
    "list<string>",
    "path",
];
const INTEGRITY: &[&str] = &["warn", "enforce"];

macro_rules! provider {
    ($( ($k:literal, $t:expr) ),* $(,)?) => {
        Ty::Obj(&[
            ("name", Ty::Str), ("bin", Ty::Str), ("bins", STRS),
            ("shim", Ty::Str), ("when", Ty::Str), ("requires_sudo", Ty::Bool),
            $( ($k, $t), )*
        ])
    };
}

const BREW: Ty = provider!(("cask", Ty::Bool), ("tap", Ty::Str));
const APT_REPO: Ty = Ty::Table(&[
    ("ppa", Ty::Str),
    ("url", Ty::Str),
    ("suite", Ty::Str),
    ("components", STRS),
    ("flat", Ty::Bool),
    ("key", Ty::Str),
    ("fingerprint", Ty::Str),
]);
const APT_PIN: Ty = Ty::Table(&[("origin", Ty::Str), ("priority", Ty::Int)]);
const APT: Ty = provider!(("ppa", Ty::Str), ("repo", APT_REPO), ("pin", APT_PIN));
const CARGO: Ty = provider!(
    ("locked", Ty::Bool),
    ("git", Ty::Str),
    ("rev", Ty::Str),
    ("branch", Ty::Str),
    ("features", STRS),
    ("path", Ty::Path),
    ("git_fetch_with_cli", Ty::Bool),
    ("min_rev", Ty::Str),
    ("pin_on_commit", Ty::Bool)
);
const UV: Ty = provider!(
    ("kind", Ty::Str),
    ("python", Ty::Str),
    ("requirements", Ty::Path),
    ("path", Ty::Path),
    ("git", Ty::Str),
    ("rev", Ty::Str),
    ("git_fetch_with_cli", Ty::Bool),
    ("break_system_packages", Ty::Bool)
);
const NPM: Ty = provider!();
const GIT: Ty = provider!(
    ("url", Ty::Str),
    ("rev", Ty::Str),
    ("dst", Ty::Str),
    ("branch", Ty::Str),
    ("build", Ty::Cmd),
    ("check", Ty::Cmd),
    ("uninstall", Ty::Cmd),
    ("shell", Ty::Enum(&["bash", "sh", "pwsh"])),
    ("timeout", Ty::Str),
    ("min_rev", Ty::Str),
    ("pin_on_commit", Ty::Bool)
);
const REMOTE_VALUE: Ty = Ty::Table(&[("url", Ty::Str), ("parse", Ty::Str)]);
const ARCHIVE: Ty = provider!(
    ("url", Ty::Str),
    ("source", Ty::Str),
    ("repo", Ty::Str),
    ("asset", Ty::Alt(&[Ty::Str, Ty::Map(&Ty::Str)])),
    ("sha256", Ty::Alt(&[Ty::Str, REMOTE_VALUE])),
    ("latest", REMOTE_VALUE),
    ("extract", Ty::Table(&[("strip", Ty::Int), ("to", Ty::Str)])),
    (
        "kind",
        Ty::Enum(&["tar", "tar.gz", "tar.xz", "zip", "binary", "deb", "vsix"])
    ),
    ("version", Ty::Str)
);
const SCRIPT: Ty = provider!(
    ("check", Ty::Cmd),
    ("version", Ty::Cmd),
    ("latest", Ty::Cmd),
    ("install", Ty::Cmd),
    ("upgrade", Ty::Cmd),
    ("uninstall", Ty::Cmd),
    ("shell", Ty::Enum(&["bash", "sh", "pwsh"])),
    ("needs_root", Ty::Bool),
    ("interactive", Ty::Bool),
    ("versionless", Ty::Bool),
    ("timeout", Ty::Str),
    ("lock", Ty::Str),
    ("fetch", Ty::Table(&[("url", Ty::Str), ("sha256", Ty::Str)])),
    ("repo", Ty::Str),
    ("min_rev", Ty::Str),
    ("pin_on_commit", Ty::Bool)
);
const PLAIN: Ty = provider!(("id", Ty::Str));
const SCOOP: Ty = provider!(
    ("id", Ty::Str),
    ("bucket", Ty::Str),
    ("bucket_url", Ty::Str)
);
const WINGET: Ty = provider!(("id", Ty::Str), ("override", Ty::Str), ("args", STRS));
const VSCODE_EXT: Ty = provider!(("vsix", Ty::Path));
const CLAUDE_PLUGIN: Ty = provider!(
    ("plugin", Ty::Str),
    ("marketplace", Ty::Str),
    (
        "source",
        Ty::Table(&[
            ("github", Ty::Str),
            ("ref", Ty::Str),
            ("directory", Ty::Str)
        ])
    ),
    ("enabled", Ty::Bool),
    ("min_rev", Ty::Str),
    ("pin_on_commit", Ty::Bool)
);
const BROWSER_EXT: Ty = provider!(
    ("chrome", Ty::Str),
    ("edge", Ty::Str),
    ("firefox", Ty::Str),
    ("brave", Ty::Str),
    ("chromium", Ty::Str),
    ("browsers", STRS),
    ("profiles", STRS),
    ("method", Ty::Enum(&["external", "policy"])),
    ("managed", Ty::Open)
);
const FONT: Ty = provider!(
    ("src", Ty::Path),
    ("files", STRS),
    ("exclude", STRS),
    ("url", Ty::Str),
    ("source", Ty::Str),
    ("asset", Ty::Str),
    ("sha256", Ty::Str),
    ("version", Ty::Str)
);
const AGENT_SKILL: Ty = provider!(
    ("src", Ty::Path),
    ("agents", STRS),
    ("frontmatter", Ty::Frontmatter)
);

/// Built-in provider ids with typed keys; any other id is an open table.
pub fn provider_ty(id: &str) -> Option<&'static Ty> {
    Some(match id {
        "brew" => &BREW,
        "apt" => &APT,
        "cargo" => &CARGO,
        "uv" => &UV,
        "npm" => &NPM,
        "git" => &GIT,
        "archive" | "github-release" => &ARCHIVE,
        "script" => &SCRIPT,
        "winget" => &WINGET,
        "scoop" => &SCOOP,
        "mas" | "pacman" | "dnf" => &PLAIN,
        "vscode-ext" => &VSCODE_EXT,
        "claude-plugin" => &CLAUDE_PLUGIN,
        "browser-ext" => &BROWSER_EXT,
        "agent-skill" => &AGENT_SKILL,
        "font" => &FONT,
        _ => return None,
    })
}

/// Built-in provider ids that have typed tables.
pub const BUILTIN_PROVIDERS: &[&str] = &[
    "brew",
    "apt",
    "cargo",
    "uv",
    "npm",
    "git",
    "archive",
    "github-release",
    "script",
    "winget",
    "scoop",
    "mas",
    "pacman",
    "dnf",
    "vscode-ext",
    "claude-plugin",
    "browser-ext",
    "agent-skill",
    "font",
];

const ORIGIN: Ty = Ty::Table(&[
    ("repo", Ty::Str),
    ("path", Ty::Str),
    ("rev", Ty::Str),
    ("tree", Ty::Str),
]);

const FILE_LAYER: Ty = Ty::Alt(&[Ty::Path, Ty::Table(&[("src", Ty::Path), ("when", Ty::Str)])]);

const FILE_ENTRY: Ty = Ty::Obj(&[
    ("dst", STR_OR_PLATFORM_MAP),
    ("mode", Ty::Enum(FILE_MODES)),
    ("src", Ty::Path),
    (
        "layers",
        Ty::Alt(&[
            Ty::List(&FILE_LAYER),
            Ty::Table(&[("dir", Ty::Path), ("auto", Ty::Bool)]),
        ]),
    ),
    ("format", Ty::Enum(FORMATS)),
    ("kind", Ty::Str),
    ("template", Ty::Str),
    ("comment", Ty::Str),
    ("when", Ty::Str),
    ("url", Ty::Str),
    ("rev", Ty::Str),
    ("priority", Ty::Int),
    ("poke", Ty::Bool),
    (
        "set",
        Ty::List(&Ty::Table(&[
            ("path", Ty::Str),
            ("value", Ty::Any),
            ("delete", Ty::Bool),
            ("when", Ty::Str),
        ])),
    ),
    ("merge", Ty::Map(&Ty::Any)),
]);

const SKILL_ENTRY: Ty = Ty::Obj(&[
    ("name", Ty::Str),
    ("src", Ty::Path),
    ("agents", STRS),
    ("when", Ty::Str),
    ("frontmatter", Ty::Frontmatter),
]);

const DEFAULTS_ENTRY: Ty = Ty::Table(&[
    ("domain", Ty::Str),
    ("key", Ty::Str),
    ("value", Ty::Any),
    ("restart", STRS),
    ("root", Ty::Bool),
    ("requires", STRS),
]);

const REG_TYPES: &[&str] = &[
    "REG_SZ",
    "REG_EXPAND_SZ",
    "REG_MULTI_SZ",
    "REG_DWORD",
    "REG_QWORD",
    "REG_BINARY",
];

const REGISTRY_ENTRY: Ty = Ty::Table(&[
    ("key", Ty::Str),
    ("name", Ty::Str),
    ("type", Ty::Enum(REG_TYPES)),
    ("value", Ty::Any),
]);

const XDG_ENTRY: Ty = Ty::Table(&[
    ("mime", STRS),
    ("app", Ty::Str),
    ("setting", Ty::Str),
    ("value", Ty::Str),
]);

const SERVICE_MANAGERS: &[&str] = &["auto", "brew", "launchd", "systemd-user", "windows-startup"];

const SERVICE: Ty = Ty::Table(&[
    ("name", Ty::Str),
    ("manager", Ty::Enum(SERVICE_MANAGERS)),
    ("enabled", Ty::Bool),
    ("running", Ty::Bool),
    ("unit", Ty::Path),
]);

const REQUIRE: Ty = Ty::Alt(&[
    Ty::Str,
    Ty::Table(&[
        ("name", Ty::Str),
        ("version", Ty::VersionSpec),
        ("when", Ty::Str),
    ]),
]);

const SETTING_DECL: Ty = Ty::Obj(&[
    ("type", Ty::Enum(SETTING_TYPES)),
    ("default", Ty::Any),
    ("range", Ty::List(&Ty::Float)),
    ("description", Ty::Str),
    ("ask", Ty::Bool),
    ("question", Ty::Str),
    ("when", Ty::Str),
    ("required", Ty::Bool),
    ("secret", Ty::Bool),
    ("validate", Ty::Str),
    ("values", STRS),
]);

pub const PACKAGE: Ty = Ty::Obj(&[
    ("schema", Ty::Int),
    ("name", Ty::Str),
    ("description", Ty::Str),
    ("when", Ty::Str),
    ("bin", Ty::Str),
    ("bins", STRS),
    ("version", Ty::VersionSpec),
    ("requires", Ty::List(&REQUIRE)),
    ("after", STRS),
    ("conflicts", STRS),
    ("replaces", STRS),
    ("prefer", STRS),
    ("providers_only", Ty::Bool),
    ("requires_sudo", Ty::Bool),
    ("providers", Ty::Providers),
    ("files", Ty::List(&FILE_ENTRY)),
    ("skills", Ty::List(&SKILL_ENTRY)),
    ("defaults", Ty::List(&DEFAULTS_ENTRY)),
    ("registry", Ty::List(&REGISTRY_ENTRY)),
    ("xdg", Ty::List(&XDG_ENTRY)),
    ("service", SERVICE),
    ("settings", Ty::Map(&SETTING_DECL)),
    (
        "env",
        Ty::Table(&[
            ("path", STRS),
            ("vars", Ty::Map(&Ty::Str)),
            ("source", STRS),
        ]),
    ),
    (
        "hooks",
        Ty::Table(&[
            ("pre_install", Ty::Cmd),
            ("post_install", Ty::Cmd),
            ("pre_files", Ty::Cmd),
            ("post_files", Ty::Cmd),
        ]),
    ),
    (
        "integrity",
        Ty::Alt(&[Ty::Enum(INTEGRITY), Ty::Map(&Ty::Str)]),
    ),
    ("origin", ORIGIN),
]);

pub const BUNDLE: Ty = Ty::Obj(&[
    ("schema", Ty::Int),
    ("description", Ty::Str),
    ("include", STRS),
    (
        "packages",
        Ty::List(&Ty::Alt(&[
            Ty::Str,
            Ty::Obj(&[("name", Ty::Str), ("when", Ty::Str)]),
        ])),
    ),
    ("settings", SETTING_VALUES),
    ("recommended", Ty::Bool),
    ("integrity", Ty::Enum(INTEGRITY)),
    // Written by `dots add --copy`; never by hand.
    ("origin", ORIGIN),
]);

const UPSTREAM: Ty = Ty::Table(&[
    ("alias", Ty::Str),
    ("url", Ty::Str),
    ("follow", Ty::Str),
    ("import", STRS),
    ("rename", Ty::Map(&Ty::Str)),
    ("exclude", STRS),
    ("ejected", STRS),
    // `trusted` is the value the review policy reads (`Policy::from_upstream`); `auto` stays
    // accepted by the schema so no existing file stops loading.
    ("trust", Ty::Enum(&["review", "auto", "trusted"])),
    ("scripts", Ty::Enum(&["allow", "deny"])),
    // `ask` | `deny`, checked when the repo loads (`upstream-policy-invalid`).
    ("skills", Ty::Str),
    ("integrity", Ty::Enum(INTEGRITY)),
]);

pub const REPO: Ty = Ty::Obj(&[
    ("schema", Ty::Int),
    ("requires_dots", Ty::DotsReq),
    ("name", Ty::Str),
    ("priority", Ty::Map(&STRS)),
    (
        "tags",
        Ty::Map(&Ty::Alt(&[
            Ty::Str,
            Ty::Table(&[
                ("description", Ty::Str),
                ("recommended", Ty::Alt(&[Ty::Bool, Ty::Map(&Ty::Bool)])),
            ]),
        ])),
    ),
    ("paths", Ty::Map(&STR_OR_PLATFORM_MAP)),
    ("platforms", Ty::Map(&Ty::Table(&[("parent", Ty::Str)]))),
    // `use = ["gh-ext", ...]` lists bundled definitions; every other key is a provider table.
    ("providers", Ty::Map(&Ty::Alt(&[Ty::Open, STRS]))),
    ("provider", Ty::Map(&Ty::Open)),
    ("settings", SETTING_VALUES),
    ("upstream", Ty::List(&UPSTREAM)),
    ("recommended", Ty::Alt(&[Ty::Bool, STRS])),
]);

pub const MACHINE: Ty = Ty::Table(&[
    ("schema", Ty::Int),
    ("root", Ty::Str),
    ("profile", Ty::Str),
    ("bundles", Ty::ListEdit(&Ty::Str)),
    ("tags", Ty::ListEdit(&Ty::Str)),
    ("exclude", Ty::ListEdit(&Ty::Str)),
    ("platform_extra", Ty::ListEdit(&Ty::Str)),
    ("facts", Ty::Map(&Ty::Any)),
    ("settings", SETTING_VALUES),
    // Per-provider options that override the repo's `dots.toml` `[provider.<id>]`, key by key.
    ("provider", Ty::Map(&Ty::Open)),
]);
