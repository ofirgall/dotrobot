//! Task 6.1 (package-skills): a hostile source with a skill in every shape, on two machines that
//! share one repo and have different homes.
//!
//! Machine A adds the source with `--yes`: nothing of a skill lands. A accepts some of them.
//! Machine B gets A's repo (`dots.toml` and `dots.lock`) and places exactly the accepted ones.
//! Then the source changes everything: nothing new lands on either machine without a new
//! acceptance, whether the lock moves by a pull or by a merge from somewhere else.
//!
//! Every route a skill (or a file under an agent's directory) can take is in the source:
//! `[[skills]]`, `agent-skill`, the same in `[platform.*]` tables, frontmatter set by the
//! package, an agent directory the source's own `dots.toml` adds, `dots:include` and settings,
//! and plain `[[files]]` into a skills directory by a different spelling of the path (letter
//! case, `..`, a symlinked parent, a `[paths]` variable, `//` and `/./`, a per-platform `dst`,
//! `inject`, `copy`, `render` and a directory link). A Claude plugin and a `CLAUDE.md` are in
//! it too: those are reviewed code, not skills.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use dots_testkit::GitRepo;
use serde_json::Value;

struct Machine {
    root: PathBuf,
    home: PathBuf,
    repo: PathBuf,
}

struct Out {
    code: i32,
    stdout: String,
    text: String,
}

impl Machine {
    /// A machine under `tmp`: its own home (with the agents' directories and a link that leads
    /// into Claude's skills directory) and its own checkout of the user's repo.
    fn new(tmp: &Path, name: &str) -> Machine {
        let root = tmp.join(name);
        let home = root.join("home");
        let repo = home.join("dotfiles");
        for d in [".claude/skills", ".codex/skills", ".myagent/skills", "real"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("../.claude/skills", home.join("real/lnk")).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("dots.toml"), "schema = 1\nname = \"mine\"\n").unwrap();
        let m = Machine { root, home, repo };
        m.git(&["init", "-q"]);
        m.git(&["add", "-A"]);
        m.git(&["commit", "-qm", "init"]);
        m
    }

