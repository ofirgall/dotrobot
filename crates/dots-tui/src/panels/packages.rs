//! Packages: the inventory from `status --all`, and a package's details from `status <pkg>`,
//! `why <pkg>` and `config list`.

use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading, needs_attention, status_all, urgency};
use crate::keymap::Action;
use crate::loader::Argv;
use crate::model::{Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::{Tok, arrow};
use crate::util::{arr, opt, plural, s, scalar, short_version};

pub struct Packages;

impl Panel for Packages {
    fn view(&self) -> ViewId {
        ViewId::Packages
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::Packages) | Node::Package(_))
    }

    fn queries(&self, node: &Node) -> Vec<Argv> {
        match node {
            Node::Package(name) => vec![
                status_all(),
                argv(&["status", name]),
                argv(&["why", name]),
                argv(&["config", "list"]),
                super::show_argv(name),
            ],
            _ => vec![status_all()],
        }
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        match node {
            Node::Package(name) => package(name, cx),
            _ => list(cx),
        }
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&status_all()) {
            Data::Ready(d, _) => items(d, "packages")
                .filter(|i| needs_attention(s(i, "state")))
                .count(),
            _ => 0,
        }
    }
}

pub fn items<'a>(data: &'a Value, area: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    arr(data, "items")
        .iter()
        .filter(move |i| s(i, "area") == area)
}

/// `0.9.6 → 0.10.2`, the installed version, or the detail.
fn version_text(i: &Value, ascii: bool) -> String {
    let have = opt(i, "have").map(short_version);
    let latest = opt(i, "latest").map(short_version);
    match (s(i, "state"), have, latest) {
        ("outdated", Some(h), Some(l)) => format!("{h} {} {l}", arrow(ascii)),
        (_, _, _) if !s(i, "detail").is_empty() && s(i, "state") != "ok" => {
            s(i, "detail").to_string()
        }
        (_, Some(h), _) => h.to_string(),
        _ => s(i, "detail").to_string(),
    }
}

fn package_actions(name: &str, state: &str) -> Vec<RowAction> {
    let mut v = Vec::new();
    if state == "outdated" {
        v.push(RowAction::new(Some(Action::Upgrade), "Upgrade", &["upgrade", name]).terminal());
    }
    v.push(RowAction::new(Some(Action::Apply), "Apply this package", &["apply", name]).terminal());
    v
}

pub fn package_row(i: &Value, cx: &Ctx) -> Row {
    let name = s(i, "name");
    let state = s(i, "state");
    let mut row = Row::new(
        name,
        vec![
            cx.state_word(state),
            Span::accent(name),
            Span::muted(s(i, "provider")),
            Span::muted(version_text(i, cx.ascii)),
        ],
    );
    if state == "unmanaged" || state == "orphan" {
        row = row.preview(vec![
            Line::new(vec![Span::accent(name).bold()]),
            Line::blank(),
            Line::plain(format!(
                "Installed by {}, but no package in the repo declares it.",
                if s(i, "provider").is_empty() {
                    "a provider"
                } else {
                    s(i, "provider")
                }
            )),
        ]);
    } else {
        row = row.target(Node::Package(name.to_string()));
        for a in package_actions(name, state) {
            row = row.action(a);
        }
    }
    if matches!(state, "n/a" | "excluded") {
        row = row.dim();
    }
    row
}

fn list(cx: &Ctx) -> Pane {
    let title = "Packages";
    let data = match cx.data(&status_all()) {
        Data::Loading => return loading(title, "the inventory"),
        Data::Failed(lines, _) => return failed(title, lines),
        Data::Ready(d, _) => d,
    };
    let mut all: Vec<&Value> = items(data, "packages").collect();
    all.sort_by_key(|i| (urgency(s(i, "state")), s(i, "name")));
    let mut attention = Section::new("Needs attention");
    let mut ok = Section::new("Up to date");
    let mut na = Section::new("Not on this machine");
    let mut unmanaged = Section::new("Installed, not in the repo");
    for i in all {
        let row = package_row(i, cx);
        match s(i, "state") {
            "ok" => ok.push(row),
            "n/a" | "excluded" => na.push(row),
            "unmanaged" | "orphan" => unmanaged.push(row),
            _ => attention.push(row),
        }
    }
    let n_attention = attention.rows.len();
    let total = data
        .get("counts")
        .and_then(|c| c.get("packages"))
        .and_then(Value::as_object)
        .map_or(0, |m| {
            m.values().filter_map(Value::as_u64).sum::<u64>() as usize
        });
    let headline = if n_attention == 0 {
        Line::new(vec![Span::new("All packages are up to date", Tok::Ok)])
    } else {
        Line::new(vec![Span::new(
            format!(
                "{} attention",
                plural(n_attention, "package needs", "packages need")
            ),
            Tok::Warn,
        )])
    };
    for sec in [&mut attention, &mut ok, &mut na, &mut unmanaged] {
        let n = sec.rows.len();
        sec.summary = vec![Span::muted(n.to_string())];
    }
    Pane::new(title)
        .line(headline)
        .line(Line::muted(format!(
            "{} in the inventory",
            plural(total, "package", "packages")
        )))
        .section(attention)
        .section(ok)
        .section(na)
        .section(unmanaged)
}

