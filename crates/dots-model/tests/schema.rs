//! One test per repo-schema scenario, plus the strict-parsing edge cases.

use std::path::{Path, PathBuf};

use dots_core::Diagnostic;
use dots_model::{
    BundleMember, ListSpec, LoadErrors, MachineConfig, ProviderConfig, Repo, check_requires_dots,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn load_err(name: &str) -> LoadErrors {
    match Repo::load(&fixture(name)) {
        Ok(_) => panic!("{name} should fail to load"),
        Err(e) => e,
    }
}

fn only(e: &LoadErrors, code: &str) -> Diagnostic {
    let hits: Vec<_> = e.errors.iter().filter(|d| d.code == code).collect();
    assert_eq!(hits.len(), 1, "expected one {code} in {:?}", e.codes());
    hits[0].clone()
}

#[test]
fn package_name_mismatch() {
    let e = load_err("name-mismatch");
    let d = only(&e, "schema-name-mismatch");
    assert_eq!(
        d.provenance[0].file.as_deref(),
        Some("packages/fd/package.toml")
    );
    assert!(d.message.contains("fdx") && d.message.contains("fd"));
    assert_eq!(d.provenance[0].line, Some(2));
}

#[test]
fn reserved_at_prefix_is_rejected() {
    let e = load_err("reserved-name");
    let d = only(&e, "schema-name-mismatch");
    assert!(d.hint.contains("`@` prefix is reserved"), "{}", d.hint);
}

#[test]
fn poke_parses_and_rejects_a_string() {
    let r = Repo::load(&fixture("poke")).unwrap_or_else(|e| panic!("{:#?}", e.errors));
    assert!(r.value.packages["app"].files[0].poke);
    let e = load_err("poke-wrong-type");
    let d = only(&e, "schema-wrong-type");
    assert_eq!(d.provenance[0].line, Some(7));
    assert!(d.message.contains("`poke`"), "{}", d.message);
}

#[test]
fn escaping_path_is_rejected() {
    let e = load_err("escaping-path");
    let d = only(&e, "path-escapes-package");
    assert!(d.message.contains("../shared/x"));
    assert_eq!(d.provenance[0].line, Some(6));
    assert_eq!(
        d.provenance[0].file.as_deref(),
        Some("packages/ghostty/package.toml")
    );
}

#[test]
fn double_slash_path_is_accepted_with_lint_warning() {
    let ok = Repo::load(&fixture("escape-hatch")).expect("loads");
    assert_eq!(ok.warnings.len(), 1);
    assert_eq!(ok.warnings[0].code, "escape-hatch-path");
    assert_eq!(
        ok.value.packages["legacy"].escape_hatch_paths,
        ["//shared/legacy"]
    );
}

#[test]
fn future_schema_is_unsupported() {
    let e = load_err("future-schema");
    let d = only(&e, "schema-unsupported");
    assert!(d.hint.contains("newer dots"), "{}", d.hint);
    assert!(d.message.contains("schema 2"));
    assert_eq!(e.errors.len(), 1);
}

#[test]
fn dots_too_old() {
    let repo = Repo::load(&fixture("dots-too-old")).expect("loads").value;
    let d = repo.check_dots_version("0.2.1").expect("too old");
    assert_eq!(d.code, "dots-too-old");
    assert!(d.message.contains(">=0.3") && d.message.contains("0.2.1"));
    assert!(repo.check_dots_version("0.3.0").is_none());
    assert!(repo.check_dots_version("1.0.0-rc1").is_none());
    assert!(check_requires_dots(">=0.3", "0.2.9", "dots.toml").is_some());
    assert!(check_requires_dots(">=0.3.1", "0.3", "dots.toml").is_some());
    assert!(check_requires_dots(">= 0.1", "0.1.0", "dots.toml").is_none());
}

#[test]
fn bad_requires_dots_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("dots.toml"),
        "schema = 1\nrequires_dots = \"^0.1\"\n",
    )
    .unwrap();
    let e = Repo::load(dir.path()).unwrap_err();
    assert_eq!(e.codes(), ["schema-invalid-value"]);
}

