//! Frontmatter overrides of a markdown file (an agent skill's `SKILL.md`).
//!
//! The overrides are deep-merged over the file's own frontmatter with the one merge grammar:
//! a scalar replaces, a table merges key by key, a list replaces, and a table whose only keys
//! are `add`, `remove` and `prepend` edits the list that is there (`allowed-tools = { remove =
//! ["Bash"] }`; a comma- or space-separated string counts as a list). `{ remove = true }`
//! deletes the key, at any depth. A list of such tables is the edits of several layers, applied
//! in order; a `{ set = <value> }` table in it is the value a lower layer gave the key. Keys the overrides do not mention pass through untouched. An edit that removes
//! something that is not there is returned as a [`Miss`], never ignored.

use serde_json::{Map, Value};

use crate::merge::Node;
use crate::structured::json_to_node;

/// An edit that matched nothing: removing a key, or a list item, that is not there. The file
/// is not rendered (a skill is never half edited), and the caller reports `stale-override`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Miss {
    /// The layer that wrote the edit (`repo override (overrides/packages/x/override.toml)`).
    pub layer: Option<String>,
    /// The dotted key path in the frontmatter.
    pub key: String,
    /// The list item, or `None` for a `{ remove = true }` of the key itself.
    pub item: Option<String>,
}

/// `{ add, remove, prepend }` (and the `layer` the merge writes beside them) and nothing else.
fn is_edit(m: &Map<String, Value>) -> bool {
    m.keys()
        .any(|k| matches!(k.as_str(), "add" | "remove" | "prepend"))
        && m.keys()
            .all(|k| matches!(k.as_str(), "add" | "remove" | "prepend" | "layer"))
}

/// `{ set = <value> }` (and a `layer`): the value a lower layer gave the key, first in a list
/// of edits. It is only a `set` inside such a list.
fn is_set(m: &Map<String, Value>) -> bool {
    m.contains_key("set") && m.keys().all(|k| matches!(k.as_str(), "set" | "layer"))
}

/// Edits and values of several layers, oldest first: a list of edit tables and `set` tables
/// with at least one edit.
fn edit_seq(v: &Value) -> Option<Vec<&Map<String, Value>>> {
    let Value::Array(a) = v else { return None };
    let all: Option<Vec<_>> = a
        .iter()
        .map(|e| e.as_object().filter(|m| is_edit(m) || is_set(m)))
        .collect();
    all.filter(|v| v.iter().any(|m| is_edit(m)))
}

fn list(m: &Map<String, Value>, k: &str) -> Vec<Node> {
    match m.get(k) {
        Some(Value::Array(a)) => a.iter().map(json_to_node).collect(),
        _ => Vec::new(),
    }
}

/// How a string list is written: `Bash, Read` or `Bash Read`.
#[derive(Clone, Copy, PartialEq)]
enum Sep {
    Comma,
    Space,
}

/// `Bash(git add:*), Read` or `Bash(git add:*) Read` into its items: a separator inside
/// parentheses does not split. A comma outside them means comma-separated, else whitespace.
fn split_list(s: &str) -> (Vec<Node>, Sep) {
    let split = |is_sep: fn(char) -> bool| {
        let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
        for c in s.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                c if depth <= 0 && is_sep(c) => {
                    out.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
            cur.push(c);
        }
        out.push(cur);
        out.into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(Node::Str)
            .collect::<Vec<_>>()
    };
    let mut depth = 0i32;
    let comma = s.chars().any(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth <= 0
    });
    if comma {
        (split(|c| c == ','), Sep::Comma)
    } else {
        let items = split(char::is_whitespace);
        let sep = if items.len() > 1 {
            Sep::Space
        } else {
            Sep::Comma
        };
        (items, sep)
    }
}

