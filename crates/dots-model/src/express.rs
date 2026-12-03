//! Express the difference between two objects as an override (`dots uneject`): the partial copy
//! that, merged onto `base` by the one merge grammar, gives `target` again.
//!
//! What an override cannot say is returned as a problem instead: a key the target dropped (there
//! is no way to delete a plain key), a rename, and anything the merge simulation shows would not
//! come out the same (an order change in a keyed list, for one).

use serde_json::{Map, Value};

use crate::effective::merge_override;
use crate::merge::{entry_key, join, keyed_array, keyed_map};

/// An override, and what could not be put into it.
#[derive(Debug, Clone, PartialEq)]
pub struct Expressed {
    /// The override's keys (without `schema`); empty when `base` and `target` agree.
    pub value: Map<String, Value>,
    /// One line per difference an override cannot express.
    pub problems: Vec<String>,
}

/// Keys that identify an entry of a keyed list: they go into the partial copy of a changed entry.
fn key_fields(path: &str) -> &'static [&'static str] {
    match path {
        "files" => &["dst"],
        "defaults" => &["domain", "key"],
        "registry" => &["key", "name"],
        "xdg" => &["setting", "mime"],
        _ => &["name"],
    }
}

/// Keys dots writes itself, or that an override must not carry.
const OWN: [&str; 3] = ["schema", "origin", "name"];