#[test]
fn minimal_package() {
    let repo = Repo::load(&fixture("minimal")).expect("loads").value;
    let p = &repo.packages["ripgrep"];
    assert_eq!(p.name, "ripgrep");
    assert_eq!(p.bin.as_deref(), Some("rg"));
    assert!(p.providers.is_empty() && !p.providers_only);
    assert!(p.origin.is_none());
}

#[test]
fn unknown_key_suggests_and_locates() {
    let e = load_err("unknown-key");
    let d = only(&e, "schema-unknown-key");
    assert!(d.message.contains("descripton"));
    assert!(d.hint.contains("`description`"), "{}", d.hint);
    let p = &d.provenance[0];
    assert_eq!(p.file.as_deref(), Some("packages/fd/package.toml"));
    assert_eq!((p.line, p.col), (Some(3), Some(1)));
}

#[test]
fn wrong_type_has_position() {
    let e = load_err("wrong-type");
    let d = only(&e, "schema-wrong-type");
    let p = &d.provenance[0];
    assert_eq!((p.line, p.col), (Some(3), Some(7)));
    assert!(d.message.contains("`bin`") && d.message.contains("a string"));
}

#[test]
fn all_errors_are_collected() {
    let e = load_err("multi-error");
    let mut codes = e.codes();
    codes.sort_unstable();
    assert_eq!(
        codes,
        [
            "schema-name-mismatch",
            "schema-unknown-key",
            "schema-wrong-type"
        ]
    );
}

#[test]
fn syntax_error_is_reported_with_position() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "schema = 1\nname = \n").unwrap();
    let e = Repo::load(dir.path()).unwrap_err();
    assert_eq!(e.codes(), ["schema-syntax"]);
    assert!(e.errors[0].provenance[0].line.is_some());
}

#[test]
fn missing_schema_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "name = \"x\"\n").unwrap();
    let e = Repo::load(dir.path()).unwrap_err();
    assert_eq!(e.codes(), ["schema-missing-key"]);
}

#[test]
fn full_surface_parses() {
    let loaded = Repo::load(&fixture("full")).unwrap_or_else(|e| panic!("{:#?}", e.errors));
    assert!(loaded.warnings.is_empty());
    let repo = loaded.value;
    assert_eq!(repo.manifest.priority["macos"], ["brew", "cargo"]);
    assert!(repo.manifest.providers.contains_key("go"));
    assert!(repo.manifest.platform.contains_key("macos"));
    assert_eq!(repo.manifest.upstream[0].alias.as_deref(), Some("ofirgall"));
    assert_eq!(repo.bundles["cli"].packages[1].name(), "wiremix");
    assert!(matches!(
        repo.bundles["cli"].packages[0],
        BundleMember::Name(_)
    ));
    assert!(repo.bundles["cli"].platform.contains_key("macos"));

    let g = &repo.packages["ghostty"];
    assert!(matches!(g.providers["brew"], ProviderConfig::Brew(ref b) if b.cask));
    assert!(matches!(g.providers["go"], ProviderConfig::Custom { .. }));
    assert!(
        matches!(g.providers["script"], ProviderConfig::Script(ref s) if s.timeout.as_deref() == Some("20m"))
    );
    assert_eq!(g.files.len(), 3);
    assert_eq!(g.files[1].set.len(), 1);
    assert_eq!(g.settings["font_size"].range, [8.0, 32.0]);
    assert!(g.settings["git_email"].required);
    assert!(g.platform["wsl"]["requires"]["add"][0] == "win32yank");
    assert_eq!(g.origin.as_ref().unwrap().rev.as_deref(), Some("f452"));
    assert_eq!(g.requires.len(), 2);

    let v = &repo.packages["vimium"];
    assert!(
        matches!(v.providers["browser-ext"], ProviderConfig::BrowserExt(ref b) if b.method.as_deref() == Some("policy"))
    );
    assert!(matches!(
        repo.packages["pinned"].integrity,
        Some(dots_model::Integrity::Pins(_))
    ));
}

