//! Frontmatter overrides of a markdown file (an agent skill's `SKILL.md`).
//!
//! The overrides are deep-merged over the file's own frontmatter with the one merge grammar:
//! a scalar replaces, a table merges key by key, a list replaces, and a table whose only keys
//! are `add`, `remove` and `prepend` edits the list that is there (`allowed-tools = { remove =
//! ["Bash"] }`). Keys the overrides do not mention pass through untouched.

use serde_json::{Map, Value};

use crate::merge::Node;
use crate::structured::json_to_node;

fn is_edit(m: &Map<String, Value>) -> bool {
    !m.is_empty()
        && m.keys()
            .all(|k| matches!(k.as_str(), "add" | "remove" | "prepend"))
}

fn list(m: &Map<String, Value>, k: &str) -> Vec<Node> {
    match m.get(k) {
        Some(Value::Array(a)) => a.iter().map(json_to_node).collect(),
        _ => Vec::new(),
    }
}

/// `Bash(git add:*), Read` into its items: commas inside parentheses do not split.
fn split_csv(s: &str) -> Vec<Node> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth <= 0 => {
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
        .collect()
}

fn edit(base: &mut Node, m: &Map<String, Value>) {
    // `allowed-tools: Bash, Read` is a comma-separated string in many skills: edit it as a
    // list and write it back the same way.
    let csv = matches!(base, Node::Str(_));
    let mut items = match &*base {
        Node::Array(a) => a.clone(),
        Node::Str(s) => split_csv(s),
        _ => Vec::new(),
    };
    for r in list(m, "remove") {
        items.retain(|e| *e != r);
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
    *base = if csv {
        Node::Str(
            items
                .iter()
                .map(|n| match n {
                    Node::Str(s) => s.clone(),
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    } else {
        Node::Array(items)
    };
}

/// Merge `over` into `base` (a frontmatter table).
pub(crate) fn apply(base: &mut Node, over: &Map<String, Value>) {
    let Node::Table(t) = base else {
        *base = Node::Table(Default::default());
        return apply(base, over);
    };
    for (k, v) in over {
        match v {
            Value::Object(m) if is_edit(m) => {
                let slot = t.entry(k.clone()).or_insert(Node::Array(Vec::new()));
                edit(slot, m);
            }
            Value::Object(m) => match t.get_mut(k) {
                Some(slot @ Node::Table(_)) => apply(slot, m),
                _ => {
                    let mut fresh = Node::Table(Default::default());
                    apply(&mut fresh, m);
                    t.insert(k.clone(), fresh);
                }
            },
            other => {
                t.insert(k.clone(), json_to_node(other));
            }
        }
    }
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
}