pub fn express(bundle: bool, base: &Value, target: &Value) -> Expressed {
    let mut problems = Vec::new();
    let empty = Map::new();
    let (b, t) = (
        base.as_object().unwrap_or(&empty),
        target.as_object().unwrap_or(&empty),
    );
    if b.contains_key("name") && t.contains_key("name") && b["name"] != t["name"] {
        problems.push("`name` changed (the name of an item cannot be overridden)".to_string());
    }
    let mut value = Map::new();
    diff_obj(b, t, "", &mut value, &mut problems, true);
    // The simulation: what the override gives must be the target.
    if problems.is_empty() {
        let applied = merge_override(bundle, base, &Value::Object(value.clone()));
        let strip = |v: &Value| -> Map<String, Value> {
            let mut m = v.as_object().cloned().unwrap_or_default();
            for k in OWN {
                m.remove(k);
            }
            m
        };
        let (a, want) = (strip(&applied), strip(target));
        if a != want {
            let mut keys: Vec<&String> = a
                .keys()
                .chain(want.keys())
                .filter(|k| a.get(*k) != want.get(*k))
                .collect();
            keys.sort();
            keys.dedup();
            problems.push(format!(
                "the change to {} cannot be written as an override (an order change, or a shape the merge does not reproduce)",
                keys.iter()
                    .map(|k| format!("`{k}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    Expressed { value, problems }
}

fn diff_obj(
    base: &Map<String, Value>,
    target: &Map<String, Value>,
    path: &str,
    out: &mut Map<String, Value>,
    problems: &mut Vec<String>,
    top: bool,
) {
    for (k, tv) in target {
        if top && OWN.contains(&k.as_str()) {
            continue;
        }
        let cpath = join(path, k);
        match base.get(k) {
            None => {
                out.insert(k.clone(), tv.clone());
            }
            Some(bv) if bv == tv => {}
            Some(bv) => {
                if let Some(v) = diff_value(bv, tv, &cpath, problems) {
                    out.insert(k.clone(), v);
                }
            }
        }
    }
    for (k, bv) in base {
        if (top && OWN.contains(&k.as_str())) || target.contains_key(k) {
            continue;
        }
        let cpath = join(path, k);
        match bv {
            // Every entry of a keyed table can be removed one by one.
            Value::Object(m) if keyed_map(&cpath) => {
                let mut rm = Map::new();
                for ek in m.keys() {
                    rm.insert(ek.clone(), serde_json::json!({ "remove": true }));
                }
                out.insert(k.clone(), Value::Object(rm));
            }
            _ => problems.push(format!("`{cpath}` was removed")),
        }
    }
}

/// The override value for `base -> target` at `path` (they differ).
fn diff_value(bv: &Value, tv: &Value, path: &str, problems: &mut Vec<String>) -> Option<Value> {
    match (bv, tv) {
        (Value::Object(b), Value::Object(t)) if keyed_map(path) => {
            let mut out = Map::new();
            for (k, v) in t {
                match b.get(k) {
                    None => {
                        out.insert(k.clone(), v.clone());
                    }
                    Some(x) if x == v => {}
                    Some(x) => {
                        if let Some(d) = diff_value(x, v, &join(path, k), problems) {
                            out.insert(k.clone(), d);
                        }
                    }
                }
            }
            for k in b.keys().filter(|k| !t.contains_key(*k)) {
                out.insert(k.clone(), serde_json::json!({ "remove": true }));
            }
            Some(Value::Object(out))
        }
        (Value::Object(b), Value::Object(t)) => {
            let mut out = Map::new();
            diff_obj(b, t, path, &mut out, problems, false);
            Some(Value::Object(out))
        }
        (Value::Array(b), Value::Array(t)) if keyed_array(path) => {
            let fields = key_fields(path);
            let mut out: Vec<Value> = Vec::new();
            for e in t {
                let key = entry_key(path, e);
                match b.iter().find(|x| entry_key(path, x) == key) {
                    None => out.push(e.clone()),
                    Some(x) if x == e => {}
                    Some(x) => match (x.as_object(), e.as_object()) {
                        (Some(xo), Some(eo)) => {
                            let mut partial = Map::new();
                            diff_obj(xo, eo, &join(path, &key), &mut partial, problems, false);
                            for f in fields {
                                if let Some(v) = eo.get(*f) {
                                    partial.insert((*f).to_string(), v.clone());
                                }
                            }
                            out.push(Value::Object(partial));
                        }
                        _ => out.push(e.clone()),
                    },
                }
            }
            for x in b {
                let key = entry_key(path, x);
                if !t.iter().any(|e| entry_key(path, e) == key) {
                    let mut rm = Map::new();
                    for f in fields {
                        if let Some(v) = x.get(*f) {
                            rm.insert((*f).to_string(), v.clone());
                        }
                    }
                    rm.insert("remove".into(), Value::Bool(true));
                    out.push(Value::Object(rm));
                }
            }
            Some(Value::Array(out))
        }
        _ => Some(tv.clone()),
    }
}

/// Inline tables become tables and lists of them `[[...]]`, so the file reads like a written one.
fn spread(t: &mut toml_edit::Table) {
    use toml_edit::{ArrayOfTables, Item};
    for (_, item) in t.iter_mut() {
        let taken = std::mem::take(item);
        *item = match taken {
            Item::Value(toml_edit::Value::InlineTable(it)) => Item::Table(it.into_table()),
            Item::Value(toml_edit::Value::Array(a))
                if !a.is_empty() && a.iter().all(|v| v.is_inline_table()) =>
            {
                let mut aot = ArrayOfTables::new();
                for v in a {
                    if let toml_edit::Value::InlineTable(it) = v {
                        aot.push(it.into_table());
                    }
                }
                Item::ArrayOfTables(aot)
            }
            other => other,
        };
        match item {
            Item::Table(t) => spread(t),
            Item::ArrayOfTables(a) => a.iter_mut().for_each(spread),
            _ => {}
        }
    }
}

/// The text of a TOML file for `value` (an object), with `schema = 1` first.
pub fn to_toml(value: &Map<String, Value>) -> Result<String, String> {
    let mut rest = value.clone();
    rest.remove("schema");
    let mut doc = toml_edit::ser::to_document(&Value::Object(rest)).map_err(|e| e.to_string())?;
    spread(doc.as_table_mut());
    let body = doc.to_string();
    let body = body.trim_start_matches('\n');
    let mut text = format!(
        "schema = 1\n{}{body}",
        if body.is_empty() { "" } else { "\n" }
    );
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}
