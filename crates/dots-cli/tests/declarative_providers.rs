//! End to end: the bundled `herdr-plugin` provider against a fake `herdr` on `PATH`
//! (spec `provider-contract` "Declarative provider extensions", "Bundled provider
//! definitions", "Provider scope").
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// Logs every call to `$HERDR_LOG`; `plugin list --json` prints `$HERDR_LIST`'s file.
const FAKE_HERDR: &str = r#"#!/bin/sh
echo "$*" >> "$HERDR_LOG"
case "$1 $2 $3" in
  "plugin list --json") cat "$HERDR_LIST"; exit 0 ;;
  "plugin install "*)
    name=$(basename "$3")
    printf '{"result":{"plugins":[{"plugin_id":"%s","enabled":true,"source":{"resolved_commit":"abc"}}]}}' "$name" > "$HERDR_LIST"
    exit 0 ;;
  "plugin config-dir "*) grep -q "\"plugin_id\":\"$3\"" "$HERDR_LIST" || exit 1; echo "$HOME/.config/herdr/plugins/$3/config"; exit 0 ;;
esac
exit 0
"#;

struct Sandbox {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
    root: PathBuf,
}

impl Sandbox {
    /// A repo with `dots.toml` (`manifest`) and the given `(name, package.toml)` packages, all
    /// in one bundle, and a fake `herdr` whose list is `list`.
    fn new(manifest: &str, packages: &[(&str, &str)], list: &str) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        write(&root.join("dots.toml"), manifest);
        let mut names = Vec::new();
        for (name, toml) in packages {
            write(&root.join(format!("packages/{name}/package.toml")), toml);
            names.push(format!("\"{name}\""));
        }
        write(
            &root.join("bundles/all.toml"),
            &format!("schema = 1\npackages = [{}]\n", names.join(", ")),
        );
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let machine = tmp.path().join("machine.toml");
        write(
            &machine,
            &format!(
                "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
                root.display().to_string()
            ),
        );
        write(&tmp.path().join("bin/herdr"), FAKE_HERDR);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                tmp.path().join("bin/herdr"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        write(&tmp.path().join("list.json"), list);
        Sandbox {
            tmp,
            home,
            machine,
            root,
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.tmp.path().join("herdr.log")).unwrap_or_default()
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let path = format!(
            "{}:{}",
            self.tmp.path().join("bin").display(),
            dots_testkit::system_path()
        );
        let o = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", path)
            .env("SHELL", "/bin/zsh")
            .env("DOTS_PROVIDERS", "herdr-plugin,gh-ext,tb-plugin")
            .env("HOME", &self.home)
            .env("HERDR_LOG", self.tmp.path().join("herdr.log"))
            .env("HERDR_LIST", self.tmp.path().join("list.json"))
            .current_dir(self.tmp.path())
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(&self.machine)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
            o.status.success(),
        )
    }
}

const LIST: &str = r#"{"result":{"plugins":[
  {"plugin_id":"persiyanov.reviewr","enabled":true,"source":{"resolved_commit":"9f3c2a1d0e8b7c6a5d4e3f2a1b0c9d8e7f6a5b4c"}},
  {"plugin_id":"herdr-notify","enabled":false,"source":{"resolved_commit":"1111111111111111111111111111111111111111"}}
]}}"#;

fn plugin_pkg(name: &str, block: &str) -> (String, String) {
    (
        name.to_string(),
        format!("schema = 1\nname = \"{name}\"\n[providers.herdr-plugin]\n{block}\n"),
    )
}

fn sandbox_with(plugins: &[(&str, &str)], list: &str) -> Sandbox {
    let pkgs: Vec<(String, String)> = plugins.iter().map(|(n, b)| plugin_pkg(n, b)).collect();
    let refs: Vec<(&str, &str)> = pkgs.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    Sandbox::new(
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"herdr-plugin\"]\n",
        &refs,
        list,
    )
}

#[test]
#[cfg(unix)]
fn plan_pins_to_the_rev_reads_once_and_matches_ids_and_disabled_plugins() {
    let plugins: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("plug{i}"),
                format!("source = \"o/plug{i}\"\nversion = \"5e9c1e{i}\""),
            )
        })
        .collect();
    let mut all: Vec<(&str, &str)> = plugins
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_str()))
        .collect();
    // The installed id differs from the package name; the disabled plugin is still there.
    all.push((
        "herdr-reviewr",
        "id = \"persiyanov.reviewr\"\nsource = \"ofirgall/herdr-reviewr\"",
    ));
    all.push(("herdr-notify", "source = \"ofirgall/herdr-notify\""));
    let sb = sandbox_with(&all, LIST);
    let (out, err, _) = sb.run(&["plan", "-v"]);
    let all_text = format!("{out}{err}");
    // One batched read for ten plugin packages.
    let reads = sb
        .log()
        .lines()
        .filter(|l| *l == "plugin list --json")
        .count();
    assert_eq!(reads, 1, "{}\n{all_text}", sb.log());
    // The rev pin reaches the install command.
    assert!(
        all_text.contains("herdr plugin install o/plug3 --ref 5e9c1e3 --yes"),
        "{all_text}"
    );
    // Installed under another id, and installed but disabled: nothing planned for them.
    assert!(!all_text.contains("ofirgall/herdr-reviewr"), "{all_text}");
    assert!(!all_text.contains("ofirgall/herdr-notify"), "{all_text}");
}

