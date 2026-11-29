//! Declarative provider extensions (spec `provider-contract` "Declarative provider
//! extensions", "App plugin review") and the bundled definitions, against a fake `herdr`, `gh`,
//! `pi`, `hyprpm` and `pwsh` that answer with recorded output.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use dots_providers::bundled;
use dots_providers::custom::{CustomDef, CustomProvider};
use dots_providers::{
    Cmd, Ctx, Fetcher, Op, OpKind, Output, Provider, ProviderError, Result, Runner, Spec, Support,
};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};
use serde_json::json;

fn fixture(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/bundled")
            .join(name),
    )
    .unwrap()
}

/// The bundled definition of `id`, as a repo with `use = [id]` gets it (with `over` on top).
fn bundled_provider(id: &str, over: Option<serde_json::Value>) -> CustomProvider {
    let t = bundled::effective(id, over.as_ref(), &[id.to_string()]).unwrap();
    CustomProvider::new(CustomDef::from_json(id, &t).unwrap(), &Facts::default())
}

fn herdr() -> CustomProvider {
    bundled_provider("herdr-plugin", None)
}

fn op(kind: OpKind, spec: Spec, version: Option<&str>) -> Op {
    Op {
        kind,
        spec,
        version: version.map(String::from),
    }
}

fn plugin(name: &str, source: &str) -> Spec {
    Spec::new(name).opt("source", source)
}

fn line(a: &[dots_providers::Action]) -> String {
    a[0].argv.join(" ")
}

/// The command a shell line runs as: the platform shell, its flags, the line.
fn sh(line: &'static str) -> Vec<&'static str> {
    sh_in(None, line)
}

/// Like [`sh`] for a definition with `shell = <kind>`: where that shell lives depends on the
/// machine (a CI runner has `pwsh`, a laptop may not), so ask the lookup the provider uses.
fn sh_in(kind: Option<&str>, line: &'static str) -> Vec<&'static str> {
    let (shell, flags) = dots_providers::script::shell_command(kind);
    let shell: &'static str = Box::leak(shell.to_string_lossy().into_owned().into_boxed_str());
    let mut v = vec![shell];
    v.extend(flags.iter().copied());
    v.push(line);
    v
}

fn ctx_with(r: &Arc<RecordingRunner>) -> Ctx {
    Ctx {
        runner: r.clone(),
        ..Ctx::default()
    }
}

// ------------------------------------------------------------------ herdr scenarios

#[test]
fn source_kind_table_picks_the_local_command() {
    let a = herdr()
        .plan(&[op(OpKind::Install, plugin("x", "local:~/p/x"), None)])
        .unwrap();
    assert!(
        line(&a).ends_with("herdr plugin link ~/p/x"),
        "{}",
        line(&a)
    );
    let a = herdr()
        .plan(&[op(
            OpKind::Install,
            plugin("nvim", "KoalaVim/herdr-nvim-aware"),
            None,
        )])
        .unwrap();
    assert!(line(&a).ends_with("herdr plugin install KoalaVim/herdr-nvim-aware --yes"));
}

#[test]
fn a_command_table_without_the_kind_names_what_it_has() {
    let t = json!({"installed": "ls", "install": {"github": "g {source}"}});
    let p = CustomProvider::new(CustomDef::from_json("x", &t).unwrap(), &Facts::default());
    let err = p
        .plan(&[op(OpKind::Install, plugin("x", "local:/p"), None)])
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("`local` source") && err.contains("github"),
        "{err}"
    );
}

#[test]
fn herdr_plugin_pinned_to_a_rev() {
    // The rev may sit in the package's provider block (`version = "5e9c1ec"`) ...
    let spec = plugin("herdr-nvim-aware", "KoalaVim/herdr-nvim-aware").opt("version", "5e9c1ec");
    let a = herdr().plan(&[op(OpKind::Install, spec, None)]).unwrap();
    assert_eq!(
        a[0].argv
            .join(" ")
            .split_once("herdr")
            .map(|(_, r)| r.trim()),
        Some("plugin install KoalaVim/herdr-nvim-aware --ref 5e9c1ec --yes")
    );
    // ... or arrive as the op's version (what the plan resolved).
    let a = herdr()
        .plan(&[op(
            OpKind::Install,
            plugin("n", "KoalaVim/herdr-nvim-aware"),
            Some("abc1234"),
        )])
        .unwrap();
    assert!(line(&a).contains("--ref abc1234 --yes"), "{}", line(&a));
    assert_eq!(herdr().caps().exact_version, Support::Yes);
}

#[test]
fn eight_plugins_are_read_with_one_list_and_installed_one_per_call() {
    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("herdr plugin list --json"),
        Output::ok(&fixture("herdr-list.json")),
    );
    let p = herdr();
    let m = p.installed(&ctx_with(&r)).unwrap();
    assert_eq!(m.len(), 3);
    assert_eq!(r.count(), 1, "one batched read: {:?}", r.lines());
    // `batch = false`: eight installs are eight actions.
    let ops: Vec<Op> = (0..8)
        .map(|i| {
            op(
                OpKind::Install,
                plugin(&format!("p{i}"), &format!("o/p{i}")),
                None,
            )
        })
        .collect();
    let a = p.plan(&ops).unwrap();
    assert_eq!(a.len(), 8);
    assert!(a.iter().all(|x| x.ops.len() == 1));
    assert!(!p.caps().batch_install);
}