fn item_text(n: &Node) -> String {
    match n {
        Node::Str(s) => s.clone(),
        Node::Int(i) => i.to_string(),
        Node::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// One edit of the value in `slot`; what it asked to remove and did not find goes to `miss`.
fn edit(slot: &mut Node, m: &Map<String, Value>, miss: &mut dyn FnMut(String)) {
    // `allowed-tools: Bash, Read` or `Bash Read` is a string in many skills: edit it as a list
    // and write it back the same way.
    let (mut items, sep) = match &*slot {
        Node::Array(a) => (a.clone(), None),
        Node::Str(s) => {
            let (items, sep) = split_list(s);
            (items, Some(sep))
        }
        _ => (Vec::new(), None),
    };
    for r in list(m, "remove") {
        if items.contains(&r) {
            items.retain(|e| *e != r);
        } else {
            miss(item_text(&r));
        }
    }
    for p in list(m, "prepend").into_iter().rev() {
        items.retain(|e| *e != p);
        items.insert(0, p);
    }
    for a in list(m, "add") {
        if !items.contains(&a) {
            items.push(a);
        }
    }
    *slot = match sep {
        Some(sep) => Node::Str(
            items
                .iter()
                .map(item_text)
                .collect::<Vec<_>>()
                .join(if sep == Sep::Space { " " } else { ", " }),
        ),
        None => Node::Array(items),
    };
}

/// Merge `over` into `base` (a frontmatter table). Edits that match nothing are returned.
pub(crate) fn apply(base: &mut Node, over: &Map<String, Value>) -> Vec<Miss> {
    let mut misses = Vec::new();
    apply_at(base, over, "", None, &mut misses);
    misses
}

fn apply_at(
    base: &mut Node,
    over: &Map<String, Value>,
    path: &str,
    layer: Option<&str>,
    misses: &mut Vec<Miss>,
) {
    let Node::Table(t) = base else {
        *base = Node::Table(Default::default());
        return apply_at(base, over, path, layer, misses);
    };
    for (k, v) in over {
        let key = if path.is_empty() {
            k.clone()
        } else {
            format!("{path}.{k}")
        };
        let steps: Vec<&Map<String, Value>> = match v {
            Value::Object(m) if is_edit(m) => vec![m],
            other => edit_seq(other).unwrap_or_default(),
        };
        if steps.is_empty() {
            put(t, k, v, &key, layer, misses);
            continue;
        }
        for m in steps {
            let layer = m.get("layer").and_then(Value::as_str).or(layer);
            match m.get("set") {
                Some(value) if is_set(m) => put(t, k, value, &key, layer, misses),
                _ => one_edit(t, k, m, &key, layer, misses),
            }
        }
    }
}

/// Set `k` to `v`: a table merges into the table that is there, anything else replaces.
fn put(
    t: &mut indexmap::IndexMap<String, Node>,
    k: &str,
    v: &Value,
    key: &str,
    layer: Option<&str>,
    misses: &mut Vec<Miss>,
) {
    match v {
        Value::Object(m) => match t.get_mut(k) {
            Some(slot @ Node::Table(_)) => apply_at(slot, m, key, layer, misses),
            _ => {
                let mut fresh = Node::Table(Default::default());
                apply_at(&mut fresh, m, key, layer, misses);
                t.insert(k.to_string(), fresh);
            }
        },
        other => {
            t.insert(k.to_string(), json_to_node(other));
        }
    }
}

fn one_edit(
    t: &mut indexmap::IndexMap<String, Node>,
    k: &str,
    m: &Map<String, Value>,
    key: &str,
    layer: Option<&str>,
    misses: &mut Vec<Miss>,
) {
    let mut miss = |item: Option<String>| {
        misses.push(Miss {
            layer: layer.map(str::to_string),
            key: key.to_string(),
            item,
        })
    };
    if m.get("remove") == Some(&Value::Bool(true)) {
        if t.shift_remove(k).is_none() {
            miss(None);
        }
        return;
    }
    let slot = t.entry(k.to_string()).or_insert(Node::Array(Vec::new()));
    edit(slot, m, &mut |item| miss(Some(item)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(base: Node, over: Value) -> Node {
        let mut b = base;
        apply(&mut b, over.as_object().unwrap());
        b
    }

    fn strs(v: &[&str]) -> Node {
        Node::Array(v.iter().map(|s| Node::Str(s.to_string())).collect())
    }

    fn table(pairs: Vec<(&str, Node)>) -> Node {
        Node::Table(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    #[test]
    fn a_scalar_is_set_and_unknown_keys_pass_through() {
        let b = table(vec![
            ("name", Node::Str("x".into())),
            ("model", Node::Int(1)),
        ]);
        let r = run(b, json!({"disable-model-invocation": true}));
        assert_eq!(
            r,
            table(vec![
                ("name", Node::Str("x".into())),
                ("model", Node::Int(1)),
                ("disable-model-invocation", Node::Bool(true)),
            ])
        );
    }

    #[test]
    fn remove_edits_the_list() {
        let b = table(vec![("allowed-tools", strs(&["Bash", "Read"]))]);
        let r = run(b, json!({"allowed-tools": {"remove": ["Bash"]}}));
        assert_eq!(r, table(vec![("allowed-tools", strs(&["Read"]))]));
    }

    #[test]
    fn a_csv_string_is_edited_as_a_list() {
        let b = table(vec![(
            "allowed-tools",
            Node::Str("Bash(git add:*), Read, Edit".into()),
        )]);
        let r = run(
            b,
            json!({"allowed-tools": {"remove": ["Read"], "add": ["Grep"]}}),
        );
        assert_eq!(
            r,
            table(vec![(
                "allowed-tools",
                Node::Str("Bash(git add:*), Edit, Grep".into())
            )])
        );
    }

    #[test]
    fn tables_merge_deeply_and_lists_replace() {
        let b = table(vec![(
            "meta",
            table(vec![("a", Node::Int(1)), ("l", strs(&["x"]))]),
        )]);
        let r = run(b, json!({"meta": {"b": 2, "l": ["y", "z"]}}));
        assert_eq!(
            r,
            table(vec![(
                "meta",
                table(vec![
                    ("a", Node::Int(1)),
                    ("l", strs(&["y", "z"])),
                    ("b", Node::Int(2))
                ])
            )])
        );
    }

    fn run_misses(base: Node, over: Value) -> (Node, Vec<Miss>) {
        let mut b = base;
        let m = apply(&mut b, over.as_object().unwrap());
        (b, m)
    }

    fn tools(s: &str) -> Node {
        table(vec![("allowed-tools", Node::Str(s.into()))])
    }

    #[test]
    fn a_space_separated_string_is_edited_and_written_back_with_spaces() {
        let r = run(
            tools("Bash(git add:*) Bash Read"),
            json!({"allowed-tools": {"remove": ["Bash"]}}),
        );
        assert_eq!(r, tools("Bash(git add:*) Read"));
        let r = run(
            tools("Bash(git add:*) Bash Read"),
            json!({"allowed-tools": {"add": ["Grep"], "prepend": ["Edit"]}}),
        );
        assert_eq!(r, tools("Edit Bash(git add:*) Bash Read Grep"));
    }

    #[test]
    fn a_comma_string_keeps_spaces_inside_items_and_parentheses() {
        let r = run(
            tools("Bash(git add:*), Bash(ls, cat), Read"),
            json!({"allowed-tools": {"remove": ["Read"]}}),
        );
        assert_eq!(r, tools("Bash(git add:*), Bash(ls, cat)"));
        let r = run(
            tools("Bash(ls, cat) Read"),
            json!({"allowed-tools": {"remove": ["Read"]}}),
        );
        assert_eq!(r, tools("Bash(ls, cat)"));
    }

    #[test]
    fn a_single_item_string_is_written_back_comma_separated() {
        let r = run(tools("Bash"), json!({"allowed-tools": {"add": ["Read"]}}));
        assert_eq!(r, tools("Bash, Read"));
    }

    #[test]
    fn a_yaml_list_edit_keeps_the_list() {
        let b = table(vec![("allowed-tools", strs(&["Bash(git add:*)", "Read"]))]);
        let r = run(b, json!({"allowed-tools": {"remove": ["Read"]}}));
        assert_eq!(
            r,
            table(vec![("allowed-tools", strs(&["Bash(git add:*)"]))])
        );
    }

    #[test]
    fn remove_true_deletes_a_key_at_any_depth() {
        let b = table(vec![
            ("model", Node::Str("opus".into())),
            ("name", Node::Str("x".into())),
            (
                "metadata",
                table(vec![("a", Node::Int(1)), ("b", Node::Int(2))]),
            ),
        ]);
        let (r, m) = run_misses(
            b,
            json!({"model": {"remove": true}, "metadata": {"a": {"remove": true}}}),
        );
        assert!(m.is_empty(), "{m:?}");
        assert_eq!(
            r,
            table(vec![
                ("name", Node::Str("x".into())),
                ("metadata", table(vec![("b", Node::Int(2))])),
            ])
        );
    }

    #[test]
    fn removing_what_is_not_there_is_a_miss_with_its_layer() {
        let (r, m) = run_misses(
            tools("Bash(git:*) Read"),
            json!({
                "allowed-tools": {"remove": ["Bash", "Read"], "layer": "repo override (o.toml)"},
                "model": {"remove": true, "layer": "machine override (m.toml)"},
            }),
        );
        assert_eq!(
            m,
            vec![
                Miss {
                    layer: Some("repo override (o.toml)".into()),
                    key: "allowed-tools".into(),
                    item: Some("Bash".into())
                },
                Miss {
                    layer: Some("machine override (m.toml)".into()),
                    key: "model".into(),
                    item: None
                },
            ]
        );
        // The rest of the edit still ran on the copy it was given; the caller drops it.
        assert_eq!(
            r,
            table(vec![("allowed-tools", Node::Str("Bash(git:*)".into()))])
        );
    }

    #[test]
    fn edits_of_several_layers_apply_in_order() {
        let r = run(
            tools("Bash Write Read"),
            json!({"allowed-tools": [{"remove": ["Bash"], "layer": "a"}, {"remove": ["Write"], "layer": "b"}]}),
        );
        assert_eq!(r, tools("Read"));
        // The second layer sees what the first left: removing again is a miss.
        let (_, m) = run_misses(
            tools("Bash Read"),
            json!({"allowed-tools": [{"remove": ["Bash"], "layer": "a"}, {"remove": ["Bash"], "layer": "b"}]}),
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].layer.as_deref(), Some("b"));
    }

    #[test]
    fn the_delete_marker_still_deletes() {
        // `__dots_delete__` is a value, stripped later by the render; apply passes it through.
        let r = run(
            table(vec![("model", Node::Str("opus".into()))]),
            json!({"model": "__dots_delete__"}),
        );
        assert_eq!(
            r,
            table(vec![("model", Node::Str("__dots_delete__".into()))])
        );
    }

    #[test]
    fn a_value_from_a_lower_layer_is_set_then_edited() {
        let seq =
            |set: Value, edit: Value| json!({"allowed-tools": [{"set": set, "layer": "a"}, edit]});
        // The lower layer's string replaces SKILL.md's own, then the edit runs on it.
        let r = run(
            tools("Write"),
            seq(
                json!("Bash Read"),
                json!({"remove": ["Bash"], "layer": "b"}),
            ),
        );
        assert_eq!(r, tools("Read"));
        // A list is checked like any other: removing what it lacks is a miss naming the layer.
        let (_, m) = run_misses(
            tools("Write"),
            seq(
                json!(["Bash", "Read"]),
                json!({"remove": ["Nope"], "layer": "b"}),
            ),
        );
        assert_eq!(m.len(), 1);
        assert_eq!(
            (m[0].layer.as_deref(), m[0].item.as_deref()),
            (Some("b"), Some("Nope"))
        );
        // A key the lower layer set is there to be removed, whether or not SKILL.md has it.
        for base in [
            table(vec![]),
            table(vec![("model", Node::Str("opus".into()))]),
        ] {
            let (r, m) = run_misses(base, json!({"model": [{"set": "x"}, {"remove": true}]}));
            assert!(m.is_empty(), "{m:?}");
            assert_eq!(r, table(vec![]));
        }
        // A table set by a lower layer merges into SKILL.md's table.
        let b = table(vec![("meta", table(vec![("a", Node::Int(1))]))]);
        let r = run(b, json!({"meta": [{"set": {"b": 2}}, {"remove": true}]}));
        assert_eq!(r, table(vec![]));
        let b = table(vec![("meta", table(vec![("a", Node::Int(1))]))]);
        let r = run(b, json!({"meta": [{"set": {"b": 2}}, {"add": ["x"]}]}));
        assert_eq!(r, table(vec![("meta", strs(&["x"]))]));
    }
}
