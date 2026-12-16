//! The one merge grammar (ARCHITECTURE §18.2), shared by `[platform."<key>"]` tables and
//! overrides. It works on raw `serde_json::Value` objects so it never depends on the typed
//! structs, and it records provenance as it goes.
//!
//! | Source | Effect |
//! |---|---|
//! | scalar | replace |
//! | table | deep merge |
//! | array | replace |
//! | `{ add, remove, prepend }` | edit the list below |
//! | keyed entry (files by `dst`, settings, providers, members, ...) | merge by key; new key adds |
//! | `remove = true` in a keyed entry | delete it |

use serde_json::{Map, Value};

use crate::effective::{Prov, RawErr, RawMiss};
use crate::spans::Spans;

/// Top-level arrays whose entries are addressed by a key and merged entry by entry.
pub(crate) fn keyed_array(path: &str) -> bool {
    matches!(path, "files" | "skills" | "defaults" | "registry" | "xdg")
}

/// Tables whose entries are keyed objects that `remove = true` deletes.
pub(crate) fn keyed_map(path: &str) -> bool {
    matches!(
        path,
        "providers" | "settings" | "members" | "tags" | "paths" | "platforms" | "provider"
    )
}

/// Tables whose `{ add, remove, prepend }` values are edits of something that is not in the
/// table: an agent skill's frontmatter overrides (`providers.agent-skill.frontmatter`, and
/// `skills.<name>.frontmatter` of a `[[skills]]` entry), at any depth, edit the lists and keys
/// in the skill's own `SKILL.md`. A missing key keeps the edit instead of turning it into an
/// empty list, and edits of several layers are kept in order (see `Merger::raw_entry`).
fn raw_edits(path: &str, roots: &[String]) -> bool {
    // `providers.agent-skill` is a fixed address. A `[[skills]]` entry is addressed by its
    // name, which may hold dots (or be `frontmatter`), so splitting the path would misread
    // it: the merge records the `skills.<name>.frontmatter` it is inside instead (`roots`).
    let fixed = path
        .strip_prefix("providers.agent-skill.frontmatter")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    fixed
        || roots.iter().any(|r| {
            path.strip_prefix(r.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
}

/// A frontmatter edit as the merge keeps it: an edit table, with the `layer` that wrote it
/// once it has company.
fn is_raw_edit(m: &Map<String, Value>) -> bool {
    m.keys()
        .any(|k| matches!(k.as_str(), "add" | "remove" | "prepend"))
        && m.keys()
            .all(|k| matches!(k.as_str(), "add" | "remove" | "prepend" | "layer"))
}

/// `{ set = <value>, layer }`: what a lower layer gave the key, first in a list of edits.
fn is_raw_set(m: &Map<String, Value>) -> bool {
    m.contains_key("set") && m.keys().all(|k| matches!(k.as_str(), "set" | "layer"))
}

/// Edits already waiting for the file's own frontmatter: one edit table, or the ordered list
/// of the values and edits of several layers.
fn pending(v: &Value) -> bool {
    match v {
        Value::Object(m) => is_raw_edit(m),
        Value::Array(a) => {
            let parts = || a.iter().filter_map(Value::as_object);
            parts().count() == a.len()
                && parts().all(|m| is_raw_edit(m) || is_raw_set(m))
                && parts().any(is_raw_edit)
        }
        _ => false,
    }
}

/// Drop the `layer` labels the merge adds to the edits of a frontmatter table (in the object
/// `target`): they say where a layer's file is, which means nothing in a folded copy, and an
/// effective object compared before and after `dots eject` must not differ by them.
pub fn strip_layers(target: &mut Value) {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(m) => {
                if is_raw_edit(m) {
                    m.remove("layer");
                } else {
                    m.values_mut().for_each(walk);
                }
            }
            Value::Array(a) => {
                let sequence = pending(&Value::Array(a.clone()));
                for e in a.iter_mut() {
                    match e {
                        Value::Object(m) if sequence && is_raw_set(m) => {
                            m.remove("layer");
                            m.values_mut().for_each(walk);
                        }
                        other => walk(other),
                    }
                }
            }
            _ => {}
        }
    }
    let Some(root) = target.as_object_mut() else {
        return;
    };
    if let Some(fm) = root
        .get_mut("providers")
        .and_then(|p| p.get_mut("agent-skill"))
        .and_then(|a| a.get_mut("frontmatter"))
    {
        walk(fm);
    }
    if let Some(Value::Array(skills)) = root.get_mut("skills") {
        for fm in skills.iter_mut().filter_map(|s| s.get_mut("frontmatter")) {
            walk(fm);
        }
    }
}

pub(crate) fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

/// Is `path` (or an ancestor of it) inside a platform table? Those do not get provenance:
/// the merged value does.
fn in_platform(path: &str) -> bool {
    path == "platform"
        || path.starts_with("platform.")
        || path.contains(".platform.")
        || path.ends_with(".platform")
}

/// `{ add, remove, prepend }` and nothing else.
pub(crate) fn is_edit(m: &Map<String, Value>) -> bool {
    !m.is_empty()
        && m.keys()
            .all(|k| matches!(k.as_str(), "add" | "remove" | "prepend"))
}

fn labelled(mut edit: Value, layer: String) -> Value {
    if let Value::Object(m) = &mut edit {
        m.entry("layer").or_insert(Value::String(layer));
    }
    edit
}

/// What identifies a list item: the string itself, or `name`/`dst`/`alias`/`key` of an entry.
pub(crate) fn item_key(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(m) => ["name", "dst", "alias", "key", "domain"]
            .iter()
            .find_map(|k| m.get(*k))
            .map(|k| match k {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| v.to_string()),
        other => other.to_string(),
    }
}

/// The key of an entry of keyed array `path`.
pub(crate) fn entry_key(path: &str, e: &Value) -> String {
    let field = |k: &str| match e.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    };
    match path {
        "files" => field("dst"),
        "skills" => field("name"),
        "defaults" => format!("{}|{}", field("domain"), field("key")),
        "registry" => format!("{}|{}", field("key"), field("name")),
        "xdg" => match e.get("setting") {
            Some(Value::String(s)) => s.clone(),
            _ => e
                .get("mime")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default(),
        },
        _ => item_key(e),
    }
}

