//! A `when` condition in plain language, and its verdict on this machine. The one phrasing
//! function shared by `status`, `facts` and anything else that explains why something does or
//! does not apply here (spec `status-inventory`, "Condition verdicts in plain language").
//!
//! The sentence describes the condition, not the outcome: `only on machines tagged remote (this
//! machine: work, gui)` is the text whether the verdict is true or false. Pure functions over
//! the parsed tree, so the wording is unit-tested without a repo.

use std::collections::BTreeSet;

use dots_facts::{Condition, EvalCtx, Key, Node, Op};
use serde_json::{Value, json};

use crate::context::RepoCtx;

/// One requirement of a condition. Tags are kept apart so `tag = "a"` and `tag = "b"` read as
/// `on machines tagged a or b`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Tag(String),
    Text(String),
}

/// A conjunction: everything in `pos` holds, nothing in `neg` does.
#[derive(Debug, Default)]
struct Piece {
    pos: Vec<Item>,
    neg: Vec<Item>,
}

impl Piece {
    fn extend(&mut self, other: Piece) {
        self.pos.extend(other.pos);
        self.neg.extend(other.neg);
    }
}

fn platform_name(v: &str) -> String {
    match v {
        "macos" => "macOS".into(),
        "linux" => "Linux".into(),
        "windows" => "Windows".into(),
        other => other.to_string(),
    }
}

fn join_items(items: &[Item], joiner: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut tags: Vec<&str> = Vec::new();
    let flush = |tags: &mut Vec<&str>, out: &mut Vec<String>| {
        if !tags.is_empty() {
            out.push(format!("on machines tagged {}", tags.join(joiner)));
            tags.clear();
        }
    };
    for it in items {
        match it {
            Item::Tag(t) => tags.push(t),
            Item::Text(s) => {
                flush(&mut tags, &mut out);
                out.push(s.clone());
            }
        }
    }
    flush(&mut tags, &mut out);
    out.join(joiner)
}

fn comparison(name: &str, op: Op, value: &str) -> String {
    match op {
        Op::Eq => format!("when {name} is {value}"),
        Op::Ne => format!("when {name} is not {value}"),
        Op::Lt => format!("when {name} is below {value}"),
        Op::Le => format!("when {name} is at most {value}"),
        Op::Gt => format!("when {name} is above {value}"),
        Op::Ge => format!("when {name} is at least {value}"),
    }
}

fn key_name(k: &Key) -> String {
    match k {
        Key::Fact(n) => n.clone(),
        Key::Provider(id) => format!("the {id} provider"),
        Key::Tag => "tag".into(),
        Key::Platform => "platform".into(),
        Key::Setting(r) => match &r.package {
            Some(p) => format!("the {p} setting {}", r.key),
            None => format!("the setting {}", r.key),
        },
    }
}

fn opposite(op: Op) -> Op {
    match op {
        Op::Eq => Op::Ne,
        Op::Ne => Op::Eq,
        Op::Lt => Op::Ge,
        Op::Le => Op::Gt,
        Op::Gt => Op::Le,
        Op::Ge => Op::Lt,
    }
}

/// A leaf as written (`holds`) or negated.
fn leaf(node: &Node, holds: bool) -> Piece {
    let mut p = Piece::default();
    let mut put = |item: Item, positive: bool| {
        if positive {
            p.pos.push(item);
        } else {
            p.neg.push(item);
        }
    };
    match node {
        Node::Bare(key, _) => {
            let text = match key {
                Key::Provider(id) if holds => format!("when the {id} provider is available"),
                Key::Provider(id) => format!("when the {id} provider is not available"),
                k => format!("when {} is {}", key_name(k), holds),
            };
            put(Item::Text(text), true);
        }
        Node::Cmp { key, op, lit, .. } => {
            let v = lit.text();
            // The set-like keys: `!=` is "not on ...".
            let set_like =
                matches!(key, Key::Tag | Key::Platform) || matches!(key, Key::Fact(n) if n == "os");
            if set_like {
                let holds = if *op == Op::Ne { !holds } else { holds };
                let item = match key {
                    Key::Tag => Item::Tag(v),
                    _ => Item::Text(format!("on {}", platform_name(&v))),
                };
                put(item, holds);
            } else {
                // A negated comparison reads best as its opposite.
                let op = if holds { *op } else { opposite(*op) };
                put(Item::Text(comparison(&key_name(key), op, &v)), true);
            }
        }
        _ => {}
    }
    p
}