fn package(name: &str, cx: &Ctx) -> Pane {
    let summary = match cx.data(&status_all()) {
        Data::Ready(d, _) => items(d, "packages").find(|i| s(i, "name") == name).cloned(),
        _ => None,
    };
    let deep = match cx.data(&argv(&["status", name])) {
        Data::Ready(d, _) => Some(d),
        Data::Failed(lines, _) => {
            // An unknown package (or a broken repo): say so instead of the details.
            if summary.is_none() {
                return failed(name, lines);
            }
            None
        }
        Data::Loading => None,
    };
    if deep.is_none() && summary.is_none() {
        return loading(name, &format!("`status {name}`"));
    }
    let state = deep
        .map(|d| s(d, "state"))
        .filter(|s| !s.is_empty())
        .or(summary.as_ref().map(|i| s(i, "state")))
        .unwrap_or("unknown")
        .to_string();
    let mut pane = Pane::new(name);
    let mut head = vec![Span::accent(name).bold()];
    if let Some(d) = deep.and_then(|d| opt(d, "description")) {
        head.push(Span::plain(format!("  {d}")));
    }
    pane.headline.push(Line::new(head));
    let detail = deep
        .and_then(|d| opt(d, "detail"))
        .or(summary.as_ref().and_then(|i| opt(i, "detail")));
    let mut state_line = vec![cx.state_word(&state)];
    if let Some(d) = detail {
        state_line.push(Span::muted(format!("  {d}")));
    }
    pane.headline.push(Line::new(state_line));
    if let Some(i) = &summary {
        for h in arr(i, "hints") {
            pane.headline.push(Line::new(vec![
                Span::hint(format!("{} ", arrow(cx.ascii))),
                Span::hint(scalar(h)),
            ]));
        }
    }
    pane.actions = package_actions(name, &state);
    if let Some(rel) = super::definition_file(cx, name)
        && let Some(e) = super::edit_action(cx, &rel, &format!("Edit {rel}"))
    {
        pane.actions.push(e);
    }

    // Why it's here.
    let mut why = Section::new("Why it's here");
    if let Data::Ready(w, _) = cx.data(&argv(&["why", name])) {
        for (n, p) in arr(w, "paths").iter().enumerate() {
            let active = p.get("active").and_then(Value::as_bool).unwrap_or(false);
            let bundle = arr(p, "steps")
                .iter()
                .find(|st| s(st, "kind") == "bundle")
                .map(|st| s(st, "name").to_string());
            let mut row = Row::new(
                format!("path-{n}"),
                vec![
                    if active {
                        Span::new("active", Tok::Ok)
                    } else {
                        Span::muted("inactive")
                    },
                    Span::plain(s(p, "text")),
                ],
            );
            if let Some(b) = bundle {
                row = row.target(Node::Bundle(b));
            }
            why.push(row);
        }
        if why.rows.is_empty() {
            why = why.line(Line::muted(format!("Not included ({})", s(w, "status"))));
        }
    } else if let Some(d) = deep.and_then(|d| opt(d, "inclusion")) {
        why = why.line(Line::plain(d));
    }
    pane.push_section(why);

    // Conditions: verdicts on this machine (from the inclusion paths).
    let mut conditions = Section::new("Conditions");
    if let Some(cs) = deep
        .and_then(|d| d.get("conditions"))
        .and_then(Value::as_array)
    {
        // `status <pkg>`: every condition on the package, with its verdict here.
        for (n, c) in cs.iter().enumerate() {
            let applies = c.get("applies").and_then(Value::as_bool).unwrap_or(false);
            let text = opt(c, "text")
                .map(str::to_string)
                .unwrap_or_else(|| format!("only when {}", s(c, "expr")));
            conditions.push(condition_row(n, applies, &text, s(c, "from"), cx));
        }
    } else if let Data::Ready(w, _) = cx.data(&argv(&["why", name])) {
        for (n, c) in arr(w, "paths")
            .iter()
            .flat_map(|p| arr(p, "conditions"))
            .enumerate()
        {
            let result = c.get("result").and_then(Value::as_bool).unwrap_or(false);
            let text = opt(c, "text")
                .map(str::to_string)
                .unwrap_or_else(|| format!("only when {}", s(c, "when")));
            conditions.push(condition_row(n, result, &text, s(c, "on"), cx));
        }
        if let Some(c) = opt(w, "condition") {
            conditions = conditions.line(Line::plain(format!("Only when {c}")));
        }
    }
    pane.push_section(conditions);

    if let Some(d) = deep {
        // Provider choice.
        // (A package of files only has no provider to choose, and no versions.)
        let provider = d.get("provider").filter(|p| !p.is_null()).filter(|p| {
            p.get("chosen").is_some_and(|c| !c.is_null()) || !arr(p, "candidates").is_empty()
        });
        if let Some(p) = provider {
            let chosen = p.get("chosen").map(|c| s(c, "id")).unwrap_or("");
            let mut sec = Section::new("Provider").summary(vec![Span::accent(chosen)]);
            match opt(p, "ranking") {
                Some(r) if r.starts_with("no ") => {
                    sec = sec.line(Line::muted(format!(
                        "Chosen without a priority list ({r} applies)"
                    )))
                }
                Some(r) => sec = sec.line(Line::muted(format!("Chosen by the {r}"))),
                None => {}
            }
            for c in arr(p, "candidates") {
                let outcome = s(c, "outcome");
                let mut row = Row::new(
                    format!("provider-{}", s(c, "id")),
                    vec![
                        if outcome == "chosen" {
                            Span::new(outcome, Tok::Ok)
                        } else {
                            Span::muted(outcome)
                        },
                        Span::plain(s(c, "id")),
                        Span::muted(
                            opt(c, "reason")
                                .map(str::to_string)
                                .or_else(|| opt(c, "installed").map(|v| format!("installed {v}")))
                                .unwrap_or_default(),
                        ),
                    ],
                );
                if outcome != "chosen" {
                    row = row.dim();
                }
                sec.push(row);
            }
            pane.push_section(sec);
        }

        // Versions.
        if let Some(v) = d.get("versions").filter(|v| {
            provider.is_some()
                || ["installed", "locked", "latest"]
                    .iter()
                    .any(|k| opt(v, k).is_some())
        }) {
            let mut sec = Section::new("Versions");
            for k in ["wanted", "installed", "locked", "latest"] {
                let val = opt(v, k).unwrap_or("-");
                sec.push(Row::new(
                    format!("version-{k}"),
                    vec![Span::muted(k), Span::plain(val)],
                ));
            }
            pane.push_section(sec);
        }
    }

    // Configuration, with where each value was set.
    if let Data::Ready(c, _) = cx.data(&argv(&["config", "list"])) {
        let mut sec = Section::new("Configuration");
        for st in arr(c, "settings")
            .iter()
            .filter(|st| s(st, "package") == name)
        {
            let scope = opt(st, "scope");
            let value = st.get("value").map(scalar).unwrap_or_default();
            sec.push(Row::new(
                format!("setting-{}", s(st, "key")),
                vec![
                    Span::accent(s(st, "key")),
                    Span::plain(if value.is_empty() { "-".into() } else { value }),
                    Span::muted(match scope {
                        Some("machine") => "set in machine.toml".to_string(),
                        Some("profile") => "set in this machine's profile".to_string(),
                        Some("repo") => "set in the repo".to_string(),
                        Some("bundle") => "set by a bundle".to_string(),
                        Some("upstream") => "set by an upstream source".to_string(),
                        Some("default") | None => "default".to_string(),
                        Some(other) => format!("set in {other}"),
                    }),
                ],
            ));
        }
        pane.push_section(sec);
    }

    if let Some(d) = deep {
        // Depends on / needed by (once `status <pkg>` reports them).
        let mut deps = Section::new("Depends on");
        for (n, dep) in arr(d, "depends_on").iter().enumerate() {
            let dn = opt(dep, "name").or(opt(dep, "package")).unwrap_or("");
            deps.push(
                Row::new(
                    format!("dep-{n}-{dn}"),
                    vec![
                        cx.state_word(opt(dep, "state").unwrap_or("unknown")),
                        Span::accent(dn),
                        Span::muted(s(dep, "constraint")),
                    ],
                )
                .target(Node::Package(dn.to_string())),
            );
        }
        pane.push_section(deps);
        let needed = d.get("needed_by").cloned().unwrap_or(Value::Null);
        let mut by_pkg = Section::new("Needed by packages");
        for (n, p) in arr(&needed, "packages").iter().enumerate() {
            let pn = name_of(p);
            by_pkg.push(
                Row::new(
                    format!("needed-pkg-{n}-{pn}"),
                    vec![Span::accent(pn.clone()), Span::muted(s(p, "constraint"))],
                )
                .target(Node::Package(pn)),
            );
        }
        pane.push_section(by_pkg);
        let mut by_bundle = Section::new("Needed by bundles");
        for (n, b) in arr(&needed, "bundles").iter().enumerate() {
            let bn = name_of(b);
            by_bundle.push(
                Row::new(
                    format!("needed-bundle-{n}-{bn}"),
                    vec![Span::accent(bn.clone())],
                )
                .target(Node::Bundle(bn)),
            );
        }
        pane.push_section(by_bundle);

        // Files and todos.
        let mut files = Section::new("Files");
        for f in arr(d, "files") {
            files.push(
                Row::new(
                    format!("file-{}", s(f, "name")),
                    vec![
                        cx.state_word(s(f, "state")),
                        Span::plain(s(f, "name")),
                        Span::muted(s(f, "provider")),
                    ],
                )
                .target(Node::File(s(f, "name").to_string())),
            );
        }
        pane.push_section(files);
        let mut todos = Section::new("Todo");
        for t in arr(d, "todos") {
            todos.push(
                Row::new(
                    format!("todo-{}", s(t, "name")),
                    vec![cx.state_word(s(t, "state")), Span::plain(s(t, "detail"))],
                )
                .target(Node::Todo(s(t, "name").to_string())),
            );
        }
        pane.push_section(todos);

        let mut hist = Section::new("History");
        for (n, h) in arr(d, "history").iter().enumerate() {
            let mut row = Row::new(
                format!("hist-{n}"),
                vec![
                    Span::muted(cx.ago(s(h, "ts"))),
                    Span::plain(s(h, "op")),
                    Span::muted(s(h, "to")),
                ],
            );
            if let Some(run) = opt(h, "run") {
                row = row.target(Node::Run(run.to_string()));
            }
            hist.push(row);
        }
        pane.push_section(hist);
    } else {
        pane.headline.push(Line::muted("Loading the details…"));
    }
    pane
}

