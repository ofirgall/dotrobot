//! `dots edit`: the command surface (1.3), resolution and containment (3.x), the `--json` read
//! and the editor mode (4.x).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;
use sha2::{Digest, Sha256};

struct Sandbox {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    home: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let base = dots_testkit::canonical(tmp.path());
        let repo = base.join("repo");
        let home = base.join("home");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(repo.join("packages/ghostty")).unwrap();
        fs::write(repo.join("dots.toml"), "schema = 1\n").unwrap();
        fs::write(
            repo.join("packages/ghostty/package.toml"),
            "schema = 1\nname = \"ghostty\"\n",
        )
        .unwrap();
        fs::write(
            base.join("machine.toml"),
            format!("schema = 1\nroot = {:?}\n", repo.display().to_string()),
        )
        .unwrap();
        Sandbox {
            _tmp: tmp,
            base,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_env(args, &[])
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            // Never a real editor: a test that opens one names its own fake script.
            .env("VISUAL", "")
            .env("EDITOR", "false")
            .envs(env.iter().copied())
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "none")
            .env("HOME", self.base.join("sentinel"))
            .current_dir(&self.base)
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(self.base.join("machine.toml"))
            .args(args)
            .output()
            .unwrap()
    }
}

#[test]
fn help_lists_edit() {
    let out = Sandbox::new().run(&["--help", "--color", "never"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.lines().any(|l| l.trim_start().starts_with("edit ")),
        "{text}"
    );
}

#[test]
fn write_without_expect_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--write"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn expect_without_write_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--expect", "none"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn unknown_kind_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--kind", "thing"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn known_kinds_parse() {
    let s = Sandbox::new();
    for k in ["package", "file", "bundle", "override", "todo", "machine"] {
        let out = s.run(&["edit", "ghostty", "--kind", k, "--machine", "--json"]);
        assert_ne!(out.status.code(), Some(64), "{k}: {out:?}");
    }
}

// ------------------------------------------------------------------ fixtures

fn put(path: &std::path::Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Sandbox {
    fn repo(&self) -> PathBuf {
        self.base.join("repo")
    }

    /// Packages in category folders, a todo, a package and bundle sharing a name, and files
    /// that are binary or too large.
    fn rich() -> Sandbox {
        let s = Sandbox::new();
        let repo = s.repo();
        fs::remove_dir_all(repo.join("packages/ghostty")).unwrap();
        let pkg = |dir: &str, name: &str| {
            put(
                &repo.join(dir).join("package.toml"),
                &format!("schema = 1\nname = \"{name}\"\n"),
            );
        };
        pkg("packages/term/ghostty", "ghostty");
        put(
            &repo.join("packages/term/ghostty/config/macos"),
            "font-size = 13\n",
        );
        pkg("packages/karabiner", "karabiner");
        put(
            &repo.join("packages/karabiner/manual/permissions.md"),
            "---\ntitle: Grant access\n---\n\nStep one.\n",
        );
        pkg("packages/desktop", "desktop");
        put(
            &repo.join("bundles/desktop.toml"),
            "schema = 1\npackages = [\"desktop\"]\n",
        );
        pkg("packages/wallpaper", "wallpaper");
        fs::write(
            repo.join("packages/wallpaper/bg.png"),
            [0x89, b'P', 0xff, 0xfe, 0],
        )
        .unwrap();
        fs::write(
            repo.join("packages/wallpaper/big.txt"),
            vec![b'a'; 1024 * 1024 + 1],
        )
        .unwrap();
        fs::write(
            repo.join("packages/wallpaper/ok.txt"),
            vec![b'a'; 1024 * 1024],
        )
        .unwrap();
        s
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        let doc: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {o:?}"));
        (o.status.code().unwrap(), doc)
    }

    /// The error code of a failing `--json` run.
    fn err(&self, args: &[&str]) -> (String, Value) {
        let (code, doc) = self.json(args);
        assert_eq!(code, 1, "{doc:#}");
        (doc["errors"][0]["code"].as_str().unwrap().to_string(), doc)
    }

    /// A run without `--json` (editor mode): exit code and stdout plus stderr.
    fn human(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
        let mut a = args.to_vec();
        a.extend(["--color", "never"]);
        let o = self.run_env(&a, env);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        (o.status.code().unwrap(), text)
    }

    /// An executable script `<name>.sh` with `body`; returns its path.
    fn script(&self, name: &str, body: &str) -> String {
        let p = self.base.join(format!("{name}.sh"));
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        p.display().to_string()
    }

    /// A friend's repo followed through bundle `all`, with a `shell` package.
    fn follow_friend(&self) {
        let r = dots_testkit::GitRepo::init(&self.base.join("friend"));
        r.write_dots_repo();
        r.write("bundles/all.toml", "schema = 1\npackages = [\"shell\"]\n");
        r.write(
            "packages/shell/package.toml",
            "schema = 1\nname = \"shell\"\n\n[[files]]\ndst = \"~/.zshrc\"\nsrc = \"rc\"\nmode = \"link\"\n",
        );
        r.write("packages/shell/rc", "export A=1\n");
        r.commit("first");
        let o = self.run(&[
            "add",
            "bundle",
            &format!("{}:all", r.dir.display()),
            "--yes",
        ]);
        assert_eq!(o.status.code(), Some(0), "{o:?}");
    }
}

fn path_of(doc: &Value) -> String {
    doc["data"]["path"].as_str().unwrap().to_string()
}

fn text_of(doc: &Value, key: &str) -> String {
    doc["errors"][0][key].as_str().unwrap().to_string()
}

// ------------------------------------------------------------------ 3.1 resolution

#[test]
fn package_name_is_its_package_toml_in_a_category_folder() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "package");
    assert_eq!(
        path_of(&doc),
        s.repo()
            .join("packages/term/ghostty/package.toml")
            .display()
            .to_string()
    );
}