#[test]
fn plugin_id_differs_from_the_package_name() {
    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("herdr plugin list --json"),
        Output::ok(&fixture("herdr-list.json")),
    );
    let m = herdr().installed(&ctx_with(&r)).unwrap();
    // `[providers.herdr-plugin] id = "persiyanov.reviewr"` makes this the native name.
    let native = "persiyanov.reviewr";
    assert!(m.contains_key(native));
    assert_eq!(
        m[native].version,
        "9f3c2a1d0e8b7c6a5d4e3f2a1b0c9d8e7f6a5b4c"
    );
}

#[test]
fn a_disabled_plugin_is_installed_not_missing() {
    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("herdr plugin list --json"),
        Output::ok(&fixture("herdr-list.json")),
    );
    let m = herdr().installed(&ctx_with(&r)).unwrap();
    let off = &m["herdr-notify"];
    assert_eq!(off.version, "1111111111111111111111111111111111111111");
}

#[test]
fn upgrade_moves_the_rev_with_the_new_ref() {
    let a = herdr()
        .plan(&[op(
            OpKind::Upgrade,
            plugin("herdr-navigator", "ofirgall/herdr-navigator"),
            Some("deadbeef"),
        )])
        .unwrap();
    assert_eq!(a[0].kind, OpKind::Upgrade);
    assert!(
        line(&a).ends_with("herdr plugin install ofirgall/herdr-navigator --ref deadbeef --yes"),
        "{}",
        line(&a)
    );
}

#[test]
fn uninstall_and_latest_follow_the_source_kind() {
    let a = herdr()
        .plan(&[
            op(OpKind::Remove, plugin("a", "o/a"), None),
            op(OpKind::Remove, plugin("b", "local:~/b"), None),
        ])
        .unwrap();
    assert!(line(&a).ends_with("herdr plugin uninstall a"));
    assert!(a[1].argv.join(" ").ends_with("herdr plugin unlink b"));
    assert!(herdr().caps().uninstall);

    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("git ls-remote https://github.com/o/a HEAD"),
        Output::ok("0123abcd\tHEAD\n"),
    );
    let l = herdr()
        .latest(
            &ctx_with(&r),
            &[plugin("a", "o/a/sub"), plugin("b", "local:~/b")],
        )
        .unwrap();
    assert_eq!(l["a"].version, "0123abcd");
    assert!(!l.contains_key("b"), "a local plugin has no latest");
}

#[test]
fn without_an_uninstall_the_plan_says_so() {
    let t = json!({"installed": "ls", "install": "i {name}"});
    let p = CustomProvider::new(CustomDef::from_json("x", &t).unwrap(), &Facts::default());
    assert!(!p.caps().uninstall);
    let e = p
        .plan(&[op(OpKind::Remove, Spec::new("a"), None)])
        .unwrap_err()
        .to_string();
    assert!(e.contains("cannot uninstall"), "{e}");
}

#[test]
fn plugin_config_variable_is_the_output_of_its_command() {
    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("herdr plugin config-dir persiyanov.reviewr"),
        Output::ok("/h/.config/herdr/plugins/persiyanov.reviewr/config\n"),
    );
    let v = herdr()
        .resolve_var(
            &ctx_with(&r),
            &plugin("persiyanov.reviewr", "ofirgall/herdr-reviewr"),
            "plugin_config",
        )
        .unwrap();
    assert_eq!(
        v.as_deref(),
        Some("/h/.config/herdr/plugins/persiyanov.reviewr/config")
    );
    assert_eq!(
        herdr()
            .resolve_var(&ctx_with(&r), &Spec::new("x"), "nope")
            .unwrap(),
        None
    );
    // Not installed yet: no value, an error that says why.
    let r2 = Arc::new(RecordingRunner::new());
    r2.on(
        &sh("herdr plugin config-dir x"),
        Output::fail(1, "no such plugin"),
    );
    assert!(
        herdr()
            .resolve_var(&ctx_with(&r2), &Spec::new("x"), "plugin_config")
            .is_err()
    );
}