#[test]
fn enum_values_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "schema = 1\n").unwrap();
    let pkg = dir.path().join("packages/x");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.toml"),
        "schema = 1\nname = \"x\"\n[[files]]\ndst = \"~/x\"\nmode = \"rendr\"\n",
    )
    .unwrap();
    let e = Repo::load(dir.path()).unwrap_err();
    assert_eq!(e.codes(), ["schema-invalid-value"]);
    assert!(e.errors[0].hint.contains("`render`"));
}

/// A directory under `packages/` without `package.toml` is a lint warning and is skipped; it
/// must not fail the load (spec repo-schema; it broke every command).
#[test]
fn directory_without_manifest_is_a_warning_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "schema = 1\n").unwrap();
    std::fs::create_dir_all(dir.path().join("packages/placeholder")).unwrap();
    let ok = dir.path().join("packages/ok");
    std::fs::create_dir_all(&ok).unwrap();
    std::fs::write(ok.join("package.toml"), "schema = 1\nname = \"ok\"\n").unwrap();
    let loaded = Repo::load(dir.path()).expect("loads despite the bare directory");
    assert!(loaded.value.packages.contains_key("ok"));
    assert!(!loaded.value.packages.contains_key("placeholder"));
    let w: Vec<_> = loaded
        .warnings
        .iter()
        .filter(|d| d.code == "package-missing-manifest")
        .collect();
    assert_eq!(w.len(), 1, "{:?}", loaded.warnings);
    assert!(w[0].message.contains("packages/placeholder/package.toml"));
}

// ---------------------------------------------------------------- machines

#[test]
fn excluded_package_parses() {
    let root = fixture("excluded");
    let repo = Repo::load(&root).expect("loads").value;
    assert!(repo.packages.contains_key("spotify"));
    assert_eq!(repo.bundles["desktop"].packages[0].name(), "spotify");

    let m = MachineConfig::load(&root, &root.join("machine.toml"), "anyhost")
        .expect("loads")
        .value;
    assert_eq!(m.exclude, ["spotify"]);
    assert_eq!(m.bundles, ["desktop"]);
    assert_eq!(m.profile, None);
}

#[test]
fn profile_plus_local_tweak() {
    let root = fixture("profile");
    let m = MachineConfig::load(&root, &root.join("local-add.toml"), "elsewhere")
        .expect("loads")
        .value;
    assert_eq!(m.profile.as_deref(), Some("work-mbp"));
    assert_eq!(m.bundles, ["base", "cli", "gaming"]);
    assert_eq!(m.tags, ["work"]);
    // settings merge key by key: local `name` wins, profile `email` stays.
    assert_eq!(m.settings["git"]["name"], "Local");
    assert_eq!(m.settings["git"]["email"], "me@work.example");
}

#[test]
fn profile_selected_by_hostname() {
    let root = fixture("profile");
    let m = MachineConfig::load(&root, &root.join("absent.toml"), "work-mbp")
        .expect("loads")
        .value;
    assert_eq!(m.profile.as_deref(), Some("work-mbp"));
    assert_eq!(m.bundles, ["base", "cli"]);
    let none = MachineConfig::load(&root, &root.join("absent.toml"), "other")
        .expect("loads")
        .value;
    assert_eq!(none, MachineConfig::default());
}

#[test]
fn local_remove_and_plain_replace() {
    let root = fixture("profile");
    let m = MachineConfig::load(&root, &root.join("local-remove-replace.toml"), "h")
        .expect("loads")
        .value;
    assert_eq!(m.bundles, ["base", "mac"]);
    assert_eq!(m.tags, ["home"]);
}

#[test]
fn missing_profile_and_machine_typos_are_errors() {
    let root = fixture("profile");
    let e = MachineConfig::load(&root, &root.join("local-missing-profile.toml"), "h").unwrap_err();
    assert_eq!(e.codes(), ["machine-profile-missing"]);
    let e = MachineConfig::load(&root, &root.join("local-typo.toml"), "h").unwrap_err();
    assert_eq!(e.codes(), ["schema-unknown-key"]);
    assert!(e.errors[0].hint.contains("`bundles`"));
}

#[test]
fn list_edit_semantics() {
    let base = vec!["a".to_string(), "b".to_string()];
    let edit = ListSpec::Edit {
        add: vec!["b".into(), "c".into()],
        remove: vec!["a".into()],
    };
    assert_eq!(edit.apply(&base), ["b", "c"]);
}