#[test]
fn package_file_resolves_inside_the_category_folder() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "ghostty:config/macos"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "file");
    assert_eq!(
        path_of(&doc),
        s.repo()
            .join("packages/term/ghostty/config/macos")
            .display()
            .to_string()
    );
    assert_eq!(doc["data"]["content"], "font-size = 13\n");
}

#[test]
fn bundle_name_is_its_toml() {
    let s = Sandbox::rich();
    put(&s.repo().join("bundles/cli/work.toml"), "schema = 1\n");
    let (code, doc) = s.json(&["edit", "work"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "bundle");
    assert_eq!(
        path_of(&doc),
        s.repo().join("bundles/cli/work.toml").display().to_string()
    );
}

#[test]
fn todo_id_is_the_manual_action_markdown() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "karabiner/permissions"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "todo");
    assert_eq!(doc["data"]["language"], "markdown");
    assert!(path_of(&doc).ends_with("packages/karabiner/manual/permissions.md"));
}

#[test]
fn machine_is_the_machine_file() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "machine"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "machine");
    assert_eq!(
        path_of(&doc),
        s.base.join("machine.toml").display().to_string()
    );
    assert_eq!(doc["data"]["language"], "toml");
}

#[test]
fn machine_is_ambiguous_with_a_package_of_that_name() {
    let s = Sandbox::rich();
    put(
        &s.repo().join("packages/machine/package.toml"),
        "schema = 1\nname = \"machine\"\n",
    );
    let (code, doc) = s.err(&["edit", "machine"]);
    assert_eq!(code, "edit-ambiguous-target", "{doc:#}");
    let (_, doc) = s.json(&["edit", "machine", "--kind", "machine"]);
    assert_eq!(doc["data"]["kind"], "machine");
    let (_, doc) = s.json(&["edit", "machine", "--kind", "package"]);
    assert_eq!(doc["data"]["kind"], "package");
}

#[test]
fn override_address_uses_the_repo_scope_and_machine_flag() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "pkg:ghostty/setting:font_size"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "override");
    assert_eq!(
        path_of(&doc),
        s.repo()
            .join("overrides/packages/ghostty/override.toml")
            .display()
            .to_string()
    );
    let (_, doc) = s.json(&["edit", "pkg:ghostty", "--machine"]);
    assert!(
        path_of(&doc).ends_with(".config/dots/overrides/packages/ghostty/override.toml"),
        "{doc:#}"
    );
    assert!(path_of(&doc).starts_with(&s.home.display().to_string()));
    let (_, doc) = s.json(&["edit", "bundle:desktop", "--kind", "override"]);
    assert!(
        path_of(&doc).ends_with("overrides/bundles/desktop.toml"),
        "{doc:#}"
    );
}

#[test]
fn override_of_a_missing_object_is_unknown_with_a_suggestion() {
    let s = Sandbox::rich();
    let (code, doc) = s.err(&["edit", "pkg:ghostyy"]);
    assert_eq!(code, "edit-unknown-target", "{doc:#}");
    assert!(text_of(&doc, "hint").contains("pkg:ghostty"), "{doc:#}");
}

#[test]
fn package_and_bundle_with_one_name_are_ambiguous_until_kind() {
    let s = Sandbox::rich();
    let (code, doc) = s.err(&["edit", "desktop"]);
    assert_eq!(code, "edit-ambiguous-target", "{doc:#}");
    let msg = text_of(&doc, "message");
    assert!(
        msg.contains("package `desktop`") && msg.contains("bundle `desktop`"),
        "{msg}"
    );
    assert!(text_of(&doc, "hint").contains("package|bundle"), "{doc:#}");
    let (_, doc) = s.json(&["edit", "desktop", "--kind", "bundle"]);
    assert_eq!(doc["data"]["kind"], "bundle");
    assert!(path_of(&doc).ends_with("bundles/desktop.toml"));
    let (_, doc) = s.json(&["edit", "desktop", "--kind", "package"]);
    assert!(path_of(&doc).ends_with("packages/desktop/package.toml"));
}