pub(crate) struct Merger<'a> {
    pub prov: &'a mut Prov,
    pub misses: &'a mut Vec<RawMiss>,
    pub errors: &'a mut Vec<RawErr>,
    pub spans: &'a Spans,
    /// Provenance source id of the layer being merged.
    pub src: u16,
    /// False for the definition's own base content (it is the default, so it is not stored).
    pub record: bool,
    /// `skills.<name>.frontmatter` of the `[[skills]]` entry being merged (see `raw_edits`).
    pub raw_roots: Vec<String>,
}

impl Merger<'_> {
    fn line(&self, spath: &str) -> u32 {
        self.spans.get(spath).map_or(0, |p| p.0)
    }

    fn mark(&mut self, path: &str, spath: &str) {
        if self.record && !path.is_empty() && !in_platform(path) {
            let line = self.line(spath);
            self.prov.prune(path);
            self.prov.set(path.to_string(), self.src, line);
        }
    }

    fn mark_leaves(&mut self, v: &Value, path: &str, spath: &str) {
        match v {
            Value::Object(m) if !m.is_empty() => {
                for (k, x) in m {
                    self.mark_leaves(x, &join(path, k), &join(spath, k));
                }
            }
            _ => self.mark(path, spath),
        }
    }

    fn miss(&mut self, path: &str, spath: &str) {
        if self.record {
            let line = self.line(spath);
            self.misses.push(RawMiss {
                path: path.to_string(),
                src: self.src,
                line,
            });
        }
    }

    fn mismatch(&mut self, path: &str, spath: &str, expected: &str) {
        let line = self.line(spath);
        self.errors.push(RawErr {
            path: path.to_string(),
            src: self.src,
            line,
            expected: expected.to_string(),
        });
    }

    /// Merge `src` on top of `dst`. `path` is the effective key path, `spath` the position
    /// path inside the layer's file (see [`Spans`]).
    pub fn merge(&mut self, dst: &mut Value, src: &Value, path: &str, spath: &str) {
        match (&mut *dst, src) {
            (Value::Object(d), Value::Object(s)) => self.merge_obj(d, s, path, spath),
            (Value::Array(d), Value::Object(s)) => {
                if is_edit(s) {
                    self.list_edit(d, s, path, spath);
                } else if keyed_array(path) {
                    self.keyed_table(d, s, path, spath);
                } else {
                    self.replace(dst, src, path, spath);
                }
            }
            (Value::Array(d), Value::Array(s)) if keyed_array(path) => {
                for (i, e) in s.iter().enumerate() {
                    self.upsert(d, e, path, &join(spath, &i.to_string()));
                }
            }
            _ => self.replace(dst, src, path, spath),
        }
    }

    /// Merge into the entry `epath` of keyed list `path`. A `[[skills]]` entry's frontmatter
    /// holds edits of the skill's own `SKILL.md`, which are kept as `raw_edits` says.
    fn merge_entry(&mut self, d: &mut Value, e: &Value, path: &str, epath: &str, spath: &str) {
        let root = (path == "skills").then(|| join(epath, "frontmatter"));
        let pushed = root.is_some();
        self.raw_roots.extend(root);
        self.merge(d, e, epath, spath);
        if pushed {
            self.raw_roots.pop();
        }
    }

    fn replace(&mut self, dst: &mut Value, src: &Value, path: &str, spath: &str) {
        *dst = src.clone();
        self.prov.prune(path);
        self.mark_leaves(src, path, spath);
    }

    fn merge_obj(
        &mut self,
        d: &mut Map<String, Value>,
        s: &Map<String, Value>,
        path: &str,
        spath: &str,
    ) {
        for (k, v) in s {
            if path.is_empty() && k == "schema" {
                continue;
            }
            let (cpath, cspath) = (join(path, k), join(spath, k));
            if raw_edits(path, &self.raw_roots) {
                self.raw_entry(d, k, v, &cpath, &cspath);
                continue;
            }
            if let Value::Object(vo) = v
                && keyed_map(path)
                && vo.get("remove") == Some(&Value::Bool(true))
            {
                if d.remove(k).is_none() {
                    self.miss(&cpath, &cspath);
                }
                self.prov.prune(&cpath);
                continue;
            }
            if let Some(dv) = d.get_mut(k) {
                self.merge(dv, v, &cpath, &cspath);
                continue;
            }
            let list_like = match v {
                Value::Object(m) => is_edit(m) || keyed_array(&cpath),
                Value::Array(_) => keyed_array(&cpath),
                _ => false,
            };
            if list_like {
                let mut arr = Value::Array(Vec::new());
                self.merge(&mut arr, v, &cpath, &cspath);
                d.insert(k.clone(), arr);
            } else {
                d.insert(k.clone(), v.clone());
                self.mark_leaves(v, &cpath, &cspath);
            }
        }
    }

    /// One key of a frontmatter table. The values and edits of every layer must reach the file
    /// engine in order, so an edit meeting anything is kept with it: the key then holds a list,
    /// oldest first, of `{ set = <value> }` (a value a lower layer gave the key) and edit
    /// tables, each labelled with the layer that wrote it (`{ remove = ["Bash"], layer = "repo
    /// override (...)" }`). A lone edit stays as written. A table meeting a table merges.
    fn raw_entry(
        &mut self,
        d: &mut Map<String, Value>,
        k: &str,
        v: &Value,
        path: &str,
        spath: &str,
    ) {
        let edit = v.as_object().is_some_and(is_raw_edit);
        let Some(cur) = d.get_mut(k) else {
            d.insert(k.to_string(), v.clone());
            self.mark_leaves(v, path, spath);
            return;
        };
        let table = v.is_object() && !edit;
        if table && cur.is_object() && !pending(cur) {
            return self.merge(cur, v, path, spath);
        }
        if !edit && !(table && pending(cur)) {
            // A scalar or a list wins over whatever came before, edits included.
            return self.replace(cur, v, path, spath);
        }
        let mut seq = if pending(cur) {
            match cur.take() {
                Value::Array(a) => a,
                one => vec![labelled(one, self.layer_of(path))],
            }
        } else {
            let before = self.layer_of(path);
            vec![labelled(serde_json::json!({ "set": cur.take() }), before)]
        };
        let mine = if edit {
            v.clone()
        } else {
            serde_json::json!({ "set": v })
        };
        seq.push(labelled(mine, self.prov.describe(self.src)));
        *cur = Value::Array(seq);
        self.mark_leaves(v, path, spath);
    }

    /// The layer that set `path` (or something under it), `definition` when none did.
    fn layer_of(&self, path: &str) -> String {
        self.prov
            .under(path)
            .next()
            .map_or_else(|| "definition".to_string(), |(_, l)| l.source.describe())
    }

    /// `{ add, remove, prepend }` on a list: remove, then prepend, then add.
    fn list_edit(&mut self, d: &mut Vec<Value>, s: &Map<String, Value>, path: &str, spath: &str) {
        let list = |k: &str| -> Vec<Value> {
            match s.get(k) {
                Some(Value::Array(a)) => a.clone(),
                _ => Vec::new(),
            }
        };
        for r in list("remove") {
            let key = item_key(&r);
            d.retain(|e| item_key(e) != key);
        }
        for p in list("prepend").into_iter().rev() {
            let key = item_key(&p);
            d.retain(|e| item_key(e) != key);
            d.insert(0, p);
        }
        for a in list("add") {
            let key = item_key(&a);
            match d.iter().position(|e| item_key(e) == key) {
                Some(i) if a.is_object() => d[i] = a,
                Some(_) => {}
                None => d.push(a),
            }
        }
        self.mark(path, spath);
    }

    fn find(d: &[Value], path: &str, key: &str) -> Option<usize> {
        d.iter().position(|e| entry_key(path, e) == key)
    }

    /// Merge `e` into the entry with the same key, or append it.
    fn upsert(&mut self, d: &mut Vec<Value>, e: &Value, path: &str, spath: &str) {
        let key = entry_key(path, e);
        let epath = join(path, &key);
        let removing = e.get("remove") == Some(&Value::Bool(true));
        match (Self::find(d, path, &key), removing) {
            (Some(i), true) => {
                d.remove(i);
                self.prov.prune(&epath);
            }
            (None, true) => self.miss(&epath, spath),
            (Some(i), false) => self.merge_entry(&mut d[i], e, path, &epath, spath),
            (None, false) => {
                d.push(e.clone());
                self.mark_leaves(e, &epath, spath);
            }
        }
    }

    /// `files = { "<dst>" = { ... }, add = [...], remove = [...], prepend = [...] }`.
    fn keyed_table(&mut self, d: &mut Vec<Value>, s: &Map<String, Value>, path: &str, spath: &str) {
        for (k, v) in s {
            let cspath = join(spath, k);
            match (k.as_str(), v) {
                ("add", Value::Array(a)) => {
                    for (i, e) in a.iter().enumerate() {
                        self.upsert(d, e, path, &join(&cspath, &i.to_string()));
                    }
                }
                ("prepend", Value::Array(a)) => {
                    for e in a.iter().rev() {
                        let key = entry_key(path, e);
                        d.retain(|x| entry_key(path, x) != key);
                        d.insert(0, e.clone());
                        self.mark_leaves(e, &join(path, &key), &cspath);
                    }
                }
                ("remove", Value::Array(a)) => {
                    for r in a {
                        let key = item_key(r);
                        let epath = join(path, &key);
                        match Self::find(d, path, &key) {
                            Some(i) => {
                                d.remove(i);
                                self.prov.prune(&epath);
                            }
                            None => self.miss(&epath, &cspath),
                        }
                    }
                }
                (key, Value::Object(vo)) => {
                    let epath = join(path, key);
                    let found = Self::find(d, path, key);
                    if vo.get("remove") == Some(&Value::Bool(true)) {
                        match found {
                            Some(i) => {
                                d.remove(i);
                                self.prov.prune(&epath);
                            }
                            None => self.miss(&epath, &cspath),
                        }
                    } else if let Some(i) = found {
                        self.merge_entry(&mut d[i], v, path, &epath, &cspath);
                    } else if is_new_entry(vo) {
                        let mut e = vo.clone();
                        let field = if path == "files" { "dst" } else { "name" };
                        e.entry(field)
                            .or_insert_with(|| Value::String(key.to_string()));
                        d.push(Value::Object(e));
                        self.mark_leaves(v, &epath, &cspath);
                    } else {
                        // A partial copy of an entry that does not exist.
                        self.miss(&epath, &cspath);
                    }
                }
                _ => self.mismatch(&join(path, k), &cspath, "a table"),
            }
        }
    }
}