/// Load a repo whose only package is `herdr` with the given provider tables.
fn load_provider(body: &str) -> Result<dots_model::Loaded<Repo>, LoadErrors> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "schema = 1\nname = \"x\"\n").unwrap();
    let pkg = dir.path().join("packages/herdr");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.toml"),
        format!("schema = 1\nname = \"herdr\"\n\n{body}"),
    )
    .unwrap();
    Repo::load(dir.path())
}

fn provider_error(body: &str) -> String {
    let e = load_provider(body).expect_err("should fail to load");
    assert_eq!(e.codes(), ["schema-invalid-value"], "{:#?}", e.errors);
    e.errors[0].message.clone()
}

#[test]
fn git_provider_accepts_working_copy_and_build_keys() {
    let loaded = load_provider(
        "[providers.git]\nurl = \"git@github.com:ofirgall/herdr-app.git\"\n\
         dst = \"~/workspace/personal/herdr-app\"\nbranch = \"master\"\n\
         build = \"make install\"\ncheck = \"test -d /Applications/Herdr.app\"\n\
         uninstall = \"make uninstall\"\nshell = \"bash\"\ntimeout = \"20m\"\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let ProviderConfig::Git(ref g) = loaded.value.packages["herdr"].providers["git"] else {
        panic!("not a git provider");
    };
    assert_eq!(g.dst.as_deref(), Some("~/workspace/personal/herdr-app"));
    assert_eq!(g.branch.as_deref(), Some("master"));
    assert_eq!(g.build.as_deref(), Some("make install"));
    assert_eq!(g.check.as_deref(), Some("test -d /Applications/Herdr.app"));
    assert_eq!(g.uninstall.as_deref(), Some("make uninstall"));
    assert_eq!(g.shell.as_deref(), Some("bash"));
    assert_eq!(g.timeout.as_deref(), Some("20m"));
}

#[test]
fn cargo_provider_accepts_branch() {
    let loaded = load_provider(
        "[providers.cargo]\ngit = \"https://github.com/me/herdr\"\nbranch = \"fork-v0.9.x\"\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let ProviderConfig::Cargo(ref c) = loaded.value.packages["herdr"].providers["cargo"] else {
        panic!("not a cargo provider");
    };
    assert_eq!(c.branch.as_deref(), Some("fork-v0.9.x"));
}

#[test]
fn git_branch_and_rev_together_is_rejected() {
    let m = provider_error("[providers.git]\nurl = \"u\"\nbranch = \"master\"\nrev = \"abc\"\n");
    assert!(m.contains("`branch`") && m.contains("`rev`"), "{m}");
}

#[test]
fn cargo_branch_and_rev_together_is_rejected() {
    let m = provider_error("[providers.cargo]\ngit = \"u\"\nbranch = \"master\"\nrev = \"abc\"\n");
    assert!(m.contains("`branch`") && m.contains("`rev`"), "{m}");
}

#[test]
fn git_destination_outside_home_is_rejected() {
    for dst in ["/opt/app", "relative/app", "~/../etc", "~other/app"] {
        let m = provider_error(&format!("[providers.git]\nurl = \"u\"\ndst = \"{dst}\"\n"));
        assert!(m.contains("`dst") && m.contains("outside the home"), "{m}");
    }
    for dst in ["~", "~/app", "~/a/b"] {
        load_provider(&format!("[providers.git]\nurl = \"u\"\ndst = \"{dst}\"\n"))
            .unwrap_or_else(|e| panic!("{dst}: {:#?}", e.errors));
    }
}

#[test]
fn git_check_uninstall_shell_need_build() {
    for key in ["check", "uninstall", "shell"] {
        let value = if key == "shell" { "sh" } else { "true" };
        let m = provider_error(&format!(
            "[providers.git]\nurl = \"u\"\n{key} = \"{value}\"\n"
        ));
        assert!(
            m.contains(&format!("`{key}`")) && m.contains("`build`"),
            "{m}"
        );
    }
}

const GIT_MIN: &str = "[providers.git]\nurl = \"u\"\nbuild = \"make\"\nbranch = \"master\"\n";