#[test]
fn unknown_names_get_a_did_you_mean() {
    let s = Sandbox::rich();
    for (target, want) in [
        ("ghosty", "ghostty"),
        ("ghosty:config/macos", "ghostty:config/macos"),
        ("karabiner/permisions", "karabiner/permissions"),
    ] {
        let (code, doc) = s.err(&["edit", target]);
        assert_eq!(code, "edit-unknown-target", "{doc:#}");
        let hint = text_of(&doc, "hint");
        assert!(hint.contains(&format!("`{want}`")), "{target}: {hint}");
    }
}

#[test]
fn kind_restricts_the_rules() {
    let s = Sandbox::rich();
    let (code, _) = s.err(&["edit", "ghostty:config/macos", "--kind", "package"]);
    assert_eq!(code, "edit-unknown-target");
    let (code, _) = s.err(&["edit", "karabiner/permissions", "--kind", "file"]);
    assert_eq!(code, "edit-unknown-target");
}

#[test]
fn followed_alias_address_is_an_override_of_the_followed_item() {
    let s = Sandbox::rich();
    s.follow_friend();
    let (code, doc) = s.json(&["edit", "friend:shell"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "override");
    assert_eq!(
        path_of(&doc),
        s.repo()
            .join("overrides/packages/shell/override.toml")
            .display()
            .to_string()
    );
}

#[test]
fn a_package_named_like_an_alias_makes_alias_targets_ambiguous() {
    let s = Sandbox::rich();
    s.follow_friend();
    put(
        &s.repo().join("packages/friend/package.toml"),
        "schema = 1\nname = \"friend\"\n",
    );
    put(&s.repo().join("packages/friend/shell"), "x\n");
    let (code, doc) = s.err(&["edit", "friend:shell"]);
    assert_eq!(code, "edit-ambiguous-target", "{doc:#}");
    let (_, doc) = s.json(&["edit", "friend:shell", "--kind", "file"]);
    assert_eq!(doc["data"]["kind"], "file");
}

// ------------------------------------------------------------------ 3.2 containment

#[test]
fn parent_components_are_outside() {
    let s = Sandbox::rich();
    let (code, doc) = s.err(&["edit", "ghostty:../../dots.toml"]);
    assert_eq!(code, "edit-outside-target", "{doc:#}");
    assert_eq!(doc["data"], serde_json::json!({}));
    let (code, _) = s.err(&["edit", "ghostty:config/../../x"]);
    assert_eq!(code, "edit-outside-target");
}

#[test]
fn absolute_relpath_is_outside() {
    let s = Sandbox::rich();
    let (code, _) = s.err(&["edit", "ghostty:/etc/passwd"]);
    assert_eq!(code, "edit-outside-target");
}

#[cfg(unix)]
#[test]
fn symlinks_leaving_the_package_are_outside() {
    let s = Sandbox::rich();
    let pkg = s.repo().join("packages/term/ghostty");
    std::os::unix::fs::symlink(s.repo().join("dots.toml"), pkg.join("escape")).unwrap();
    std::os::unix::fs::symlink(s.repo(), pkg.join("dirlink")).unwrap();
    std::os::unix::fs::symlink(s.base.join("nowhere"), pkg.join("dangling")).unwrap();
    for t in [
        "ghostty:escape",
        "ghostty:dirlink/dots.toml",
        "ghostty:dirlink/new",
        "ghostty:dangling",
    ] {
        let (code, doc) = s.err(&["edit", t]);
        assert_eq!(code, "edit-outside-target", "{t}: {doc:#}");
    }
    // A link that stays inside is fine.
    std::os::unix::fs::symlink("config/macos", pkg.join("inside")).unwrap();
    let (code, doc) = s.json(&["edit", "ghostty:inside"]);
    assert_eq!(code, 0, "{doc:#}");
}

#[test]
fn a_directory_or_empty_path_is_an_unknown_target() {
    let s = Sandbox::rich();
    let (code, _) = s.err(&["edit", "ghostty:config"]);
    assert_eq!(code, "edit-unknown-target");
    let (code, _) = s.err(&["edit", "ghostty:"]);
    assert_eq!(code, "edit-unknown-target");
}

#[test]
fn a_missing_package_file_may_be_read_for_creation() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "ghostty:config/new/deep"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["exists"], false);
    assert_eq!(doc["data"]["sha"], Value::Null);
    assert_eq!(doc["data"]["content"], "");
    assert!(!s.repo().join("packages/term/ghostty/config/new").exists());
}

// ------------------------------------------------------------------ 3.3 followed items