/// `✓ only when gui is true — this machine: yes   (from the package)`: the verdict as a
/// symbol, the condition as a sentence, and where it was written.
pub fn condition_row(n: usize, applies: bool, text: &str, from: &str, cx: &Ctx) -> Row {
    let (sym, tok) = if applies {
        (if cx.ascii { "+" } else { "✓" }, Tok::Ok)
    } else {
        (if cx.ascii { "x" } else { "✗" }, Tok::Err)
    };
    let mut tail = Vec::new();
    // Tag conditions already say what this machine has.
    if !text.contains("(this machine:") {
        tail.push(Span::muted(format!(
            " — this machine: {}",
            if applies { "yes" } else { "no" }
        )));
    }
    let from = match from {
        "" => String::new(),
        "package" => "(from the package)".to_string(),
        f if f.starts_with("bundle ") => format!("(from {f})"),
        f => format!("(from {f})"),
    };
    if !from.is_empty() {
        // Kept on one line when the row wraps.
        tail.push(Span::muted(format!("   {}", from.replace(' ', "\u{a0}"))));
    }
    Row::new(
        format!("cond-{n}"),
        vec![Span::new(sym, tok), Span::plain(text)],
    )
    .tail(tail)
}

/// An entry that is either `"name"` or `{ "name": ... }`.
fn name_of(v: &Value) -> String {
    v.as_str()
        .map(str::to_string)
        .or_else(|| opt(v, "name").map(str::to_string))
        .or_else(|| opt(v, "package").map(str::to_string))
        .unwrap_or_default()
}
