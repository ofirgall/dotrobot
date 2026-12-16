//! Task 8.3: the frozen compatibility baseline (see `docs/compatibility.md`).
//!
//! Three things are public contract and are snapshotted under `tests/compat/`:
//! - every `--json` report shape (`json-output.json`, `json-output-actual.json`),
//! - the exit codes (`exit-codes.json`),
//! - the on-disk formats that carry a `schema` number (`file-formats.json`, and the real-run
//!   `file-formats-actual.json`).
//!
//! Each snapshot document records the schema version it belongs to. The test rebuilds every
//! shape from the real code and compares:
//! - same version, something removed or retyped: failure, bump the version;
//! - same version, only additions: failure until the snapshot records them (additive changes
//!   need no bump), except for shapes taken from real runs, where additions are tolerated;
//! - different version: failure until the snapshot is regenerated.
//!
//! `DOTS_UPDATE_COMPAT=1 cargo test -p dots-cli --test compat` rewrites the snapshots. It
//! refuses to record a breaking change under an unchanged version.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

const UPDATE_ENV: &str = "DOTS_UPDATE_COMPAT";

/// `journal.jsonl` lines carry no `schema` field (a known gap, see docs/compatibility.md), so
/// their version lives here. Bump it together with a breaking change of the line shape.
const JOURNAL_FORMAT_VERSION: u32 = 1;

// ---------------------------------------------------------------- shapes

/// What is known about one path in a document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Entry {
    types: BTreeSet<String>,
    required: bool,
    /// Allowed values (enums, consts, exit-code numbers).
    values: BTreeSet<String>,
}

type Shape = BTreeMap<String, Entry>;

/// One frozen document: the version it belongs to and its shape.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Doc {
    version: u32,
    shape: Shape,
}

fn entry_json(e: &Entry) -> Value {
    let mut m = Map::new();
    m.insert(
        "types".into(),
        Value::String(e.types.iter().cloned().collect::<Vec<_>>().join("|")),
    );
    if e.required {
        m.insert("required".into(), Value::Bool(true));
    }
    if !e.values.is_empty() {
        m.insert("values".into(), json!(e.values));
    }
    Value::Object(m)
}