#[test]
fn min_rev_loads_on_git_cargo_and_script() {
    let loaded = load_provider(&format!(
        "{GIT_MIN}min_rev = \"4b58117\"\npin_on_commit = true\n\n\
         [providers.cargo]\ngit = \"u\"\nbranch = \"master\"\nmin_rev = \"c615c7a\"\n\n\
         [providers.script]\ncheck = \"true\"\nrepo = \"~/.local/share/kvim-envs/main/lazy/KoalaVim\"\n\
         min_rev = \"c615c7a0123456789abcdef0123456789abcdef0\"\npin_on_commit = true\n"
    ))
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let p = &loaded.value.packages["herdr"].providers;
    let ProviderConfig::Git(g) = &p["git"] else {
        panic!()
    };
    assert_eq!(g.min_rev.as_deref(), Some("4b58117"));
    assert!(g.pin_on_commit);
    let ProviderConfig::Cargo(c) = &p["cargo"] else {
        panic!()
    };
    assert_eq!(c.min_rev.as_deref(), Some("c615c7a"));
    assert!(!c.pin_on_commit);
    let ProviderConfig::Script(s) = &p["script"] else {
        panic!()
    };
    assert_eq!(
        s.repo.as_deref(),
        Some("~/.local/share/kvim-envs/main/lazy/KoalaVim")
    );
    assert!(s.min_rev.is_some() && s.pin_on_commit);
}

#[test]
fn min_rev_with_rev_is_rejected() {
    // `rev` and `min_rev` both set; `branch` is absent, so the branch rule fires too.
    let e =
        load_provider("[providers.cargo]\ngit = \"u\"\nrev = \"abc1234\"\nmin_rev = \"4b58117\"\n")
            .expect_err("should fail to load");
    assert!(
        e.errors
            .iter()
            .any(|d| d.message.contains("`min_rev` and `rev`")),
        "{:#?}",
        e.errors
    );
}

#[test]
fn min_rev_without_a_branch_is_rejected() {
    let m =
        provider_error("[providers.git]\nurl = \"u\"\nbuild = \"make\"\nmin_rev = \"4b58117\"\n");
    assert!(m.contains("`min_rev`") && m.contains("`branch`"), "{m}");
    let m = provider_error("[providers.cargo]\ngit = \"u\"\nmin_rev = \"4b58117\"\n");
    assert!(m.contains("`min_rev`") && m.contains("`branch`"), "{m}");
}

#[test]
fn script_min_rev_without_repo_is_rejected() {
    let m = provider_error("[providers.script]\ncheck = \"true\"\nmin_rev = \"4b58117\"\n");
    assert!(m.contains("`min_rev`") && m.contains("`repo`"), "{m}");
}

#[test]
fn pin_on_commit_without_min_rev_is_rejected() {
    let m = provider_error(&format!("{GIT_MIN}pin_on_commit = true\n"));
    assert!(
        m.contains("`pin_on_commit`") && m.contains("`min_rev`"),
        "{m}"
    );
}

#[test]
fn min_rev_must_be_7_to_40_hex() {
    for bad in ["4b5811", "4b58117zz", &"a".repeat(41)] {
        let m = provider_error(&format!("{GIT_MIN}min_rev = \"{bad}\"\n"));
        assert!(m.contains("`min_rev") && m.contains("hex"), "{m}");
    }
}