// ------------------------------------------------------------------ review

const MANIFEST: &str = r#"
name = "reviewr"
[[build]]
command = "cargo build --release"
[[startup]]
command = "./start.sh"
"#;

fn local_plugin(dir: &Path, manifest: Option<&str>) -> Spec {
    fs::create_dir_all(dir).unwrap();
    if let Some(m) = manifest {
        fs::write(dir.join("herdr-plugin.toml"), m).unwrap();
    }
    plugin("reviewr", &format!("local:{}", dir.display()))
}

#[test]
fn review_lists_the_manifest_commands_before_anything_is_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = local_plugin(&tmp.path().join("p"), Some(MANIFEST));
    let r = Arc::new(RecordingRunner::new());
    let cmds = herdr().review(&ctx_with(&r), &spec, None).unwrap();
    assert_eq!(cmds, ["cargo build --release", "./start.sh"]);
    assert!(r.count() == 0, "reading a manifest runs nothing");
    // No manifest, no commands.
    let spec = local_plugin(&tmp.path().join("q"), None);
    assert!(
        herdr()
            .review(&ctx_with(&r), &spec, None)
            .unwrap()
            .is_empty()
    );
}

#[derive(Debug, Default)]
struct Raw(Mutex<Vec<String>>);

impl Fetcher for Raw {
    fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        self.0.lock().unwrap().push(url.to_string());
        Ok(MANIFEST.as_bytes().to_vec())
    }
}

#[test]
fn a_github_plugin_manifest_is_read_at_the_pinned_rev() {
    let raw = Arc::new(Raw::default());
    let ctx = Ctx {
        fetcher: raw.clone(),
        ..Ctx::default()
    };
    let spec = plugin("r", "ofirgall/herdr-plugins/reviewr");
    let cmds = herdr().review(&ctx, &spec, Some("5e9c1ec")).unwrap();
    assert_eq!(cmds.len(), 2);
    assert_eq!(
        raw.0.lock().unwrap()[0],
        "https://raw.githubusercontent.com/ofirgall/herdr-plugins/5e9c1ec/reviewr/herdr-plugin.toml"
    );
}