fn entry_from_json(v: &Value) -> Entry {
    Entry {
        types: v["types"]
            .as_str()
            .unwrap_or("")
            .split('|')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        required: v["required"].as_bool().unwrap_or(false),
        values: v["values"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| x.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// One line per path, so snapshot diffs read like the shape changes they are.
fn docs_to_json(docs: &BTreeMap<String, Doc>) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap();
    let mut out = String::from("{\n");
    let last = docs.len().saturating_sub(1);
    for (i, (name, d)) in docs.iter().enumerate() {
        out.push_str(&format!(
            "  {}: {{\n    \"version\": {},\n    \"shape\": {{\n",
            q(name),
            d.version
        ));
        let lines: Vec<String> = d
            .shape
            .iter()
            .map(|(k, e)| {
                format!(
                    "      {}: {}",
                    q(k),
                    serde_json::to_string(&entry_json(e)).unwrap()
                )
            })
            .collect();
        out.push_str(&lines.join(",\n"));
        out.push_str(if i == last {
            "\n    }\n  }\n"
        } else {
            "\n    }\n  },\n"
        });
    }
    out.push_str("}\n");
    out
}

fn docs_from_json(text: &str) -> BTreeMap<String, Doc> {
    let v: Value = serde_json::from_str(text).expect("snapshot is JSON");
    v.as_object()
        .expect("snapshot is an object")
        .iter()
        .map(|(name, d)| {
            let shape = d["shape"]
                .as_object()
                .expect("shape object")
                .iter()
                .map(|(k, e)| (k.clone(), entry_from_json(e)))
                .collect();
            (
                name.clone(),
                Doc {
                    version: d["version"].as_u64().expect("version") as u32,
                    shape,
                },
            )
        })
        .collect()
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The union of several instances of one path (array elements). A path is required only if it
/// is in every instance and required in each.
fn merge_instances(shapes: Vec<Shape>) -> Shape {
    let n = shapes.len();
    let mut out: Shape = BTreeMap::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for s in shapes {
        for (p, e) in s {
            *seen.entry(p.clone()).or_default() += 1;
            let o = out.entry(p).or_insert_with(|| Entry {
                required: true,
                ..Default::default()
            });
            o.types.extend(e.types);
            o.values.extend(e.values);
            o.required &= e.required;
        }
    }
    for (p, c) in seen {
        if c < n {
            out.get_mut(&p).unwrap().required = false;
        }
    }
    out
}

/// The shape of a sample document: every key present is `required`. Array elements are
/// merged under `<path>[]`.
fn shape_of_value(v: &Value) -> Shape {
    shape_of_value_in(v, &[])
}

/// Like [`shape_of_value`], and the objects at the dotted paths in `maps` are maps with
/// arbitrary keys (destinations, package names): their values are merged under `<path>.*`.
fn shape_of_value_in(v: &Value, maps: &[&str]) -> Shape {
    fn fold(into: &mut Shape, merged: Shape) {
        for (p, e) in merged {
            let o = into.entry(p).or_default();
            o.types.extend(e.types);
            o.values.extend(e.values);
            o.required = e.required;
        }
    }
    fn walk(v: &Value, path: &str, maps: &[&str], out: &mut Shape) {
        let e = out.entry(path.to_string()).or_default();
        e.types.insert(json_kind(v).to_string());
        e.required = true;
        match v {
            Value::Object(m) if maps.contains(&path) => {
                let all: Vec<Shape> = m
                    .values()
                    .map(|x| {
                        let mut s = Shape::new();
                        walk(x, &join(path, "*"), maps, &mut s);
                        s
                    })
                    .collect();
                let mut merged = merge_instances(all);
                // A map may be empty: its values are not always present.
                if let Some(e) = merged.get_mut(&join(path, "*")) {
                    e.required = false;
                }
                fold(out, merged);
            }
            Value::Object(m) => {
                for (k, x) in m {
                    walk(x, &join(path, k), maps, out);
                }
            }
            Value::Array(a) => {
                let elems: Vec<Shape> = a
                    .iter()
                    .map(|x| {
                        let mut s = Shape::new();
                        walk(x, &format!("{path}[]"), maps, &mut s);
                        s
                    })
                    .collect();
                fold(out, merge_instances(elems));
            }
            _ => {}
        }
    }
    let mut out = Shape::new();
    walk(v, "", maps, &mut out);
    out
}

/// The shape of a key table from `dots_model::compat_key_tables()`.
fn shape_of_key_table(v: &Value) -> Shape {
    fn walk(v: &Value, path: &str, out: &mut Shape) {
        let e = out.entry(path.to_string()).or_default();
        match v {
            Value::String(s) => {
                e.types.insert(s.clone());
            }
            Value::Array(a) => {
                e.types.insert("list".into());
                walk(&a[0], &format!("{path}[]"), out);
            }
            Value::Object(m) => {
                let is_enum = m.len() == 1
                    && m.get("enum").is_some_and(|x| {
                        x.as_array().is_some_and(|a| a.iter().all(Value::is_string))
                    });
                if is_enum {
                    e.types.insert("enum".into());
                    e.values.extend(
                        m["enum"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|x| x.as_str().unwrap().to_string()),
                    );
                } else {
                    e.types.insert("table".into());
                    for (k, x) in m {
                        walk(x, &join(path, k), out);
                    }
                }
            }
            _ => unreachable!("key tables hold strings, arrays and objects"),
        }
    }
    let mut out = Shape::new();
    walk(v, "", &mut out);
    out
}

/// The shape of a JSON Schema document (the subset `dots_core::commands` uses): `properties`,
/// `required`, `items`, `additionalProperties` (path segment `*`), `type`, `enum`, `const`, and
/// the combinators, whose branches are merged into the same path.
fn shape_of_json_schema(schema: &Value) -> Shape {
    fn text(c: &Value) -> String {
        c.as_str().map_or_else(|| c.to_string(), str::to_string)
    }
    fn walk(s: &Value, path: &str, required: bool, out: &mut Shape) {
        let Some(obj) = s.as_object() else { return };
        let e = out.entry(path.to_string()).or_default();
        e.required |= required;
        match obj.get("type") {
            Some(Value::String(t)) => {
                e.types.insert(t.clone());
            }
            Some(Value::Array(ts)) => {
                e.types
                    .extend(ts.iter().filter_map(|t| t.as_str().map(str::to_string)));
            }
            _ => {}
        }
        if let Some(c) = obj.get("const") {
            e.types.insert(json_kind(c).to_string());
            e.values.insert(text(c));
        }
        if let Some(Value::Array(vs)) = obj.get("enum") {
            e.types.insert("enum".into());
            e.values.extend(vs.iter().map(text));
        }
        if let Some(Value::Object(props)) = obj.get("properties") {
            e.types.insert("object".into());
            let req: BTreeSet<&str> = obj
                .get("required")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            for (k, sub) in props {
                walk(sub, &join(path, k), req.contains(k.as_str()), out);
            }
        }
        if let Some(ap @ Value::Object(_)) = obj.get("additionalProperties") {
            out.entry(path.to_string())
                .or_default()
                .types
                .insert("object".into());
            walk(ap, &join(path, "*"), false, out);
        }
        if let Some(items) = obj.get("items") {
            out.entry(path.to_string())
                .or_default()
                .types
                .insert("array".into());
            walk(items, &format!("{path}[]"), false, out);
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            if let Some(Value::Array(branches)) = obj.get(key) {
                for b in branches {
                    walk(b, path, false, out);
                }
            }
        }
        for key in ["if", "then", "else"] {
            if let Some(b) = obj.get(key) {
                walk(b, path, false, out);
            }
        }
    }
    let mut out = Shape::new();
    walk(schema, "", true, &mut out);
    out
}

// ---------------------------------------------------------------- comparison

#[derive(Default)]
struct Diff {
    breaking: Vec<String>,
    additive: Vec<String>,
}

/// `lenient_null`: a `null` in a sample says nothing about the type of the field (an unset
/// optional), so `null` is ignored in types. Used for shapes taken from real runs.
fn compare(old: &Shape, new: &Shape, lenient_null: bool) -> Diff {
    let mut d = Diff::default();
    for (p, o) in old {
        let at = if p.is_empty() { "<root>" } else { p.as_str() };
        let Some(n) = new.get(p) else {
            d.breaking.push(format!("{at}: removed"));
            continue;
        };
        let strip = |t: &BTreeSet<String>| -> BTreeSet<String> {
            t.iter()
                .filter(|x| !(lenient_null && *x == "null"))
                .cloned()
                .collect()
        };
        let (ot, nt) = (strip(&o.types), strip(&n.types));
        if ot != nt && !(lenient_null && (ot.is_empty() || nt.is_empty())) {
            d.breaking
                .push(format!("{at}: type {:?} became {:?}", o.types, n.types));
        }
        if o.required && !n.required {
            d.breaking.push(format!("{at}: no longer always present"));
        } else if !o.required && n.required {
            d.additive.push(format!("{at}: now always present"));
        }
        for v in o.values.difference(&n.values) {
            d.breaking.push(format!("{at}: value `{v}` removed"));
        }
        for v in n.values.difference(&o.values) {
            d.additive.push(format!("{at}: value `{v}` added"));
        }
    }
    for p in new.keys().filter(|p| !old.contains_key(*p)) {
        d.additive.push(format!("{p}: added"));
    }
    d
}

fn snapshot_path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/compat")
        .join(file)
}

fn updating() -> bool {
    std::env::var(UPDATE_ENV).is_ok_and(|v| v == "1")
}

/// Compare `current` with the snapshot `file`. With `tolerate_additive`, additions to a
/// document of the same version are accepted without recording them (shapes from real runs
/// may legitimately differ a little per machine).
fn check(file: &str, current: BTreeMap<String, Doc>, tolerate_additive: bool) {
    let path = snapshot_path(file);
    let old = std::fs::read_to_string(&path)
        .map(|t| docs_from_json(&t))
        .unwrap_or_default();
    let mut problems: Vec<String> = Vec::new();
    let mut write = false;

    for (name, cur) in &current {
        let Some(snap) = old.get(name) else {
            problems.push(format!(
                "`{name}` is new (version {}); record it with {UPDATE_ENV}=1",
                cur.version
            ));
            write = true;
            continue;
        };
        if snap.version != cur.version {
            problems.push(format!(
                "`{name}`: the snapshot is for version {} but the code is at version {}. \
                 Regenerate the baseline with {UPDATE_ENV}=1 and describe the break in docs/compatibility.md",
                snap.version, cur.version
            ));
            write = true;
            continue;
        }
        let d = compare(&snap.shape, &cur.shape, tolerate_additive);
        if !d.breaking.is_empty() {
            let msg = format!(
                "`{name}` changed incompatibly without a version bump (version {}):\n    {}\n  \
                 Bump the schema version of `{name}` and update the snapshot with {UPDATE_ENV}=1, \
                 or make the change additive.",
                cur.version,
                d.breaking.join("\n    ")
            );
            assert!(
                !updating(),
                "refusing to record a breaking change under an unchanged version: {msg}"
            );
            problems.push(msg);
        } else if !d.additive.is_empty() && !tolerate_additive {
            problems.push(format!(
                "`{name}` has additive changes (no version bump needed); record them with {UPDATE_ENV}=1:\n    {}",
                d.additive.join("\n    ")
            ));
            write = true;
        }
    }
    for (name, snap) in &old {
        if !current.contains_key(name) {
            problems.push(format!(
                "`{name}` (version {}) is gone. Removing a frozen document is breaking: \
                 bump a version or restore it",
                snap.version
            ));
        }
    }

    if updating() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if write || !path.exists() {
            let mut merged = current.clone();
            if tolerate_additive {
                for (n, s) in &old {
                    if current.get(n).is_some_and(|c| c.version == s.version) {
                        merged.insert(n.clone(), s.clone());
                    }
                }
            }
            std::fs::write(&path, docs_to_json(&merged)).unwrap();
        }
        return;
    }
    assert!(
        problems.is_empty(),
        "compatibility baseline {file} violated:\n  {}\nSee docs/compatibility.md.",
        problems.join("\n  ")
    );
}

// ---------------------------------------------------------------- exit codes

/// Exhaustive on purpose: a new `ExitCode` variant stops compiling here until it is named,
/// and then the table shows it as an addition.
fn exit_name(c: dots_core::ExitCode) -> &'static str {
    use dots_core::ExitCode::*;
    match c {
        Success => "Success",
        Error => "Error",
        Drift => "Drift",
        PlanNonEmpty => "PlanNonEmpty",
        Usage => "Usage",
        LockBusy => "LockBusy",
        Interrupted => "Interrupted",
    }
}