#[test]
fn claude_plugin_loads_a_github_and_a_directory_package() {
    let loaded = load_provider(
        "[providers.claude-plugin]\nplugin = \"markdown-preview\"\n\
         marketplace = \"claude-markdown-viewer\"\n\
         source = { github = \"ofirgall/claude-markdown-viewer\", ref = \"main\" }\n\
         min_rev = \"206f930\"\npin_on_commit = true\nenabled = false\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let ProviderConfig::ClaudePlugin(c) =
        &loaded.value.packages["herdr"].providers["claude-plugin"]
    else {
        panic!()
    };
    assert_eq!(c.plugin.as_deref(), Some("markdown-preview"));
    assert_eq!(c.marketplace.as_deref(), Some("claude-markdown-viewer"));
    let s = c.source.as_ref().unwrap();
    assert_eq!(s.github.as_deref(), Some("ofirgall/claude-markdown-viewer"));
    assert_eq!(s.git_ref.as_deref(), Some("main"));
    assert_eq!(c.enabled, Some(false));
    assert_eq!(c.min_rev.as_deref(), Some("206f930"));
    assert!(c.pin_on_commit);

    let loaded = load_provider(
        "[providers.claude-plugin]\nmarketplace = \"ofir-mods\"\n\
         source = { directory = \"~/.claude/mods\" }\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let ProviderConfig::ClaudePlugin(c) =
        &loaded.value.packages["herdr"].providers["claude-plugin"]
    else {
        panic!()
    };
    assert_eq!(c.plugin, None);
    assert_eq!(
        c.source.as_ref().unwrap().directory.as_deref(),
        Some("~/.claude/mods")
    );
    assert_eq!(c.enabled, None);
}

#[test]
fn claude_plugin_min_rev_rules() {
    let m = provider_error(
        "[providers.claude-plugin]\nmarketplace = \"m\"\nsource = { github = \"o/r\" }\n\
         pin_on_commit = true\n",
    );
    assert!(
        m.contains("`pin_on_commit`") && m.contains("`min_rev`"),
        "{m}"
    );
    let m = provider_error(
        "[providers.claude-plugin]\nmarketplace = \"m\"\nsource = { github = \"o/r\" }\n\
         min_rev = \"4b5811\"\n",
    );
    assert!(m.contains("`min_rev") && m.contains("hex"), "{m}");
}

#[test]
fn claude_plugin_rejects_an_unknown_source_key() {
    let e = load_provider(
        "[providers.claude-plugin]\nmarketplace = \"m\"\nsource = { gitlab = \"o/r\" }\n",
    )
    .expect_err("should fail to load");
    assert!(!e.errors.is_empty());
}

// ------------------------------------------------------------------ `[[skills]]`

fn load_package(toml: &str) -> Result<Repo, LoadErrors> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dots.toml"), "schema = 1\n").unwrap();
    let pkg = dir.path().join("packages/app");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("package.toml"), toml).unwrap();
    Repo::load(dir.path()).map(|l| l.value)
}

#[test]
fn skills_section_parses_with_default_source_and_every_key() {
    let r = load_package(
        "schema = 1\nname = \"app\"\n[providers.git]\nurl = \"u\"\n\
         [[skills]]\nname = \"fork-msg\"\n\
         [[skills]]\nname = \"b\"\nsrc = \"x/b\"\nagents = [\"claude\"]\nwhen = \"os == 'macos'\"\n\
         [skills.frontmatter]\nmodel = \"opus\"\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
    let s = &r.packages["app"].skills;
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].name, "fork-msg");
    assert_eq!(s[0].src, None);
    assert_eq!(s[1].src.as_deref(), Some("x/b"));
    assert_eq!(s[1].agents, ["claude"]);
    assert!(s[1].when.is_some());
    assert_eq!(s[1].frontmatter["model"], "opus");
}

#[test]
fn a_skill_name_that_is_not_one_path_component_fails_naming_the_key() {
    for bad in ["../../hooks/x", "..", ".", "a/b", "a\\\\b", ""] {
        let e = load_package(&format!(
            "schema = 1\nname = \"app\"\n[[skills]]\nname = \"{bad}\"\n"
        ))
        .expect_err(bad);
        let d = only(&e, "schema-invalid-value");
        assert!(d.message.contains("skills[0].name"), "{bad}: {}", d.message);
        assert_eq!(
            d.provenance[0].file.as_deref(),
            Some("packages/app/package.toml")
        );
        assert_eq!(d.provenance[0].line, Some(4), "{bad}");
    }
    // The agent-skill form is checked the same way, default name included.
    let e =
        load_package("schema = 1\nname = \"app\"\n[providers.agent-skill]\nname = \"../../x\"\n")
            .expect_err("agent-skill name");
    let d = only(&e, "schema-invalid-value");
    assert!(
        d.message.contains("providers.agent-skill.name"),
        "{}",
        d.message
    );
    // Names with dots, spaces and `frontmatter` are fine.
    for ok in ["a.b", "frontmatter", "my skill", "..x", "x.."] {
        load_package(&format!(
            "schema = 1\nname = \"app\"\n[[skills]]\nname = \"{ok}\"\n"
        ))
        .unwrap_or_else(|e| panic!("{ok}: {:#?}", e.errors));
    }
}

