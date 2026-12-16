//! Task 2.2: expressing the difference of two package definitions as an override.

use dots_model::{express, merge_override, to_toml};
use serde_json::{Value, json};

fn base() -> Value {
    json!({
        "name": "ghostty",
        "description": "Terminal",
        "requires": ["a", "b"],
        "settings": { "font": { "type": "string", "default": "x" }, "size": { "type": "int", "default": 1 } },
        "files": [
            { "dst": "~/.config/ghostty/config", "src": "config", "mode": "link" },
            { "dst": "~/.config/ghostty/extra", "src": "extra", "mode": "link" }
        ],
        "providers": { "brew": { "name": "ghostty" } }
    })
}

#[test]
fn identical_objects_need_no_override() {
    let e = express(false, &base(), &base());
    assert!(e.value.is_empty() && e.problems.is_empty(), "{e:?}");
}

#[test]
fn scalar_list_keyed_edits_round_trip() {
    let mut t = base();
    t["description"] = json!("Fast terminal");
    t["requires"] = json!(["a"]);
    t["files"][0]["mode"] = json!("copy");
    t["files"].as_array_mut().unwrap().remove(1);
    t["files"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "dst": "~/.config/ghostty/new", "src": "new", "mode": "link" }));
    t["settings"].as_object_mut().unwrap().remove("size");
    t["providers"]["apt"] = json!({ "name": "ghostty" });
    let e = express(false, &base(), &t);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let applied = merge_override(false, &base(), &Value::Object(e.value.clone()));
    let mut want = t.clone();
    want.as_object_mut().unwrap().remove("name");
    let mut got = applied;
    got.as_object_mut().unwrap().remove("name");
    assert_eq!(got, want);
    // The override is a file the loader reads back.
    let text = to_toml(&e.value).unwrap();
    assert!(text.starts_with("schema = 1\n"), "{text}");
    assert!(text.contains("[[files]]"), "{text}");
    let back: Value = toml_edit::de::from_str(&text).unwrap();
    assert_eq!(back["description"], "Fast terminal");
}

#[test]
fn a_dropped_plain_key_cannot_be_expressed() {
    let mut t = base();
    t.as_object_mut().unwrap().remove("description");
    let e = express(false, &base(), &t);
    assert_eq!(e.problems, vec!["`description` was removed".to_string()]);
}

#[test]
fn a_rename_cannot_be_expressed() {
    let mut t = base();
    t["name"] = json!("other");
    let e = express(false, &base(), &t);
    assert!(e.problems[0].contains("`name` changed"), "{:?}", e.problems);
}

#[test]
fn reordering_a_keyed_list_is_caught_by_the_simulation() {
    let mut t = base();
    t["files"].as_array_mut().unwrap().reverse();
    let e = express(false, &base(), &t);
    assert!(
        e.problems.iter().any(|p| p.contains("`files`")),
        "{:?}",
        e.problems
    );
}

#[test]
fn skills_entries_round_trip_by_name() {
    let base = json!({
        "name": "app",
        "skills": [
            { "name": "a", "agents": ["claude"] },
            { "name": "b.c", "frontmatter": { "model": "opus" } },
            { "name": "gone" }
        ]
    });
    let mut t = base.clone();
    t["skills"][0]["agents"] = json!(["claude", "codex"]);
    t["skills"][1]["frontmatter"]["model"] = json!("sonnet");
    t["skills"].as_array_mut().unwrap().remove(2);
    t["skills"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "new", "src": "mine/new" }));
    let e = express(false, &base, &t);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let mut got = merge_override(false, &base, &Value::Object(e.value.clone()));
    got.as_object_mut().unwrap().remove("name");
    let mut want = t.clone();
    want.as_object_mut().unwrap().remove("name");
    assert_eq!(got, want);
    let text = to_toml(&e.value).unwrap();
    assert!(text.contains("[[skills]]"), "{text}");
}