fn all_exit_codes() -> Vec<dots_core::ExitCode> {
    use dots_core::ExitCode::*;
    vec![
        Success,
        Error,
        Drift,
        PlanNonEmpty,
        Usage,
        LockBusy,
        Interrupted,
    ]
}

#[test]
fn exit_codes_are_frozen() {
    let codes = all_exit_codes();
    let names: BTreeSet<&str> = codes.iter().map(|c| exit_name(*c)).collect();
    assert_eq!(names.len(), codes.len(), "duplicate variant");
    let numbers: BTreeSet<i32> = codes.iter().map(|c| c.code()).collect();
    assert_eq!(numbers.len(), codes.len(), "two exit codes share a number");
    let shape: Shape = codes
        .iter()
        .map(|c| {
            (
                exit_name(*c).to_string(),
                Entry {
                    types: ["exit-code".to_string()].into(),
                    required: true,
                    values: [c.code().to_string()].into(),
                },
            )
        })
        .collect();
    check(
        "exit-codes.json",
        [(
            "exit-codes".to_string(),
            Doc {
                version: dots_core::exit::EXIT_CODES_VERSION,
                shape,
            },
        )]
        .into(),
        false,
    );
}

// ---------------------------------------------------------------- JSON report schemas

fn schema_version(schema: &Value) -> u32 {
    let id = schema["properties"]["schema"]["const"]
        .as_str()
        .expect("schema const");
    id.rsplit('@').next().unwrap().parse().expect("@<n>")
}