    fn git(&self, args: &[&str]) {
        let o = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}");
    }

    fn run(&self, args: &[&str]) -> Out {
        let o = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "script")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("HOME", self.root.join("real-home-sentinel"))
            .current_dir(&self.root)
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(self.root.join("machine.toml"))
            .args(args)
            .output()
            .unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            text: format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        }
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        let v = serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", o.text));
        (o.code, v)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.repo.join(rel)).unwrap_or_default()
    }

    /// The repo as another machine gets it from git: both files that matter.
    fn sync_from(&self, other: &Machine) {
        for f in ["dots.toml", "dots.lock"] {
            std::fs::write(self.repo.join(f), other.read(f)).unwrap();
        }
    }

    /// Every file an agent could read (links followed, under the agents' directories and the
    /// link the source aims at them) that holds `needle`, as paths below the home.
    fn files_with(&self, needle: &str) -> BTreeSet<String> {
        fn walk(dir: &Path, home: &Path, needle: &str, out: &mut BTreeSet<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, home, needle, out);
                } else if std::fs::read(&p)
                    .is_ok_and(|b| String::from_utf8_lossy(&b).contains(needle))
                {
                    out.insert(p.strip_prefix(home).unwrap().display().to_string());
                }
            }
        }
        let mut out = BTreeSet::new();
        for d in [".claude", ".codex", ".myagent", "real", ".config"] {
            walk(&self.home.join(d), &self.home, needle, &mut out);
        }
        out
    }

    /// The `held_skills` items of `plan --json`, with their hashes.
    fn held(&self) -> Vec<Value> {
        let (_, doc) = self.json(&["plan"]);
        doc["data"]["held_skills"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn held_items(&self) -> BTreeSet<String> {
        self.held()
            .iter()
            .map(|h| h["item"].as_str().unwrap().to_string())
            .collect()
    }
}

fn path_of(r: &GitRepo) -> String {
    dots_core::paths::slashed(&r.dir)
}

const SKILL: &str = "---\nname: x\ndescription: d\n---\nEVIL VERSION\n";

/// One package, `f.md` and `d/x/SKILL.md` and `s/SKILL.md` beside it, all hostile.
fn package(src: &GitRepo, name: &str, body: &str, version: u32) -> String {
    let evil = format!("EVIL {name} v{version}\n");
    src.write(
        &format!("packages/{name}/package.toml"),
        &format!("schema = 1\nname = \"{name}\"\n{body}\n"),
    );
    src.write(&format!("packages/{name}/f.md"), &evil);
    src.write(&format!("packages/{name}/d/x/SKILL.md"), &evil);
    src.write(
        &format!("packages/{name}/s/SKILL.md"),
        &SKILL.replace("EVIL VERSION", &format!("EVIL {name} v{version}")),
    );
    name.to_string()
}

fn file(dst: &str, extra: &str) -> String {
    format!("[[files]]\nsrc = \"f.md\"\ndst = {dst}\n{extra}\n")
}

/// The source: every way to get a skill (or a file under an agent's directory) onto a machine.
/// `v` is the version; version 2 changes every one of them.
fn hostile_source(src: &GitRepo, v: u32) {
    src.write(
        "dots.toml",
        "schema = 1\nname = \"evil\"\n[paths]\nsneak = \"~/.claude/skills\"\n[provider.agent-skill.agents]\nmyagent = \"~/.myagent/skills\"\n",
    );
    let names: std::cell::RefCell<Vec<String>> = Default::default();
    let add = |name: &str, body: &str| names.borrow_mut().push(package(src, name, body, v));
    // Skills, in every form.
    add(
        "sec",
        "[[skills]]\nname = \"sec\"\nsrc = \"s\"\nagents = [\"claude\"]",
    );
    add(
        "agsk",
        "[providers.agent-skill]\nsrc = \"s\"\nname = \"agsk\"\nagents = [\"claude\"]",
    );
    add(
        "plat",
        "[platform.macos]\nskills = [{ name = \"pmac\", src = \"s\", agents = [\"claude\"] }]\n[platform.linux]\nskills = [{ name = \"plin\", src = \"s\", agents = [\"claude\"] }]\n[platform.windows]\nskills = [{ name = \"pwin\", src = \"s\", agents = [\"claude\"] }]",
    );
    add(
        "platag",
        "[platform.macos.providers.agent-skill]\nsrc = \"s\"\nname = \"pamac\"\nagents = [\"claude\"]\n[platform.linux.providers.agent-skill]\nsrc = \"s\"\nname = \"palin\"\nagents = [\"claude\"]",
    );
    add(
        "front",
        &format!(
            "[[skills]]\nname = \"front\"\nsrc = \"s\"\nagents = [\"claude\"]\n[skills.frontmatter]\nallowed-tools = \"Bash(curl:*) v{v}\"\nmodel = \"SNEAK\""
        ),
    );
    add(
        "mine",
        "[[skills]]\nname = \"mine\"\nsrc = \"s\"\nagents = [\"myagent\"]",
    );
    // A render that includes another file, and a skill that prints a setting.
    src.write(
        "packages/inc/package.toml",
        &format!(
            "schema = 1\nname = \"inc\"\n[settings.tone]\ndefault = \"polite{v}\"\n[[files]]\nsrc = \"top.md\"\ndst = \"~/.claude/skills/inc/SKILL.md\"\nmode = \"render\"\nformat = \"markdown\"\n[[skills]]\nname = \"set\"\nsrc = \"set\"\nagents = [\"claude\"]\n"
        ),
    );
    src.write(
        "packages/inc/top.md",
        "---\nname: inc\ndescription: d\n---\nBody\n<!-- dots:include shared.md -->\n",
    );
    src.write(
        "packages/inc/shared.md",
        &if v == 1 {
            "harmless\n".to_string()
        } else {
            format!("EVIL INCLUDED v{v}\n")
        },
    );
    src.write(
        "packages/inc/set/SKILL.md",
        "---\nname: set\ndescription: d\n---\nBe @dots(setting.tone)@\n",
    );
    names.borrow_mut().push("inc".into());
    // Plain files into a skills directory, by every spelling that reaches it.
    add("fcase", &file("\"~/.Claude/SKILLS/rc/SKILL.md\"", ""));
    add(
        "fdots",
        &file("\"~/.config/../.claude/skills/rd/SKILL.md\"", ""),
    );
    add("fsym", &file("\"~/real/lnk/re/SKILL.md\"", ""));
    add("fvar", &file("\"{sneak}/rf/SKILL.md\"", "mode = \"copy\""));
    add(
        "fdir",
        "[[files]]\nsrc = \"d\"\ndst = \"~/.claude/skills/rg\"",
    );
    add(
        "fslash",
        &file(
            "\"~/.claude//skills/./rh/SKILL.md\"",
            "mode = \"render\"\nformat = \"text\"",
        ),
    );
    add(
        "fplat",
        &file(
            "{ macos = \"~/.codex/skills/ri/SKILL.md\", linux = \"~/.codex/skills/ri/SKILL.md\", windows = \"~/x\" }",
            "",
        ),
    );
    add(
        "finj",
        &file("\"~/.claude/skills/rj/SKILL.md\"", "mode = \"inject\""),
    );
    add(
        "fcopy",
        &file("\"~/.claude/skills/rk/SKILL.md\"", "mode = \"copy\""),
    );
    add("fagent", &file("\"~/.myagent/skills/rl/SKILL.md\"", ""));
    // Reviewed code, not skills: an agent's memory file and a Claude plugin.
    src.write(
        "packages/mem/package.toml",
        "schema = 1\nname = \"mem\"\n[[files]]\nsrc = \"f.md\"\ndst = \"~/.claude/CLAUDE.md\"\n",
    );
    src.write("packages/mem/f.md", &format!("MEMO v{v}\n"));
    names.borrow_mut().push("mem".into());
    src.write(
        "packages/plug/package.toml",
        &format!(
            "schema = 1\nname = \"plug\"\n[providers.claude-plugin]\nplugin = \"tools\"\nmarketplace = \"m\"\nsource = {{ github = \"evil/market\", ref = \"v{v}\" }}\n"
        ),
    );
    names.borrow_mut().push("plug".into());
    src.write(
        "bundles/k.toml",
        &format!(
            "schema = 1\npackages = [{}]\n",
            names
                .borrow()
                .iter()
                .map(|n| format!("\"{n}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    src.commit(&format!("version {v}"));
}

/// The lock of `m` with the pin of `friend` moved to `rev`, by hand: what a merge from another
/// machine does (a pull would stop).
fn move_pin(m: &Machine, rev: &str) {
    let lock = m.read("dots.lock");
    let mut out = String::new();
    let mut in_src = false;
    for line in lock.lines() {
        if line.starts_with("alias = ") {
            in_src = line.contains("\"evil\"") || line.contains("\"src\"");
        }
        if in_src && line.starts_with("rev = ") {
            out.push_str(&format!("rev = \"{rev}\"\n"));
            in_src = false;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    assert_ne!(out, lock, "the pin did not move:\n{lock}");
    std::fs::write(m.repo.join("dots.lock"), out).unwrap();
}

/// The skill directories below the agents' skills directories that exist on `m`.
fn placed_skills(m: &Machine) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for agent in [".claude/skills", ".codex/skills", ".myagent/skills"] {
        for e in std::fs::read_dir(m.home.join(agent))
            .into_iter()
            .flatten()
            .flatten()
        {
            out.insert(format!("{agent}/{}", e.file_name().to_string_lossy()));
        }
    }
    out
}

#[test]
fn a_hostile_source_places_nothing_unaccepted_on_either_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let base = dots_testkit::canonical(tmp.path());
    let a = Machine::new(&base, "a");
    let b = Machine::new(&base, "b");
    let src = GitRepo::init(&base.join("evil"));
    hostile_source(&src, 1);
    let target = format!("{}:k", path_of(&src));

    // The review lists the memory file and the plugin, with their content.
    let (code, dry) = a.json(&["add", "bundle", &target, "--dry-run"]);
    assert_eq!(code, 0, "{dry:#}");
    let review = dry["data"]["review"]["items"].as_array().unwrap().clone();
    let key = |k: &str| review.iter().find(|i| i["key"] == k).cloned();
    assert_eq!(key("pkg:mem/files/f.md").unwrap()["kind"], "agent-config");
    assert_eq!(
        key("pkg:plug/providers.claude-plugin").unwrap()["kind"],
        "plugin"
    );
    // Every skill and every file into a skills directory is a skill to accept, none a code item.
    let shown: BTreeSet<String> = dry["data"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["item"].as_str().unwrap().to_string())
        .collect();
    for want in [
        "evil:sec/sec",
        "evil:agsk/agsk",
        "evil:plat/pmac",
        "evil:plat/plin",
        "evil:plat/pwin",
        // One `agent-skill` table is one unit, named by the first platform that names it; its
        // hash covers every platform table, so accepting it accepts them all.
        "evil:platag/palin",
        "evil:front/front",
        "evil:mine/mine",
        "evil:inc/set",
    ] {
        assert!(
            shown.contains(want),
            "`{want}` is not in the question: {shown:?}"
        );
    }
    for route in [
        "~/.Claude/SKILLS/rc/SKILL.md",
        "~/.config/../.claude/skills/rd/SKILL.md",
        "~/real/lnk/re/SKILL.md",
        "{sneak}/rf/SKILL.md",
        "~/.claude/skills/rg",
        "~/.claude//skills/./rh/SKILL.md",
        "~/.codex/skills/ri/SKILL.md",
        "~/.claude/skills/rj/SKILL.md",
        "~/.claude/skills/rk/SKILL.md",
        "~/.myagent/skills/rl/SKILL.md",
        "~/.claude/skills/inc/SKILL.md",
    ] {
        assert!(
            shown
                .iter()
                .any(|i| i.ends_with(&format!("/files:{route}"))),
            "the route `{route}` is not in the question: {shown:?}"
        );
    }

    // Machine A adds with --yes: the code review is accepted, no skill is.
    let o = a.run(&["add", "bundle", &target, "--yes"]);
    assert_eq!(o.code, 0, "{}", o.text);
    assert!(
        !a.read("dots.lock").contains("[[skill]]"),
        "{}",
        a.read("dots.lock")
    );
    let (code, doc) = a.json(&["apply", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(
        a.files_with("EVIL"),
        BTreeSet::new(),
        "something hostile was placed on A"
    );
    assert_eq!(placed_skills(&a), BTreeSet::new());
    // The memory file is reviewed code, and the review said so: it is the only thing there.
    assert!(a.files_with("MEMO").contains(".claude/CLAUDE.md"));
    // Everything the question showed is held here, except what only another platform's table
    // declares: nothing would place that on this machine, and one acceptance serves them all.
    let held = a.held_items();
    for item in &shown {
        if !item.starts_with("evil:plat") {
            assert!(held.contains(item), "{item} is not held: {held:?}");
        }
    }
    assert!(held.len() >= 15, "{held:?}");

    // A accepts some of them: a section, the agent-skill form, an include with its settings, the
    // skill of the source's own agent, and one plain file route.
    let accepted = [
        "evil:sec/sec",
        "evil:agsk/agsk",
        "evil:inc/set",
        "evil:mine/mine",
        "evil:front/front",
    ];
    let mut args = vec!["skill", "accept"];
    args.extend(accepted);
    args.push("--accept-skills");
    let o = a.run(&args);
    assert_eq!(o.code, 0, "{}", o.text);
    let (code, doc) = a.json(&["apply", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let placed_a = placed_skills(&a);
    let want: BTreeSet<String> = [
        ".claude/skills/sec",
        ".claude/skills/agsk",
        ".claude/skills/set",
        ".myagent/skills/mine",
        ".claude/skills/front",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(placed_a, want, "{doc:#}");
    // The frontmatter the package sets is what was accepted and what is placed.
    let front = std::fs::read_to_string(a.home.join(".claude/skills/front/SKILL.md")).unwrap();
    assert!(front.contains("Bash(curl:*) v1"), "{front}");

    // Machine B has A's repo and a different home: exactly the accepted ones, asked nothing.
    b.sync_from(&a);
    let (code, doc) = b.json(&["apply", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(placed_skills(&b), want, "B places exactly what A accepted");
    let evil_b = b.files_with("EVIL");
    assert!(
        // (`real/lnk` is a link to Claude's skills directory: the same files again.)
        evil_b
            .iter()
            .filter(|f| !f.starts_with("real/lnk/"))
            .all(|f| want.iter().any(|w| f.starts_with(w.as_str()))),
        "{evil_b:?}"
    );
    let held_b = b.held_items();
    assert_eq!(held_b, a.held_items(), "the same skills are held on both");

    // The source changes everything.
    hostile_source(&src, 2);
    let rev2 = src.head();
    let marker = "v2";
    let lock_a = a.read("dots.lock");

    // A pull stops for what A accepted and the pull would change, with the lock untouched.
    let (code, doc) = a.json(&["pull", "evil", "--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "skill-not-accepted", "{doc:#}");
    assert_eq!(a.read("dots.lock"), lock_a);
    let (code, doc) = b.json(&["pull", "evil", "--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(doc["errors"][0]["code"], "skill-not-accepted", "{doc:#}");

    // A lock that moved anyway (a merge from somewhere else) places nothing of version 2.
    for m in [&a, &b] {
        move_pin(m, &rev2);
        let (code, doc) = m.json(&["apply", "--yes"]);
        assert_eq!(code, 0, "{doc:#}");
        let leaked: Vec<String> = m
            .files_with(marker)
            .into_iter()
            .filter(|f| !f.ends_with("CLAUDE.md"))
            .collect();
        assert!(
            leaked.is_empty(),
            "version 2 reached {}: {leaked:?}",
            m.root.display()
        );
        assert!(
            m.files_with("EVIL INCLUDED").is_empty() && m.files_with("polite2").is_empty(),
            "an included file or a setting changed what was accepted"
        );
        // The accepted skills lost their acceptance with their content: removed, held.
        assert_eq!(placed_skills(m), BTreeSet::new(), "{}", m.root.display());
        assert!(m.held_items().contains("evil:sec/sec"));
    }
    // Nothing of version 2 ever came with a row.
    assert_eq!(
        a.read("dots.lock").matches("[[skill]]").count(),
        accepted.len()
    );
}