#[cfg(unix)]
#[test]
fn followed_items_read_as_read_only_and_refuse_the_editor() {
    let s = Sandbox::rich();
    s.follow_friend();
    let (code, doc) = s.json(&["edit", "shell"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["read_only"], true);
    assert!(path_of(&doc).contains("upstreams/friend"), "{doc:#}");
    let (_, doc) = s.json(&["edit", "shell:rc"]);
    assert_eq!(doc["data"]["read_only"], true);
    assert_eq!(doc["data"]["content"], "export A=1\n");
    let (_, doc) = s.json(&["edit", "all"]);
    assert_eq!(doc["data"]["read_only"], true, "{doc:#}");

    // Editor mode: refused before the editor starts.
    let marker = s.base.join("ran");
    let ed = s.script("touch", &format!("touch {}", marker.display()));
    let (code, text) = s.human(&["edit", "shell"], &[("EDITOR", &ed)]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("edit-followed-item"), "{text}");
    assert!(text.contains("dots edit pkg:shell"), "{text}");
    assert!(!marker.exists());
    let (_, text) = s.human(&["edit", "shell:rc"], &[("EDITOR", &ed)]);
    assert!(text.contains("dots edit pkg:shell/file:~/.zshrc"), "{text}");
    let (_, text) = s.human(&["edit", "all"], &[("EDITOR", &ed)]);
    assert!(text.contains("dots edit bundle:all"), "{text}");
    assert!(!marker.exists());
    // An item that lives in the repo is editable.
    let (_, doc) = s.json(&["edit", "ghostty"]);
    assert_eq!(doc["data"]["read_only"], false);
}

// ------------------------------------------------------------------ 4.1 --json read

#[test]
fn json_read_reports_every_field() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "ghostty:config/macos"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["schema"], "dots/edit@1");
    let d = &doc["data"];
    assert_eq!(d["target"], "ghostty:config/macos");
    assert_eq!(d["kind"], "file");
    assert_eq!(d["exists"], true);
    assert_eq!(d["read_only"], false);
    assert_eq!(d["language"], "text");
    assert_eq!(d["content"], "font-size = 13\n");
    assert_eq!(d["sha"], sha(b"font-size = 13\n").as_str());
    assert_eq!(d.as_object().unwrap().len(), 8, "{d:#}");
}

#[test]
fn language_comes_from_the_file_name() {
    let s = Sandbox::rich();
    let pkg = s.repo().join("packages/term/ghostty");
    for (file, lang) in [
        ("a.toml", "toml"),
        ("a.md", "markdown"),
        ("a.markdown", "markdown"),
        ("a.json", "json"),
        ("a.yml", "yaml"),
        ("a.YAML", "yaml"),
        ("a.conf", "text"),
        ("noext", "text"),
    ] {
        fs::write(pkg.join(file), "x").unwrap();
        let (_, doc) = s.json(&["edit", &format!("ghostty:{file}")]);
        assert_eq!(doc["data"]["language"], lang, "{file}");
    }
}

#[test]
fn a_missing_override_reads_as_its_scaffold_and_writes_nothing() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "pkg:ghostty/setting:font_size"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["exists"], false);
    assert_eq!(doc["data"]["sha"], Value::Null);
    assert_eq!(
        doc["data"]["content"],
        "schema = 1\n\n[settings.font_size]\n"
    );
    assert!(!s.repo().join("overrides").exists());
}

#[test]
fn an_existing_override_reads_with_its_sha() {
    let s = Sandbox::rich();
    put(
        &s.repo().join("overrides/packages/ghostty/override.toml"),
        "schema = 1\n",
    );
    let (_, doc) = s.json(&["edit", "pkg:ghostty"]);
    assert_eq!(doc["data"]["exists"], true);
    assert_eq!(doc["data"]["sha"], sha(b"schema = 1\n").as_str());
}

#[test]
fn binary_files_are_not_text() {
    let s = Sandbox::rich();
    let (code, doc) = s.err(&["edit", "wallpaper:bg.png"]);
    assert_eq!(code, "edit-not-text", "{doc:#}");
}

#[test]
fn files_over_one_mebibyte_are_too_large() {
    let s = Sandbox::rich();
    let (code, _) = s.err(&["edit", "wallpaper:big.txt"]);
    assert_eq!(code, "edit-too-large");
    let (c, doc) = s.json(&["edit", "wallpaper:ok.txt"]);
    assert_eq!(c, 0, "exactly 1 MiB is allowed: {doc:#}");
}

// ------------------------------------------------------------------ 4.2 editor mode