#[test]
fn json_report_schemas_are_frozen() {
    let mut docs = BTreeMap::new();
    for c in dots_core::commands::schema_commands() {
        let schema = dots_core::commands::schema_for(c);
        docs.insert(
            format!("dots/{c}"),
            Doc {
                version: schema_version(&schema),
                shape: shape_of_json_schema(&schema),
            },
        );
    }
    check("json-output.json", docs, false);
}

// ---------------------------------------------------------------- on-disk formats

fn lock_sample() -> Value {
    use dots_lock::{ContentRow, Lock, PkgRow, SkillRow, UpstreamRow};
    let lock = Lock {
        pkgs: vec![PkgRow {
            name: "ripgrep".into(),
            platform: "macos".into(),
            provider: "brew".into(),
            version: Some("14.1.0".into()),
            rev: Some("abc123".into()),
            git_ref: Some("git:main".into()),
            source: Some("src".into()),
            locked_at: "2026-01-01T00:00:00Z".into(),
            by_rev: Some("def456".into()),
            extra: Default::default(),
        }],
        upstream: vec![UpstreamRow {
            alias: "base".into(),
            rev: "abc123".into(),
            extra: Default::default(),
        }],
        content: vec![ContentRow {
            item: "pkg:ripgrep".into(),
            rev: Some("abc123".into()),
            tree: Some("tree".into()),
            url: Some("https://example.com/x".into()),
            sha256: Some("00".into()),
            extra: Default::default(),
        }],
        skills: vec![SkillRow::new("base:app/review", "00", "abc123")],
    };
    let text = lock.render();
    assert!(
        dots_lock::Lock::parse(&text).is_ok(),
        "the sample must round-trip"
    );
    toml_edit::de::from_str::<Value>(&text).expect("the lock is TOML")
}