/// Does a keyed override entry carry enough to be a new entry, rather than a patch?
fn is_new_entry(m: &Map<String, Value>) -> bool {
    ["src", "layers", "url", "template", "kind"]
        .iter()
        .any(|k| m.contains_key(*k))
}

/// The entry of `root` reached by `segs` (object keys, or the key of a keyed array entry).
pub(crate) fn descend<'v>(root: &'v mut Value, segs: &[&str]) -> Option<&'v mut Value> {
    let mut cur = root;
    let mut path = String::new();
    for seg in segs {
        cur = match cur {
            Value::Object(m) => m.get_mut(*seg)?,
            Value::Array(a) => {
                let i = a.iter().position(|e| entry_key(&path, e) == *seg)?;
                &mut a[i]
            }
            _ => return None,
        };
        path = join(&path, seg);
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::raw_edits;

    fn roots(names: &[&str]) -> Vec<String> {
        names
            .iter()
            .map(|n| format!("skills.{n}.frontmatter"))
            .collect()
    }

    #[test]
    fn raw_edit_paths_match_whole_segments() {
        for yes in [
            "providers.agent-skill.frontmatter",
            "providers.agent-skill.frontmatter.metadata",
        ] {
            assert!(raw_edits(yes, &[]), "{yes}");
        }
        for no in [
            "providers.agent-skill.frontmatterfoo",
            "providers.agent-skill",
            "providers.apt.frontmatter",
            "skills.x.frontmatter-y",
            "skills.fork-msg.frontmatter",
            "files.frontmatter",
        ] {
            assert!(!raw_edits(no, &[]), "{no}");
        }
    }

    /// A skill's name is one path component: it may hold dots or be `frontmatter`, and only the
    /// frontmatter of the entry being merged counts.
    #[test]
    fn skill_frontmatter_roots_hold_any_name() {
        for name in ["fork-msg", "a.b", "frontmatter", "a.frontmatter", "v1.2.x"] {
            let r = roots(&[name]);
            for yes in [
                format!("skills.{name}.frontmatter"),
                format!("skills.{name}.frontmatter.a.b"),
            ] {
                assert!(raw_edits(&yes, &r), "{yes}");
            }
            for no in [
                format!("skills.{name}"),
                format!("skills.{name}.src"),
                format!("skills.{name}.frontmatter-y"),
                format!("skills.{name}.agents.frontmatter"),
                "skills.other.frontmatter".to_string(),
            ] {
                assert!(!raw_edits(&no, &r), "{no}");
            }
        }
    }
}