#[cfg(unix)]
#[test]
fn visual_is_preferred_over_editor() {
    let s = Sandbox::rich();
    let out = s.base.join("who");
    let visual = s.script(
        "visual",
        &format!("echo visual > {}\necho '# v' >> \"$1\"", out.display()),
    );
    let editor = s.script("editor", &format!("echo editor > {}", out.display()));
    let (code, text) = s.human(
        &["edit", "ghostty:config/macos"],
        &[("VISUAL", &visual), ("EDITOR", &editor)],
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(fs::read_to_string(&out).unwrap().trim(), "visual");
    // An empty VISUAL falls back to EDITOR.
    let (code, text) = s.human(
        &["edit", "ghostty:config/macos"],
        &[("VISUAL", " "), ("EDITOR", &editor)],
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(fs::read_to_string(&out).unwrap().trim(), "editor");
}

#[cfg(unix)]
#[test]
fn untouched_scaffold_is_removed() {
    let s = Sandbox::rich();
    let ed = s.script("noop", "true");
    let (code, text) = s.human(&["edit", "pkg:ghostty"], &[("EDITOR", &ed)]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("no changes; no override file was created"),
        "{text}"
    );
    assert!(
        !s.repo()
            .join("overrides/packages/ghostty/override.toml")
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn an_edited_scaffold_is_kept_and_reported() {
    let s = Sandbox::rich();
    let ed = s.script("add", "echo 'x = 1' >> \"$1\"");
    let (code, text) = s.human(
        &["edit", "pkg:ghostty/setting:font_size"],
        &[("EDITOR", &ed)],
    );
    assert_eq!(code, 0, "{text}");
    let path = s.repo().join("overrides/packages/ghostty/override.toml");
    assert!(
        text.contains(&format!("created and edited {}", path.display())),
        "{text}"
    );
    assert!(fs::read_to_string(path).unwrap().ends_with("x = 1\n"));
}

#[cfg(unix)]
#[test]
fn editing_a_package_file_does_not_change_its_validity_report() {
    let s = Sandbox::rich();
    let ed = s.script("add2", "echo '# more' >> \"$1\"");
    let (code, text) = s.human(&["edit", "ghostty:config/macos"], &[("EDITOR", &ed)]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("edited "), "{text}");
    // Breaking package.toml leaves the file saved and says it no longer loads.
    let bad = s.script("bad", "echo 'schema = [' > \"$1\"");
    let (code, text) = s.human(&["edit", "ghostty"], &[("EDITOR", &bad)]);
    assert_eq!(code, 0, "{text}");
    assert!(
        fs::read_to_string(s.repo().join("packages/term/ghostty/package.toml"))
            .unwrap()
            .starts_with("schema = [")
    );
}

#[cfg(unix)]
#[test]
fn a_failing_editor_is_editor_failed_and_cleans_the_scaffold() {
    let s = Sandbox::rich();
    let ed = s.script("fail", "echo 'junk' >> \"$1\"\nexit 3");
    let (code, text) = s.human(&["edit", "pkg:ghostty"], &[("EDITOR", &ed)]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("editor-failed"), "{text}");
    assert!(
        !s.repo()
            .join("overrides/packages/ghostty/override.toml")
            .exists()
    );
}

// ------------------------------------------------------------------ 5 write mode

impl Sandbox {
    /// `dots edit <target> --write --expect <expect> --json` with `input` on stdin.
    fn write(&self, target: &str, expect: &str, input: &[u8]) -> (i32, Value) {
        self.write_args(&[target, "--write", "--expect", expect], input)
    }

    fn write_args(&self, args: &[&str], input: &[u8]) -> (i32, Value) {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .env("VISUAL", "")
            .env("EDITOR", "false")
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "none")
            .env("HOME", self.base.join("sentinel"))
            .current_dir(&self.base)
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(self.base.join("machine.toml"))
            .arg("edit")
            .args(args)
            .arg("--json")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let data = input.to_vec();
        let t = std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
        let o = child.wait_with_output().unwrap();
        t.join().unwrap();
        let doc: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {o:?}"));
        (o.status.code().unwrap(), doc)
    }

    fn pkg_dir(&self) -> PathBuf {
        self.repo().join("packages/term/ghostty")
    }
}

fn no_temp_files(dir: &std::path::Path) {
    for e in fs::read_dir(dir).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !n.contains("dots-edit"),
            "left over: {n} in {}",
            dir.display()
        );
    }
}

#[test]
fn a_matching_sha_writes_and_returns_the_new_sha() {
    let s = Sandbox::rich();
    let file = s.pkg_dir().join("config/macos");
    let old = sha(b"font-size = 13\n");
    let (code, doc) = s.write("ghostty:config/macos", &old, b"font-size = 14\n");
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "font-size = 14\n");
    let d = &doc["data"];
    assert_eq!(d["written"], true);
    assert_eq!(d["created"], false);
    assert_eq!(d["sha"], sha(b"font-size = 14\n"));
    assert_eq!(d["valid"], true);
    assert_eq!(d["diagnostics"], serde_json::json!([]));
    assert_eq!(d["kind"], "file");
    assert_eq!(d["exists"], true);
    assert_eq!(d["read_only"], false);
    assert!(d.get("content").is_none());
    no_temp_files(file.parent().unwrap());
}