fn state_sample() -> Value {
    use dots_engine::{
        ManualRecord, ManualStatus, OwnedFile, OwnedPackage, OwnedShim, RootRec, STATE_SCHEMA,
        State, Todo,
    };
    let ts = "2026-01-01T00:00:00Z";
    let state = State {
        schema: STATE_SCHEMA,
        packages: [(
            "ripgrep".to_string(),
            OwnedPackage {
                provider: "brew".into(),
                name: "ripgrep".into(),
                version: Some("14.1.0".into()),
                run: "r-1".into(),
                ts: ts.into(),
                root: Some("main".into()),
            },
        )]
        .into(),
        files: [(
            "/home/u/.zshrc".to_string(),
            OwnedFile {
                package: "zsh".into(),
                kind: "link".into(),
                run: "r-1".into(),
                ts: ts.into(),
            },
        )]
        .into(),
        todos: vec![Todo {
            package: "zsh".into(),
            reason: "needs login".into(),
            run: "r-1".into(),
        }],
        hooks_failed: ["zsh:post_install".to_string()].into(),
        hooks_pending: ["zsh:post_install".to_string()].into(),
        manual: [(
            "zsh/login".to_string(),
            ManualRecord {
                id: "zsh/login".into(),
                revision: 1,
                status: ManualStatus::Done,
                at: ts.into(),
                repo_rev: Some("abc".into()),
                note: Some("n".into()),
            },
        )]
        .into(),
        shims: [(
            "/home/u/.local/bin/fd".to_string(),
            OwnedShim {
                package: "fd".into(),
                target: "/opt/fd".into(),
                run: "r-1".into(),
                ts: ts.into(),
            },
        )]
        .into(),
        roots: [(
            "main".to_string(),
            RootRec {
                path: "/home/u/dotfiles".into(),
                name: "main".into(),
                branch: Some("main".into()),
                last_used: Some(ts.into()),
            },
        )]
        .into(),
        previous_root: Some("main".into()),
    };
    serde_json::to_value(&state).unwrap()
}