#[test]
#[cfg(unix)]
fn a_bundled_provider_must_be_listed_in_use() {
    let sb = Sandbox::new(
        "schema = 1\nname = \"t\"\n",
        &[(
            "dash",
            "schema = 1\nname = \"dash\"\n[providers.gh-ext]\nsource = \"dlvhdr/gh-dash\"\n",
        )],
        "{}",
    );
    let (out, err, _) = sb.run(&["plan"]);
    let text = format!("{out}{err}");
    assert!(text.contains("[providers] use"), "{text}");
}

#[test]
#[cfg(unix)]
fn a_package_scoped_provider_is_visible_to_dependents_only() {
    let def = "schema = 1\nname = \"toolbox\"\n[providers.tb-plugin]\n\
        available = \"true\"\ninstalled = \"true\"\ninstall = \"tb add {name}\"\nbatch = false\n";
    let dep = "schema = 1\nname = \"dep\"\nrequires = [\"toolbox\"]\n[providers.tb-plugin]\nname = \"p1\"\n";
    let other = "schema = 1\nname = \"other\"\n[providers.tb-plugin]\nname = \"p2\"\n";
    let sb = Sandbox::new(
        "schema = 1\nname = \"t\"\n",
        &[("toolbox", def), ("dep", dep), ("other", other)],
        "{}",
    );
    let (out, err, _) = sb.run(&["plan", "-v"]);
    let text = format!("{out}{err}");
    assert!(text.contains("tb add p1"), "{text}");
    assert!(!text.contains("tb add p2"), "{text}");
}

/// `dst = "{plugin_config}/config.sh"`: the variable is what the provider's `vars.plugin_config`
/// command prints for the plugin (`herdr plugin config-dir <id>`).
#[test]
#[cfg(unix)]
fn plugin_config_variable_places_the_file() {
    let pkg = "schema = 1\nname = \"herdr-rename\"\n[providers.herdr-plugin]\nid = \"persiyanov.reviewr\"\nsource = \"o/herdr-rename\"\n\
        [[files]]\nsrc = \"config.sh\"\ndst = \"{plugin_config}/config.sh\"\n";
    let sb = Sandbox::new(
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"herdr-plugin\"]\n",
        &[("herdr-rename", pkg)],
        LIST,
    );
    write(
        &sb.root.join("packages/herdr-rename/config.sh"),
        "echo hi\n",
    );
    let (out, err, _) = sb.run(&["plan"]);
    let text = format!("{out}{err}");
    assert!(
        text.contains(".config/herdr/plugins/persiyanov.reviewr/config/config.sh"),
        "{text}"
    );
    assert!(
        sb.log().contains("plugin config-dir persiyanov.reviewr"),
        "{}",
        sb.log()
    );
}

/// Before the plugin exists its variable has no value: the plan still shows the install, and
/// the file waits.
#[test]
#[cfg(unix)]
fn plugin_config_variable_waits_for_the_install() {
    let pkg = "schema = 1\nname = \"herdr-rename\"\n[providers.herdr-plugin]\nsource = \"o/herdr-rename\"\n\
        [[files]]\nsrc = \"config.sh\"\ndst = \"{plugin_config}/config.sh\"\n";
    let sb = Sandbox::new(
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"herdr-plugin\"]\n",
        &[("herdr-rename", pkg)],
        r#"{"result":{"plugins":[]}}"#,
    );
    write(
        &sb.root.join("packages/herdr-rename/config.sh"),
        "echo hi\n",
    );
    let (out, err, _) = sb.run(&["plan", "-v"]);
    let text = format!("{out}{err}");
    assert!(
        text.contains("herdr plugin install o/herdr-rename --yes"),
        "{text}"
    );
    assert!(text.contains("{plugin_config}/config.sh"), "{text}");
    assert!(text.contains("resolved after install"), "{text}");

    // `apply` installs, then places the file where the new plugin's config dir is.
    let (out, err, ok) = sb.run(&["apply", "--yes"]);
    assert!(ok, "{out}{err}");
    let placed = sb
        .home
        .join(".config/herdr/plugins/herdr-rename/config/config.sh");
    assert!(
        std::fs::symlink_metadata(&placed).is_ok(),
        "{out}{err}\n{}",
        sb.log()
    );
}

/// A package pinned with `version = "git:<rev>"`: installed at that rev (the list prints the
/// full commit) there is nothing to do; at another rev it is upgraded with the pinned `--ref`;
/// absent, it installs at the rev.
#[test]
#[cfg(unix)]
fn a_pinned_plugin_follows_its_rev() {
    let pkg = |n: &str| {
        (
            n.to_string(),
            format!(
                "schema = 1\nname = \"{n}\"\nversion = \"git:5e9c1ec\"\n[providers.herdr-plugin]\nsource = \"o/{n}\"\n"
            ),
        )
    };
    let list = r#"{"result":{"plugins":[
      {"plugin_id":"at-rev","enabled":true,"source":{"resolved_commit":"5e9c1ec0000000000000000000000000000000aa"}},
      {"plugin_id":"behind","enabled":true,"source":{"resolved_commit":"0000000000000000000000000000000000000000"}}
    ]}}"#;
    let pkgs: Vec<(String, String)> = ["at-rev", "behind", "absent"]
        .iter()
        .map(|n| pkg(n))
        .collect();
    let refs: Vec<(&str, &str)> = pkgs.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let sb = Sandbox::new(
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"herdr-plugin\"]\n",
        &refs,
        list,
    );
    let (out, err, _) = sb.run(&["plan", "-v"]);
    let text = format!("{out}{err}");
    assert!(
        text.contains("herdr plugin install o/absent --ref 5e9c1ec --yes"),
        "{text}"
    );
    assert!(
        text.contains("herdr plugin install o/behind --ref 5e9c1ec --yes"),
        "{text}"
    );
    assert!(!text.contains("o/at-rev"), "{text}");
}