#[test]
fn a_stale_sha_is_a_conflict_and_leaves_the_file() {
    let s = Sandbox::rich();
    let file = s.pkg_dir().join("config/macos");
    let (code, doc) = s.write("ghostty:config/macos", &sha(b"other"), b"new\n");
    assert_eq!(code, 1, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "edit-conflict");
    assert_eq!(doc["data"]["current_sha"], sha(b"font-size = 13\n"));
    assert_eq!(doc["data"]["target"], "ghostty:config/macos");
    assert_eq!(doc["data"]["kind"], "file");
    assert_eq!(doc["data"]["path"], file.display().to_string());
    assert_eq!(fs::read_to_string(&file).unwrap(), "font-size = 13\n");
    no_temp_files(file.parent().unwrap());
}

#[test]
fn none_creates_a_missing_file_and_its_parents_inside_the_package() {
    let s = Sandbox::rich();
    let (code, doc) = s.write("ghostty:config/work/deep", "none", b"x = 1\n");
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["created"], true);
    assert_eq!(doc["data"]["sha"], sha(b"x = 1\n"));
    let file = s.pkg_dir().join("config/work/deep");
    assert_eq!(fs::read_to_string(&file).unwrap(), "x = 1\n");
    no_temp_files(file.parent().unwrap());
}

#[test]
fn none_on_an_existing_file_is_a_conflict() {
    let s = Sandbox::rich();
    let (code, doc) = s.write("ghostty:config/macos", "none", b"x\n");
    assert_eq!(code, 1);
    assert_eq!(doc["errors"][0]["code"], "edit-conflict");
    assert_eq!(doc["data"]["current_sha"], sha(b"font-size = 13\n"));
    assert_eq!(
        fs::read_to_string(s.pkg_dir().join("config/macos")).unwrap(),
        "font-size = 13\n"
    );
}

#[test]
fn a_sha_on_a_missing_file_is_a_conflict_with_a_null_current_sha() {
    let s = Sandbox::rich();
    let (code, doc) = s.write("ghostty:config/nope", &sha(b"a"), b"x\n");
    assert_eq!(code, 1);
    assert_eq!(doc["errors"][0]["code"], "edit-conflict");
    assert_eq!(doc["data"]["current_sha"], Value::Null);
    assert!(!s.pkg_dir().join("config/nope").exists());
}