fn files_ledger_sample() -> Value {
    use dots_files::Mode;
    use dots_files::{LEDGER_SCHEMA, Ledger, Record};
    let record = Record {
        dst: "/home/u/.zshrc".into(),
        package: "zsh".into(),
        mode: Mode::Link,
        root_id: "main".into(),
        run_id: "r-1".into(),
        sha256: Some("00".into()),
        link_target: Some("/repo/zsh/zshrc".into()),
        gen_path: Some("/state/gen/zshrc".into()),
        created_parents: vec!["/home/u/.config".into()],
        created: true,
        marker: Some("m".into()),
        comment: Some("#".into()),
        link_kind: dots_files::LinkKind::Hardlink,
        enforce: Some(true),
        poke: false,
    };
    let ledger = Ledger {
        schema: LEDGER_SCHEMA,
        owned: [("/home/u/.zshrc".to_string(), record)].into(),
    };
    serde_json::to_value(&ledger).unwrap()
}

fn settings_ledger_sample() -> Value {
    use dots_settings::{Change, LEDGER_SCHEMA, Ledger, Orig, Owned, Setting};
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::load(dir.path());
    assert_eq!(ledger.schema, LEDGER_SCHEMA);
    let settings = [
        (
            "defaults",
            Setting::Defaults {
                domain: "com.apple.dock".into(),
                key: "autohide".into(),
                value: json!(true),
                root: true,
                restart: vec!["Dock".into()],
                requires: vec!["x".into()],
            },
        ),
        (
            "registry",
            Setting::Registry {
                key: "HKCU\\Software\\X".into(),
                name: "v".into(),
                ty: "REG_DWORD".into(),
                value: json!(1),
            },
        ),
        (
            "xdg-mime",
            Setting::XdgMime {
                mime: "text/plain".into(),
                app: "a.desktop".into(),
            },
        ),
        (
            "xdg-setting",
            Setting::XdgSetting {
                setting: "default-web-browser".into(),
                value: "a.desktop".into(),
            },
        ),
    ];
    for (id, setting) in settings {
        ledger.owned.insert(
            id.to_string(),
            Owned {
                package: "p".into(),
                setting: setting.clone(),
                original: Orig::of(json!(false)),
                run: "r-1".into(),
            },
        );
        ledger.history.push(Change {
            run: "r-1".into(),
            id: id.to_string(),
            package: "p".into(),
            setting,
            before: Orig::absent(),
            after: Orig::of(json!(true)),
        });
    }
    serde_json::to_value(&ledger).unwrap()
}