/// Everything of a piece as one phrase: `on Linux and not on machines tagged work`.
fn inline(p: &Piece) -> String {
    let mut parts = vec![join_items(&p.pos, " and ")];
    if !p.neg.is_empty() {
        parts.push(format!("not {}", join_items(&p.neg, " or ")));
    }
    parts.retain(|s| !s.is_empty());
    parts.join(" and ")
}

/// The node as written (`holds`) or its negation.
fn piece(node: &Node, holds: bool) -> Piece {
    match node {
        Node::Const(b) => Piece {
            pos: vec![Item::Text(
                if *b == holds { "always" } else { "never" }.into(),
            )],
            neg: vec![],
        },
        Node::Not(inner) => piece(inner, !holds),
        Node::All(v) if holds => {
            let mut out = Piece::default();
            for c in v {
                out.extend(piece(c, true));
            }
            out
        }
        // not(any(a, b)) is "not a and not b".
        Node::Any(v) if !holds => {
            let mut out = Piece::default();
            for c in v {
                out.extend(piece(c, false));
            }
            out
        }
        Node::Any(v) => {
            let kids: Vec<Piece> = v.iter().map(|c| piece(c, true)).collect();
            // Single leaves merge, so tags read `tagged dell or thinkpad`.
            let text = if kids.iter().all(|k| k.neg.is_empty() && k.pos.len() == 1) {
                let items: Vec<Item> = kids.iter().flat_map(|k| k.pos.clone()).collect();
                join_items(&items, " or ")
            } else {
                let many = kids.len() > 1;
                kids.iter()
                    .map(|k| {
                        let s = inline(k);
                        if many && s.contains(" and ") {
                            format!("({s})")
                        } else {
                            s
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" or ")
            };
            Piece {
                pos: vec![Item::Text(text)],
                neg: vec![],
            }
        }
        // not(all(a, b)): at least one fails.
        Node::All(v) => {
            let text = v
                .iter()
                .map(|c| inline(&piece(c, true)))
                .collect::<Vec<_>>()
                .join(" and ");
            Piece {
                pos: vec![],
                neg: vec![Item::Text(format!("({text})"))],
            }
        }
        _ => leaf(node, holds),
    }
}

fn reads_tags(node: &Node) -> bool {
    match node {
        Node::All(v) | Node::Any(v) => v.iter().any(reads_tags),
        Node::Not(c) => reads_tags(c),
        Node::Cmp { key, .. } => matches!(key, Key::Tag),
        _ => false,
    }
}

/// The plain-language sentence for a condition, e.g. `only on machines tagged remote (this
/// machine: work, gui)`. `machine_tags` are the tags active here, named when the condition
/// reads tags.
pub fn phrase(cond: &Condition, machine_tags: &[String]) -> String {
    let root = cond.root();
    match root {
        Node::Const(true) => return "always applies".into(),
        Node::Const(false) => return "never applies".into(),
        _ => {}
    }
    let p = piece(root, true);
    let mut parts: Vec<String> = Vec::new();
    if !p.pos.is_empty() {
        parts.push(format!("only {}", join_items(&p.pos, " and ")));
    }
    if !p.neg.is_empty() {
        parts.push(format!("not {}", join_items(&p.neg, " or ")));
    }
    let mut text = parts.join(", ");
    if reads_tags(root) {
        let here = if machine_tags.is_empty() {
            "no tags".to_string()
        } else {
            machine_tags.join(", ")
        };
        text.push_str(&format!(" (this machine: {here})"));
    }
    text
}

/// Expression, verdict and sentence for one `when` on this machine:
/// `{ "expr", "applies", "text" }`. A condition that cannot be read or evaluated (lint reports
/// it) applies, as it does everywhere else, and its text says so.
pub fn verdict(rc: &RepoCtx, when: &str) -> Value {
    let tags: BTreeSet<String> = rc.m.machine.tags.iter().cloned().collect();
    let declared: BTreeSet<String> = rc.repo.manifest.tags.keys().cloned().collect();
    let (applies, text) = match Condition::parse(when) {
        Ok(c) => {
            let applies = c
                .eval(&EvalCtx {
                    facts: &rc.m.facts,
                    chain: &rc.chain,
                    tags: &tags,
                    declared_tags: &declared,
                    settings: &dots_facts::NoSettings,
                })
                .unwrap_or(true);
            (applies, phrase(&c, &rc.m.machine.tags))
        }
        Err(e) => (true, format!("the condition cannot be read ({e})")),
    };
    json!({ "expr": when, "applies": applies, "text": text })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(src: &str, tags: &[&str]) -> String {
        let tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
        phrase(&Condition::parse(src).unwrap(), &tags)
    }

    #[test]
    fn tags() {
        assert_eq!(
            say(r#"tag = "remote""#, &["work", "gui"]),
            "only on machines tagged remote (this machine: work, gui)"
        );
        assert_eq!(
            say(r#"tag = "remote""#, &[]),
            "only on machines tagged remote (this machine: no tags)"
        );
        assert_eq!(
            say(r#"any(tag = "dell", tag = "thinkpad")"#, &["dell"]),
            "only on machines tagged dell or thinkpad (this machine: dell)"
        );
    }

    #[test]
    fn systems() {
        assert_eq!(say(r#"os = "linux""#, &[]), "only on Linux");
        assert_eq!(say(r#"os = "macos""#, &[]), "only on macOS");
        assert_eq!(say(r#"platform = "debian""#, &[]), "only on debian");
        assert_eq!(say(r#"os != "windows""#, &[]), "not on Windows");
    }

    #[test]
    fn negations() {
        assert_eq!(
            say(r#"not(tag = "work")"#, &["gui"]),
            "not on machines tagged work (this machine: gui)"
        );
        assert_eq!(say(r#"not(os = "windows")"#, &[]), "not on Windows");
        assert_eq!(say("not(gui)", &[]), "only when gui is false");
        assert_eq!(
            say(r#"not(any(tag = "a", tag = "b"))"#, &[]),
            "not on machines tagged a or b (this machine: no tags)"
        );
    }

    #[test]
    fn facts() {
        assert_eq!(say("gui", &[]), "only when gui is true");
        assert_eq!(say("gui = false", &[]), "only when gui is false");
        assert_eq!(
            say(r#"distro_version >= "24.04""#, &[]),
            "only when distro_version is at least 24.04"
        );
        assert_eq!(
            say(r#"distro = "ubuntu""#, &[]),
            "only when distro is ubuntu"
        );
        assert_eq!(
            say("provider.brew", &[]),
            "only when the brew provider is available"
        );
    }

    #[test]
    fn combinations() {
        assert_eq!(
            say(r#"all(os = "linux", gui)"#, &[]),
            "only on Linux and when gui is true"
        );
        assert_eq!(
            say(
                r#"all(os = "linux", any(tag = "dell", tag = "thinkpad"))"#,
                &[]
            ),
            "only on Linux and on machines tagged dell or thinkpad (this machine: no tags)"
        );
        assert_eq!(
            say(r#"any(os = "linux", os = "macos")"#, &[]),
            "only on Linux or on macOS"
        );
        assert_eq!(
            say(r#"all(os = "linux", not(tag = "work"))"#, &["work"]),
            "only on Linux, not on machines tagged work (this machine: work)"
        );
        assert_eq!(
            say(r#"any(all(os = "linux", gui), os = "macos")"#, &[]),
            "only (on Linux and when gui is true) or on macOS"
        );
    }

    #[test]
    fn constants() {
        assert_eq!(say("true", &[]), "always applies");
        assert_eq!(say("false", &[]), "never applies");
    }
}