#[cfg(unix)]
#[test]
fn the_mode_of_an_existing_file_is_kept_and_a_new_file_is_not_private() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sandbox::rich();
    let file = s.pkg_dir().join("config/macos");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    let (code, doc) = s.write("ghostty:config/macos", &sha(b"font-size = 13\n"), b"a\n");
    assert_eq!(code, 0, "{doc:#}");
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    let (code, _) = s.write("ghostty:config/fresh", "none", b"a\n");
    assert_eq!(code, 0);
    let mode = fs::metadata(s.pkg_dir().join("config/fresh"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_ne!(mode, 0o600);
    assert_eq!(mode & 0o644, 0o644 & mode);
    assert_ne!(mode & 0o044, 0, "readable by group or others: {mode:o}");
}

#[test]
fn an_invalid_expect_is_a_usage_error() {
    let s = Sandbox::rich();
    for bad in ["abc", "NONE", &sha(b"a").to_uppercase(), &sha(b"a")[1..]] {
        let (code, doc) = s.write("ghostty:config/macos", bad, b"x\n");
        assert_eq!(code, 64, "{bad}: {doc:#}");
    }
    assert_eq!(
        fs::read_to_string(s.pkg_dir().join("config/macos")).unwrap(),
        "font-size = 13\n"
    );
}

#[cfg(unix)]
#[test]
fn a_followed_item_cannot_be_written() {
    let s = Sandbox::rich();
    s.follow_friend();
    let (code, doc) = s.write("shell:rc", &sha(b"export A=1\n"), b"export A=2\n");
    assert_eq!(code, 1, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "edit-followed-item");
    let (_, read) = s.json(&["edit", "shell:rc"]);
    assert_eq!(read["data"]["content"], "export A=1\n");
}

#[test]
fn a_write_outside_the_package_is_refused() {
    let s = Sandbox::rich();
    let (code, doc) = s.write("ghostty:../../dots.toml", &sha(b"schema = 1\n"), b"x\n");
    assert_eq!(code, 1, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "edit-outside-target");
    assert_eq!(
        fs::read_to_string(s.repo().join("dots.toml")).unwrap(),
        "schema = 1\n"
    );
}

#[cfg(unix)]
#[test]
fn a_write_through_a_symlink_that_leaves_the_package_is_refused() {
    let s = Sandbox::rich();
    let outside = s.base.join("outside.txt");
    fs::write(&outside, "keep\n").unwrap();
    std::os::unix::fs::symlink(&outside, s.pkg_dir().join("escape")).unwrap();
    let (code, doc) = s.write("ghostty:escape", &sha(b"keep\n"), b"gone\n");
    assert_eq!(code, 1, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "edit-outside-target");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep\n");
}

#[cfg(unix)]
#[test]
fn a_symlink_inside_the_package_is_written_through() {
    let s = Sandbox::rich();
    std::os::unix::fs::symlink("config/macos", s.pkg_dir().join("inside")).unwrap();
    let (code, doc) = s.write("ghostty:inside", &sha(b"font-size = 13\n"), b"y\n");
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        fs::symlink_metadata(s.pkg_dir().join("inside"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(s.pkg_dir().join("config/macos")).unwrap(),
        "y\n"
    );
}

#[test]
fn non_utf8_and_oversized_input_are_refused_before_the_disk_is_touched() {
    let s = Sandbox::rich();
    let file = s.pkg_dir().join("config/macos");
    let (code, doc) = s.write(
        "ghostty:config/macos",
        &sha(b"font-size = 13\n"),
        &[0xff, 0xfe, 0x00],
    );
    assert_eq!(code, 1);
    assert_eq!(doc["errors"][0]["code"], "edit-not-text");
    let big = vec![b'a'; 1024 * 1024 + 1];
    let (code, doc) = s.write("ghostty:config/macos", &sha(b"font-size = 13\n"), &big);
    assert_eq!(code, 1);
    assert_eq!(doc["errors"][0]["code"], "edit-too-large");
    // Exactly 1 MiB is fine.
    let ok = vec![b'a'; 1024 * 1024];
    let (code, doc) = s.write("ghostty:config/macos", &sha(b"font-size = 13\n"), &ok);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(fs::read(&file).unwrap().len(), 1024 * 1024);
    no_temp_files(file.parent().unwrap());
}

#[test]
fn an_existing_binary_file_can_still_be_compared_and_replaced() {
    let s = Sandbox::rich();
    let bin = fs::read(s.repo().join("packages/wallpaper/bg.png")).unwrap();
    let (code, doc) = s.write("wallpaper:bg.png", "none", b"x");
    assert_eq!(code, 1);
    assert_eq!(doc["data"]["current_sha"], sha(&bin));
    let (code, doc) = s.write("wallpaper:bg.png", &sha(&bin), b"text now");
    assert_eq!(code, 0, "{doc:#}");
}

#[test]
fn an_override_is_created_under_overrides() {
    let s = Sandbox::rich();
    let (code, doc) = s.write_args(
        &["pkg:ghostty", "--write", "--expect", "none"],
        b"schema = 1\n",
    );
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "override");
    assert_eq!(doc["data"]["created"], true);
    let p = PathBuf::from(doc["data"]["path"].as_str().unwrap());
    assert!(p.starts_with(s.repo().join("overrides")), "{p:?}");
    assert_eq!(fs::read_to_string(p).unwrap(), "schema = 1\n");
}

#[test]
fn a_directory_without_a_creatable_parent_is_refused_for_other_kinds() {
    let s = Sandbox::rich();
    fs::remove_dir_all(s.repo().join("bundles")).unwrap();
    let (code, doc) = s.write_args(
        &["desktop", "--kind", "bundle", "--write", "--expect", "none"],
        b"schema = 1\n",
    );
    assert_eq!(code, 1, "{doc:#}");
    assert!(!s.repo().join("bundles").exists());
}

#[test]
fn an_unknown_key_is_saved_and_reported_with_its_line() {
    let s = Sandbox::rich();
    let pkg = s.pkg_dir().join("package.toml");
    let old = fs::read(&pkg).unwrap();
    let text = "schema = 1\nname = \"ghostty\"\n\n# a\n# b\n# c\nbogus_key = 1\n";
    let (code, doc) = s.write("ghostty", &sha(&old), text.as_bytes());
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(fs::read_to_string(&pkg).unwrap(), text);
    let diags = doc["data"]["diagnostics"].as_array().unwrap();
    let hit = diags
        .iter()
        .find(|d| d["code"] == "schema-unknown-key")
        .unwrap_or_else(|| panic!("{doc:#}"));
    assert_eq!(hit["line"], 7, "{doc:#}");
    assert_eq!(hit["severity"], "error");
}

#[test]
fn a_syntax_error_is_saved_and_reported_with_line_and_column() {
    let s = Sandbox::rich();
    let pkg = s.pkg_dir().join("package.toml");
    let old = fs::read(&pkg).unwrap();
    let (code, doc) = s.write("ghostty", &sha(&old), b"schema = 1\nname = = \"x\"\n");
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["valid"], false);
    let d = &doc["data"]["diagnostics"][0];
    assert!(d["line"].is_u64() && d["col"].is_u64(), "{doc:#}");
}

#[test]
fn diagnostics_from_other_files_are_left_out() {
    let s = Sandbox::rich();
    // A lint problem in another package (it loads fine).
    put(
        &s.repo().join("packages/karabiner/package.toml"),
        "schema = 1\nname = \"karabiner\"\nrequires = [\"missing-pkg\"]\n",
    );
    let (_, lint) = s.json(&["lint"]);
    assert!(!lint["errors"].as_array().unwrap().is_empty(), "{lint:#}");
    let (code, doc) = s.write("ghostty:config/macos", &sha(b"font-size = 13\n"), b"a\n");
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["diagnostics"], serde_json::json!([]), "{doc:#}");
}