fn journal_sample() -> Value {
    use dots_engine::{Journal, JournalEntry as Entry, JournalMeta};
    let j = Journal::new(
        std::path::Path::new("unused"),
        "r-1",
        JournalMeta {
            host: "h".into(),
            root: "main".into(),
            repo_rev: Some("abc".into()),
            repo_dirty: true,
            upstream_rev: Some("def".into()),
            dots_version: "1.0.0".into(),
        },
    );
    j.line(&Entry {
        op: "install".into(),
        pkg: "ripgrep".into(),
        provider: Some("brew".into()),
        from: Some("1".into()),
        to: Some("2".into()),
        exit: 0,
        dur_ms: 5,
        log: Some("logs/x.log".into()),
        reason: None,
    })
}

/// A document with a `schema` number; `maps` as for [`shape_of_value_in`].
fn sample_doc(v: &Value, maps: &[&str]) -> Doc {
    let version = v["schema"].as_u64().expect("the document carries `schema`") as u32;
    Doc {
        version,
        shape: shape_of_value_in(v, maps),
    }
}

const STATE_MAPS: &[&str] = &["packages", "files", "manual", "shims", "roots"];
const FILES_MAPS: &[&str] = &["owned"];
const SETTINGS_MAPS: &[&str] = &["owned"];
#[cfg(unix)]
const CACHE_MAPS: &[&str] = &["versions"];

#[test]
fn file_formats_are_frozen() {
    let mut docs = BTreeMap::new();
    let tables = dots_model::compat_key_tables();
    let toml_version = dots_model::SUPPORTED_SCHEMA as u32;
    for (name, table) in tables.as_object().unwrap() {
        if name == "providers" {
            for (id, t) in table.as_object().unwrap() {
                docs.insert(
                    format!("toml:provider.{id}"),
                    Doc {
                        version: toml_version,
                        shape: shape_of_key_table(t),
                    },
                );
            }
        } else {
            docs.insert(
                format!("toml:{name}"),
                Doc {
                    version: toml_version,
                    shape: shape_of_key_table(table),
                },
            );
        }
    }
    let lock = sample_doc(&lock_sample(), &[]);
    assert_eq!(i64::from(lock.version), dots_lock::SCHEMA);
    docs.insert("toml:dots.lock".into(), lock);
    docs.insert(
        "json:state.json".into(),
        sample_doc(&state_sample(), STATE_MAPS),
    );
    docs.insert(
        "json:files.json".into(),
        sample_doc(&files_ledger_sample(), FILES_MAPS),
    );
    docs.insert(
        "json:settings.json".into(),
        sample_doc(&settings_ledger_sample(), SETTINGS_MAPS),
    );
    docs.insert(
        "jsonl:journal.jsonl".into(),
        Doc {
            version: JOURNAL_FORMAT_VERSION,
            shape: shape_of_value(&journal_sample()),
        },
    );
    check("file-formats.json", docs, false);
}

// ---------------------------------------------------------------- shapes from real runs
//
// The declared schemas leave `data` open for several commands, so the real outputs are frozen
// too: a script-package sandbox (nothing outside the temp dir is touched; `HOME` is a
// sentinel) is driven through the binary and each `--json` document and each file dots wrote
// is reduced to its shape. Additions are tolerated here (the declared schemas record them);
// removals and retypings are not.

#[cfg(unix)]
mod real_runs {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::*;

    struct Sb {
        tmp: tempfile::TempDir,
        home: PathBuf,
        root: PathBuf,
        machine: PathBuf,
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn script(name: &str, extra: &str) -> (String, String) {
        (
            name.to_string(),
            format!(
                "{extra}\n[providers.script]\ncheck = \"test -f $HOME/{name}.ver\"\nversion = \"cat $HOME/{name}.ver\"\nlatest = \"echo 2.0.0\"\ninstall = \"echo 2.0.0 > $HOME/{name}.ver\"\nupgrade = \"echo 2.0.0 > $HOME/{name}.ver\"\n"
            ),
        )
    }