#[test]
fn a_skill_name_is_given_in_a_platform_table_too() {
    let e = load_package(
        "schema = 1\nname = \"app\"\n[platform.macos]\nskills = [{ name = \"../x\" }]\n",
    )
    .expect_err("platform skill");
    let d = only(&e, "schema-invalid-value");
    assert!(
        d.message.contains("platform.macos.skills[0].name"),
        "{}",
        d.message
    );
}

#[test]
fn two_skills_with_one_name_fail_in_one_package() {
    let e = load_package(
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"x\"\n[[skills]]\nname = \"x\"\n",
    )
    .expect_err("duplicate");
    let d = only(&e, "schema-invalid-value");
    assert!(d.message.contains("skills[1].name") && d.message.contains("already named `x`"));
    // So do `agent-skill` (named like the package by default) and a `[[skills]]` entry.
    let e = load_package(
        "schema = 1\nname = \"app\"\n[providers.agent-skill]\n[[skills]]\nname = \"app\"\n",
    )
    .expect_err("duplicate with agent-skill");
    only(&e, "schema-invalid-value");
}

#[test]
fn a_skill_source_may_not_leave_the_package_and_unknown_keys_are_refused() {
    let e = load_package(
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"x\"\nsrc = \"../outside\"\n",
    )
    .expect_err("escape");
    only(&e, "path-escapes-package");
    let e = load_package("schema = 1\nname = \"app\"\n[[skills]]\nname = \"x\"\nsrcc = \"a\"\n")
        .expect_err("unknown key");
    only(&e, "schema-unknown-key");
}

#[test]
fn a_malformed_frontmatter_edit_is_an_error_naming_the_key_and_line() {
    for (edit, op) in [
        ("{ remove = \"Bash\" }", "remove"),
        ("{ remove = false }", "remove"),
        ("{ add = \"X\" }", "add"),
        ("{ prepend = 3 }", "prepend"),
        ("{ remove = [\"Bash\"], add = \"X\" }", "add"),
    ] {
        for table in ["providers.agent-skill", "skills"] {
            let (head, line) = if table == "skills" {
                ("[[skills]]\nname = \"s\"\n[skills.frontmatter]\n", 8)
            } else {
                ("[providers.agent-skill.frontmatter]\n", 6)
            };
            let e = load_package(&format!(
                "schema = 1\nname = \"app\"\n[providers.git]\nurl = \"u\"\n{head}allowed-tools = {edit}\n"
            ))
            .expect_err(edit);
            let d = only(&e, "schema-invalid-value");
            assert!(
                d.message.contains("allowed-tools") && d.message.contains(&format!("`{op}`")),
                "{edit}: {}",
                d.message
            );
            assert_eq!(
                d.provenance[0].file.as_deref(),
                Some("packages/app/package.toml")
            );
            assert_eq!(d.provenance[0].line, Some(line), "{edit} in {table}");
        }
    }
}

#[test]
fn well_formed_edits_and_real_tables_beside_add_remove_are_accepted() {
    load_package(
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"s\"\n[skills.frontmatter]\n\
         allowed-tools = { remove = [\"Bash\"], add = [\"Read\"] }\n\
         model = { remove = true }\n\
         # a real table that happens to have add/remove next to other keys\n\
         metadata = { add = \"yes\", remove = 2, other = 1 }\n\
         nested = { deep = { prepend = [\"a\"] } }\n",
    )
    .unwrap_or_else(|e| panic!("{:#?}", e.errors));
}

#[test]
fn a_malformed_frontmatter_edit_in_a_platform_table_or_override_is_refused() {
    let e = load_package(
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"s\"\n\
         [skills.platform.macos.frontmatter]\nallowed-tools = { remove = \"Bash\" }\n",
    )
    .expect_err("platform");
    only(&e, "schema-invalid-value");
}