// ------------------------------------------------------------------ 5.4 a repo that does not load

impl Sandbox {
    /// `rich()` with a syntax error in `packages/term/ghostty/package.toml`.
    fn broken() -> Sandbox {
        let s = Sandbox::rich();
        put(
            &s.pkg_dir().join("package.toml"),
            "schema = 1\nname = = \"ghostty\"\n",
        );
        let (code, _) = s.json(&["lint"]);
        assert_eq!(code, 1, "the fixture repo must not load");
        s
    }
}

const BROKEN_TOML: &[u8] = b"schema = 1\nname = = \"ghostty\"\n";

#[test]
fn a_broken_package_toml_still_reads() {
    let s = Sandbox::broken();
    let (code, doc) = s.json(&["edit", "ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "package");
    assert_eq!(doc["data"]["read_only"], false);
    assert_eq!(
        doc["data"]["content"].as_str().unwrap().as_bytes(),
        BROKEN_TOML
    );
    assert_eq!(doc["data"]["sha"], sha(BROKEN_TOML));
    assert!(path_of(&doc).ends_with("packages/term/ghostty/package.toml"));
    assert!(!doc["warnings"].as_array().unwrap().is_empty(), "{doc:#}");
}

#[test]
fn writing_a_fix_makes_the_repo_valid() {
    let s = Sandbox::broken();
    let fixed = b"schema = 1\nname = \"ghostty\"\n";
    let (code, doc) = s.write("ghostty", &sha(BROKEN_TOML), fixed);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["valid"], true, "{doc:#}");
    assert_eq!(doc["data"]["diagnostics"], serde_json::json!([]), "{doc:#}");
    assert_eq!(fs::read(s.pkg_dir().join("package.toml")).unwrap(), fixed);
}

#[test]
fn writing_still_broken_content_reports_a_diagnostic_with_a_position() {
    let s = Sandbox::broken();
    let (code, doc) = s.write(
        "ghostty",
        &sha(BROKEN_TOML),
        b"schema = 1\nname = = = \"x\"\n",
    );
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["valid"], false, "{doc:#}");
    let d = &doc["data"]["diagnostics"][0];
    assert!(d["line"].is_u64() && d["col"].is_u64(), "{doc:#}");
}

#[test]
fn bundle_file_and_machine_resolve_in_a_broken_repo() {
    let s = Sandbox::broken();
    let (code, doc) = s.json(&["edit", "desktop", "--kind", "bundle"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(path_of(&doc).ends_with("bundles/desktop.toml"));
    let (code, doc) = s.json(&["edit", "ghostty:config/macos"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["content"], "font-size = 13\n");
    assert_eq!(doc["data"]["kind"], "file");
    let (code, doc) = s.json(&["edit", "machine"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "machine");
    // A bare `desktop` is still ambiguous, as in a loaded repo.
    assert_eq!(s.err(&["edit", "desktop"]).0, "edit-ambiguous-target");
    let (code, _) = s.err(&["edit", "ghosty"]);
    assert_eq!(code, "edit-unknown-target");
}

#[test]
fn escapes_are_still_refused_in_a_broken_repo() {
    let s = Sandbox::broken();
    assert_eq!(
        s.err(&["edit", "ghostty:../../dots.toml"]).0,
        "edit-outside-target"
    );
}

#[test]
fn override_and_todo_targets_need_a_loadable_repo() {
    let s = Sandbox::broken();
    for args in [
        &["edit", "pkg:ghostty"][..],
        &["edit", "pkg:ghostty/setting:font_size"],
        &["edit", "karabiner/permissions"],
        &["edit", "ghostty", "--kind", "override"],
        &["edit", "karabiner", "--kind", "todo"],
    ] {
        let (code, doc) = s.err(args);
        assert_eq!(code, "edit-repo-broken", "{args:?}: {doc:#}");
        // The load error itself is reported too.
        assert!(doc["errors"].as_array().unwrap().len() > 1, "{doc:#}");
    }
}

#[test]
fn duplicate_package_names_on_disk_are_ambiguous() {
    let s = Sandbox::broken();
    put(
        &s.repo().join("packages/other/ghostty/package.toml"),
        "schema = 1\nname = \"ghostty\"\n",
    );
    let (code, doc) = s.err(&["edit", "ghostty"]);
    assert_eq!(code, "edit-ambiguous-target", "{doc:#}");
    assert_eq!(
        s.err(&["edit", "ghostty:config/macos"]).0,
        "edit-ambiguous-target"
    );
}

#[test]
fn a_loaded_repo_is_unchanged_by_the_filesystem_mode() {
    let s = Sandbox::rich();
    let (code, doc) = s.json(&["edit", "pkg:ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["kind"], "override");
}