    fn sandbox() -> Sb {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
        let pkgs = [
            script("alpha", ""),
            script(
                "beta",
                "[[files]]\nsrc = \"files/rc\"\ndst = \"{home}/.betarc\"\n",
            ),
        ];
        for (name, body) in &pkgs {
            write(
                &root.join(format!("packages/{name}/package.toml")),
                &format!("schema = 1\nname = \"{name}\"\n{body}"),
            );
        }
        write(&root.join("packages/beta/files/rc"), "rc\n");
        write(
            &root.join("bundles/all.toml"),
            "schema = 1\npackages = [\"alpha\", \"beta\"]\n",
        );
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        // alpha is installed at 1.0.0 (the provider offers 2.0.0): it is outdated.
        write(&home.join("alpha.ver"), "1.0.0\n");
        let machine = tmp.path().join("machine.toml");
        write(
            &machine,
            &format!(
                "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
                root.display().to_string()
            ),
        );
        Sb {
            tmp,
            home,
            root,
            machine,
        }
    }

    fn run(b: &Sb, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("SHELL", "/bin/zsh")
            .env("DOTS_PROVIDERS", "script")
            .env("HOME", b.tmp.path().join("sentinel"))
            .current_dir(b.tmp.path())
            .arg("--home")
            .arg(&b.home)
            .arg("--machine-config")
            .arg(&b.machine)
            .args(args)
            .arg("--json")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "dots {args:?}: {e}\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        })
    }

    #[test]
    fn real_outputs_and_files_keep_their_shape() {
        let b = sandbox();
        let mut outputs = BTreeMap::new();
        let mut take = |label: &str, args: &[&str]| {
            let v = run(&b, args);
            assert!(v["schema"].is_string(), "{args:?}: no schema field");
            outputs.insert(
                label.to_string(),
                Doc {
                    version: v["schema"]
                        .as_str()
                        .unwrap()
                        .rsplit('@')
                        .next()
                        .unwrap()
                        .parse()
                        .unwrap(),
                    shape: shape_of_value(&v),
                },
            );
        };
        take("status", &["status"]);
        take("outdated", &["outdated"]);
        take("plan", &["plan"]);
        take("lint", &["lint"]);
        take("why", &["why", "beta"]);
        take("bins", &["bins"]);
        take("questions", &["questions"]);
        take("show", &["show", "pkg:beta"]);
        take("apply", &["apply", "--yes"]);
        take("status-after-apply", &["status"]);
        take("verify", &["verify"]);
        take("log", &["log"]);
        take("roots", &["roots"]);
        take("lock", &["lock", "--fix"]);
        take("which", &["which", "alpha"]);
        check("json-output-actual.json", outputs, true);

        // The files the runs above left behind.
        let state = b.home.join(".local/state/dots");
        let read = |p: PathBuf| -> Value {
            let t = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            serde_json::from_str(&t).unwrap()
        };
        let mut files = BTreeMap::new();
        files.insert(
            "json:state.json".to_string(),
            sample_doc(&read(state.join("state.json")), STATE_MAPS),
        );
        files.insert(
            "json:files.json".to_string(),
            sample_doc(&read(state.join("files.json")), FILES_MAPS),
        );
        let journal = dots_engine::read_journal(&state.join("journal.jsonl"));
        assert!(!journal.is_empty(), "apply wrote no journal line");
        files.insert(
            "jsonl:journal.jsonl".to_string(),
            Doc {
                version: JOURNAL_FORMAT_VERSION,
                shape: merge_instances(journal.iter().map(shape_of_value).collect()),
            },
        );
        let cache = read(b.home.join(".cache/dots/latest/script.json"));
        files.insert(
            "json:latest-cache".to_string(),
            sample_doc(&cache, CACHE_MAPS),
        );
        let lock_text = std::fs::read_to_string(b.root.join("dots.lock")).expect("dots.lock");
        let lock: Value = toml_edit::de::from_str(&lock_text).unwrap();
        files.insert("toml:dots.lock".to_string(), sample_doc(&lock, &[]));
        check("file-formats-actual.json", files, true);
    }
}