#[test]
fn scripts_deny_refuses_a_plugin_whose_manifest_lists_a_command() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = local_plugin(&tmp.path().join("p"), Some(MANIFEST));
    let r = Arc::new(RecordingRunner::new());
    let ctx = Ctx {
        log_dir: tmp.path().join("logs"),
        ..ctx_with(&r)
    };
    let p = herdr().with_scripts_deny(true);
    let a = p.plan(&[op(OpKind::Install, spec.clone(), None)]).unwrap();
    match p.exec(&ctx, &a[0]) {
        Err(ProviderError::Coded { code, message, .. }) => {
            assert_eq!(code, "scripts-denied");
            assert!(message.contains("cargo build --release"), "{message}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(r.count() == 0, "nothing was installed");

    // A plugin with no listed commands installs; so does any plugin when scripts are allowed.
    let clean = local_plugin(&tmp.path().join("clean"), Some("name = \"x\"\n"));
    let a = p.plan(&[op(OpKind::Install, clean, None)]).unwrap();
    assert!(p.exec(&ctx, &a[0]).unwrap().success);
    let a = herdr().plan(&[op(OpKind::Install, spec, None)]).unwrap();
    assert!(herdr().exec(&ctx, &a[0]).unwrap().success);
}

// ------------------------------------------------------------------ declaration

#[test]
fn json_projection_reads_several_fields() {
    let t = json!({
        "installed": {"cmd": "list", "parse": "json:a.items[].{id: pid, version: src.rev, source: src.url, enabled: on}"},
        "install": "i"
    });
    let p = CustomProvider::new(CustomDef::from_json("x", &t).unwrap(), &Facts::default());
    let r = Arc::new(RecordingRunner::new());
    r.on(
        &sh("list"),
        Output::ok(
            r#"{"a":{"items":[{"pid":"one","src":{"rev":"r1","url":"u1"},"on":false},{"pid":"two"},{"nope":1}]}}"#,
        ),
    );
    let m = p.installed(&ctx_with(&r)).unwrap();
    assert_eq!(m["one"].version, "r1");
    assert_eq!(m["one"].source.as_deref(), Some("u1"));
    assert_eq!(m["two"].version, "unknown");
    assert_eq!(m.len(), 2);
}

#[test]
fn declaration_extensions_are_validated() {
    let bad = |v: serde_json::Value| CustomDef::from_json("x", &v).unwrap_err().to_string();
    let base = |k: &str, v: serde_json::Value| {
        let mut t = json!({"installed": "l", "install": "i"});
        t[k] = v;
        t
    };
    assert!(bad(base("upgrade", json!(3))).contains("upgrade"));
    assert!(bad(base("vars", json!({"a": 1}))).contains("vars.a"));
    assert!(bad(base("review", json!({"manifest": "m"}))).contains("review.commands"));
    assert!(
        bad(json!({"installed": {"cmd": "l", "parse": "json:a.{version: v}"}, "install": "i"}))
            .contains("`id` field")
    );
    assert!(
        bad(json!({"installed": "l", "install": {"github": "g"}, "batch": true}))
            .contains("{names}")
    );
}

#[test]
fn placeholder_filters_and_optional_segments() {
    let t = json!({
        "installed": "l",
        "install": "x {source|repo} {source|base|strip:gh-} {version:--ref } {name}"
    });
    let p = CustomProvider::new(CustomDef::from_json("x", &t).unwrap(), &Facts::default());
    let a = p
        .plan(&[op(
            OpKind::Install,
            plugin("n", "o/gh-dash/sub"),
            Some("v1"),
        )])
        .unwrap();
    assert_eq!(a[0].argv, ["x", "o/gh-dash", "sub", "--ref", "v1", "n"]);
    let a = p
        .plan(&[op(OpKind::Install, plugin("n", "o/r"), None)])
        .unwrap();
    assert_eq!(a[0].argv, ["x", "o/r", "r", "n"]);
}

#[test]
fn lock_key_serializes_instances() {
    assert_eq!(
        bundled_provider("pi-package", None).lock_key().as_deref(),
        Some("pi")
    );
    assert_eq!(herdr().lock_key(), None);
}

// ------------------------------------------------------------------ bundled definitions

#[test]
fn use_enables_a_bundled_definition_and_a_table_overrides_a_key() {
    let t = bundled::effective("gh-ext", None, &["gh-ext".into()]).unwrap();
    let p = CustomProvider::new(
        CustomDef::from_json("gh-ext", &t).unwrap(),
        &Facts::default(),
    );
    let a = p
        .plan(&[op(
            OpKind::Install,
            plugin("dlvhdr/gh-dash", "dlvhdr/gh-dash"),
            None,
        )])
        .unwrap();
    assert_eq!(a[0].argv.join(" "), "gh extension install dlvhdr/gh-dash");

    // Override one key: `batch = false` stays, the install line changes.
    let over = json!({"install": "gh extension install --pin {source}"});
    let p = bundled_provider("gh-ext", Some(over));
    let a = p
        .plan(&[op(OpKind::Install, plugin("a", "o/gh-a"), None)])
        .unwrap();
    assert_eq!(a[0].argv.join(" "), "gh extension install --pin o/gh-a");
    assert!(!p.caps().batch_install);
    assert_eq!(
        p.plan(&[op(OpKind::Remove, plugin("o/gh-a", "o/gh-a"), None)])
            .unwrap()[0]
            .argv
            .join(" "),
        "gh extension remove a"
    );
}

#[test]
fn a_bundled_id_not_in_use_is_a_plain_table() {
    assert!(bundled::effective("gh-ext", None, &[]).is_none());
    assert!(
        bundled::not_enabled_hint("gh-ext")
            .unwrap()
            .contains("[providers] use")
    );
    assert!(bundled::not_enabled_hint("go").is_none());
    // A repo's own full definition of the same id (an interim custom provider) stays as written.
    let own = json!({"installed": "l", "install": "mine {name}"});
    assert_eq!(bundled::effective("gh-ext", Some(&own), &[]), Some(own));
}

/// Recorded `gh extension list`, `pi list`, `hyprpm list` and `Get-InstalledModule` output
/// parse into the names the definitions' install commands use.
#[test]
fn bundled_definitions_read_their_recorded_listings() {
    let read = |id: &str, cmd: &'static str, file: &str| {
        let r = Arc::new(RecordingRunner::new());
        let kind = (id == "psmodule").then_some("pwsh");
        r.on(&sh_in(kind, cmd), Output::ok(&fixture(file)));
        bundled_provider(id, None).installed(&ctx_with(&r)).unwrap()
    };
    let gh = read("gh-ext", "gh extension list", "gh-list.txt");
    assert_eq!(gh["dlvhdr/gh-dash"].version, "v4.1.0");
    assert_eq!(gh.len(), 2);
    let pi = read("pi-package", "pi list", "pi-list.txt");
    assert!(pi.contains_key("npm:@scope/pi-skills") && pi.contains_key("git:github.com/o/r"));
    let hypr = read("hyprpm", "hyprpm list", "hyprpm-list.txt");
    assert!(hypr.contains_key("hyprland-plugins"));
    let ps = read(
        "psmodule",
        "Get-InstalledModule | ForEach-Object { [pscustomobject]@{ name = $_.Name; version = [string]$_.Version } } | ConvertTo-Json -AsArray",
        "psmodule-list.json",
    );
    assert_eq!(ps["PSReadLine"].version, "2.3.5");
}

#[test]
fn bundled_install_upgrade_and_uninstall_lines() {
    let one = |id: &str, kind: OpKind, spec: Spec, v: Option<&str>| {
        bundled_provider(id, None)
            .plan(&[op(kind, spec, v)])
            .unwrap()[0]
            .argv
            .join(" ")
    };
    assert!(
        one("pi-package", OpKind::Install, Spec::new("npm:pi-x"), None)
            .ends_with("pi install npm:pi-x")
    );
    assert!(
        one("pi-package", OpKind::Remove, Spec::new("npm:pi-x"), None)
            .ends_with("pi remove npm:pi-x")
    );
    assert!(
        one(
            "hyprpm",
            OpKind::Install,
            plugin("hp", "https://github.com/hyprwm/hyprland-plugins"),
            None
        )
        .ends_with("hyprpm add https://github.com/hyprwm/hyprland-plugins")
    );
    let ps = one(
        "psmodule",
        OpKind::Install,
        Spec::new("PSReadLine"),
        Some("2.3.5"),
    );
    assert!(
        ps.ends_with("Install-Module -Name PSReadLine -Scope CurrentUser -Force -AcceptLicense -RequiredVersion 2.3.5"),
        "{ps}"
    );
    assert!(
        one(
            "gh-ext",
            OpKind::Upgrade,
            plugin("o/gh-dash", "o/gh-dash"),
            None
        )
        .ends_with("gh extension upgrade dash")
    );
}

// ------------------------------------------------------------------ conformance

/// An in-memory `herdr`: `plugin list --json` prints what is installed, `plugin install` adds a
/// plugin at its `--ref` (or a fixed head), `plugin uninstall` removes it.
#[derive(Debug, Default)]
struct FakeHerdr {
    plugins: Mutex<Vec<(String, String)>>,
}

impl Runner for FakeHerdr {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        let line = cmd.line();
        let mut p = self.plugins.lock().unwrap();
        if line.contains("herdr --version") {
            return Ok(Output::ok("herdr 0.9\n"));
        }
        if line.contains("herdr plugin list --json") {
            let items: Vec<_> = p
                .iter()
                .map(|(id, rev)| {
                    json!({"plugin_id": id, "enabled": true, "source": {"resolved_commit": rev}})
                })
                .collect();
            return Ok(Output::ok(
                &json!({"result": {"plugins": items}}).to_string(),
            ));
        }
        let words: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        // `herdr plugin install <src> [--ref r] --yes` runs as argv (plain command line).
        if cmd.program.to_string_lossy().ends_with("herdr") || words.first() == Some(&"plugin") {
            let w: Vec<&str> = if words.first() == Some(&"plugin") {
                words
            } else {
                return Ok(Output::fail(127, "unexpected"));
            };
            match w.get(1) {
                Some(&"install") => {
                    let name = w[2].rsplit('/').next().unwrap().to_string();
                    let rev = w
                        .iter()
                        .position(|a| *a == "--ref")
                        .map_or("headhead".to_string(), |i| w[i + 1].to_string());
                    p.retain(|(n, _)| *n != name);
                    p.push((name, rev));
                    return Ok(Output::ok("installed\n"));
                }
                Some(&"uninstall") => {
                    p.retain(|(n, _)| n != w[2]);
                    return Ok(Output::ok("removed\n"));
                }
                _ => {}
            }
        }
        Ok(Output::fail(127, "unexpected command"))
    }
}

#[cfg(unix)]
conformance_test!(bundled_herdr_plugin_conforms, {
    let backend = FakeHerdr::default();
    backend
        .plugins
        .lock()
        .unwrap()
        .push(("alpha".to_string(), "1111111".to_string()));
    let fixture = ConformanceFixture::new("alpha", "beta")
        .exact_version("2222222")
        .backend(Arc::new(backend));
    (herdr(), fixture)
});
