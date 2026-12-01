//! Home: the answer first ("All good" or "N things need attention"), then problems, updates,
//! todos, files and one count line of what is ok. Empty sections are left out.

use serde_json::Value;

use super::history::{last_run_failures, log_argv};
use super::packages::items;
use super::sources::sources_argv;
use super::{Ctx, Data, Panel, argv, error_lines, needs_attention, sentence, status_all, urgency};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::{Tok, arrow, callout, state_symbol};
use crate::util::{arr, num, opt, plural, s};

pub struct Home;

fn doctor() -> Vec<String> {
    argv(&["doctor"])
}

fn lint_argv() -> Vec<String> {
    argv(&["lint"])
}

/// A load or lint error: the sentence, then its file and line.
fn error_row(key: String, d: &dots_core::Diagnostic, cx: &Ctx) -> Row {
    let loc = d
        .provenance
        .iter()
        .find_map(|p| {
            p.file.as_ref().map(|f| match p.line {
                Some(l) => format!("{f}:{l}"),
                None => f.clone(),
            })
        })
        .unwrap_or_default();
    let one = dots_core::Report {
        errors: vec![d.clone()],
        ..dots_core::Report::ok("status", Value::Null)
    };
    Row::new(
        key,
        vec![
            cx.state(dots_core::State::Failed),
            Span::plain(sentence(&d.message)),
            Span::muted(loc),
        ],
    )
    .preview(error_lines(&one, cx.ascii))
}

impl Panel for Home {
    fn view(&self) -> ViewId {
        ViewId::Home
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![
            status_all(),
            doctor(),
            log_argv(),
            lint_argv(),
            sources_argv(),
        ]
    }

    fn pane(&self, _node: &Node, cx: &Ctx) -> Pane {
        home(cx)
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&status_all()) {
            // The same number as the headline: status's count plus the problems found here.
            Data::Ready(d, _) => {
                let problems = home(cx)
                    .sections
                    .iter()
                    .find(|s| s.title == "Problems")
                    .map_or(0, |s| s.rows.len());
                num(d, "attention") as usize + problems
            }
            Data::Failed(_, r) => r.errors.len(),
            Data::Loading => 0,
        }
    }
}

fn home(cx: &Ctx) -> Pane {
    let mut pane = Pane::new("Home");
    let status = cx.data(&status_all());
    let mut problems = Section::new("Problems");

    // Load errors (a broken repo still opens here).
    let data = match status {
        Data::Loading => {
            return super::loading("Home", "the status of this machine");
        }
        Data::Failed(_, r) => {
            for (n, d) in r.errors.iter().enumerate() {
                problems.push(error_row(format!("error-{n}"), d, cx));
            }
            None
        }
        Data::Ready(d, _) => Some(d),
    };

    // Lint errors (a repo that loads can still have them: a stale override).
    if data.is_some()
        && let Data::Ready(_, lint) = cx.data(&lint_argv())
    {
        for (n, d) in lint.errors.iter().enumerate() {
            let mut row = error_row(format!("lint-{n}"), d, cx);
            if d.code.ends_with("-override") {
                row = row.jump(ViewId::Overrides, None);
            }
            problems.push(row);
        }
    }

    // Failed steps of the last run.
    if let Data::Ready(log, _) = cx.data(&log_argv())
        && let Some((run, failures)) = last_run_failures(log)
    {
        for (n, f) in failures.iter().enumerate() {
            problems.push(
                Row::new(
                    format!("run-{run}-{n}"),
                    vec![
                        cx.state(dots_core::State::Failed),
                        Span::accent(s(f, "pkg")),
                        Span::muted(format!(
                            "{} {} failed in the last run",
                            s(f, "op"),
                            s(f, "to")
                        )),
                    ],
                )
                .target(Node::Run(run.clone()))
                .open_in(ViewId::History, Node::Run(run.clone())),
            );
        }
    }

    // Doctor failures.
    if let Data::Ready(doc, _) = cx.data(&doctor()) {
        for c in arr(doc, "checks") {
            for (n, f) in arr(c, "findings").iter().enumerate() {
                if s(f, "severity") != "error" && s(f, "severity") != "err" {
                    continue;
                }
                let mut preview = vec![Line::plain(format!(
                    "{} {}",
                    s(f, "subject"),
                    s(f, "message")
                ))];
                if let Some(fix) = opt(f, "fix") {
                    preview.push(Line::blank());
                    preview.push(Line::new(vec![
                        Span::hint(format!("{} ", arrow(cx.ascii))),
                        Span::hint(fix),
                    ]));
                }
                problems.push(
                    Row::new(
                        format!("doctor-{}-{n}", s(c, "id")),
                        vec![
                            cx.state(dots_core::State::Failed),
                            Span::accent(s(f, "subject")),
                            Span::plain(s(f, "message")),
                        ],
                    )
                    .preview(preview),
                );
            }
        }
    }

    let n_problems = problems.rows.len();
    let attention = data.map_or(0, |d| num(d, "attention") as usize) + n_problems;
    pane.headline.push(if attention == 0 {
        Line::new(vec![
            Span::new(
                format!("{} All good", state_symbol(dots_core::State::Ok, cx.ascii)),
                Tok::Ok,
            )
            .bold(),
        ])
    } else {
        Line::new(vec![
            Span::new(
                format!(
                    "{} {} attention",
                    callout(cx.ascii),
                    plural(attention, "thing needs", "things need")
                ),
                Tok::Warn,
            )
            .bold(),
        ])
    });
    if n_problems > 0 {
        problems.summary = vec![Span::new(n_problems.to_string(), Tok::Err)];
    }
    pane.push_section(problems);
    let Some(data) = data else {
        return pane;
    };

    // Packages and other things that need someone (updates have their own group).
    let mut pkgs: Vec<&Value> = items(data, "packages")
        .filter(|i| needs_attention(s(i, "state")) && s(i, "state") != "outdated")
        .collect();
    pkgs.sort_by_key(|i| (urgency(s(i, "state")), s(i, "name")));
    let mut others: Vec<&Value> = ["bins", "settings", "services"]
        .iter()
        .flat_map(|a| items(data, a))
        .filter(|i| needs_attention(s(i, "state")))
        .collect();
    others.sort_by_key(|i| (urgency(s(i, "state")), s(i, "area"), s(i, "name")));
    let mut sec = Section::new("Needs attention");
    let rows: Vec<Row> = pkgs
        .iter()
        .map(|i| super::packages::package_row(i, cx))
        .chain(others.iter().map(|i| other_row(i, cx)))
        .collect();
    let n = rows.len();
    capped(cx, &mut sec, rows, ViewId::Packages, None, "packages");
    if n > 0 {
        sec.summary = vec![Span::new(n.to_string(), Tok::Warn)];
    }
    pane.push_section(sec);

    // Updates.
    let mut updates = Section::new("Updates");
    let rows: Vec<Row> = items(data, "packages")
        .filter(|i| s(i, "state") == "outdated")
        .map(|i| super::packages::package_row(i, cx))
        .collect();
    let n = rows.len();
    capped(
        cx,
        &mut updates,
        rows,
        ViewId::Packages,
        Some("outdated"),
        "updates",
    );
    if n > 0 {
        updates.summary = vec![Span::new(n.to_string(), Tok::Warn)];
    }
    pane.push_section(updates);

    // Todos left.
    let mut todos = Section::new("Todo");
    let rows: Vec<Row> = items(data, "todos")
        .filter(|i| s(i, "state") == "pending")
        .map(|i| {
            Row::new(
                s(i, "name"),
                vec![
                    cx.state_word("pending"),
                    Span::plain(if s(i, "detail").is_empty() {
                        s(i, "name")
                    } else {
                        s(i, "detail")
                    }),
                    Span::accent(s(i, "package")),
                ],
            )
            .target(Node::Todo(s(i, "name").to_string()))
        })
        .collect();
    let n = rows.len();
    capped(cx, &mut todos, rows, ViewId::Todo, None, "todos");
    if n > 0 {
        todos.summary = vec![Span::new(n.to_string(), Tok::Warn)];
    }
    pane.push_section(todos);

    // Files that need attention.
    let mut files = Section::new("Files");
    let rows: Vec<Row> = items(data, "files")
        .filter(|i| needs_attention(s(i, "state")))
        .map(|i| super::files::file_row(i, cx))
        .collect();
    let n = rows.len();
    capped(cx, &mut files, rows, ViewId::Files, None, "files");
    if n > 0 {
        files.summary = vec![Span::new(n.to_string(), Tok::Warn)];
    }
    pane.push_section(files);

    // Bundles behind their source (only once `dots sources` exists).
    if let Data::Ready(src, _) = cx.data(&sources_argv()) {
        let mut sec = Section::new("Bundle updates");
        let rows: Vec<Row> = arr(src, "sources")
            .iter()
            .filter(|x| num(x, "behind") > 0)
            .map(|x| {
                let name = s(x, "name");
                Row::new(
                    format!("source:{name}"),
                    vec![
                        cx.state(dots_core::State::Outdated),
                        Span::accent(name),
                        Span::muted(behind_text(x)),
                    ],
                )
                .target(Node::Source(name.to_string()))
            })
            .collect();
        let n = rows.len();
        capped(cx, &mut sec, rows, ViewId::Sources, None, "sources");
        if n > 0 {
            sec.summary = vec![Span::new(n.to_string(), Tok::Warn)];
        }
        pane.push_section(sec);
    }

    // What is ok, in one line: under the headline when nothing else is shown.
    if let Some(line) = ok_line(data, cx) {
        if pane.sections.is_empty() {
            pane.headline.push(line);
        } else {
            pane.push_section(Section::new("Ok").line(line));
        }
    }
    pane
}

/// `3 commits behind · 2 changed · pull would stop`.
fn behind_text(x: &Value) -> String {
    let mut t = format!(
        "{} behind",
        plural(num(x, "behind") as usize, "commit", "commits")
    );
    let changed = num(x, "changed");
    if changed > 0 {
        t.push_str(&format!(" · {changed} changed"));
    }
    if !arr(x, "pull_blockers").is_empty() {
        t.push_str(" · pull would stop");
    }
    t
}

/// `✓ 12 packages · 30 files ok`, or `None` when nothing is ok yet.
fn ok_line(data: &Value, cx: &Ctx) -> Option<Line> {
    let counts = data.get("counts");
    let ok = |area: &str| {
        counts
            .and_then(|c| c.get(area))
            .and_then(|a| a.get("ok"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize
    };
    let parts: Vec<String> = [
        ("packages", "package", "packages"),
        ("files", "file", "files"),
        ("settings", "setting", "settings"),
        ("services", "service", "services"),
    ]
    .iter()
    .filter(|(a, _, _)| ok(a) > 0)
    .map(|(a, one, many)| plural(ok(a), one, many))
    .collect();
    (!parts.is_empty()).then(|| {
        Line::new(vec![
            Span::new(
                format!("{} ", state_symbol(dots_core::State::Ok, cx.ascii)),
                Tok::Ok,
            ),
            Span::muted(format!("{} ok", parts.join(" · "))),
        ])
    })
}

/// Rows a Home group shows before "and N more".
pub const GROUP_ROWS: usize = 6;

/// The first [`GROUP_ROWS`] rows, then a row that opens the full list in its view.
fn capped(
    cx: &Ctx,
    sec: &mut Section,
    rows: Vec<Row>,
    view: ViewId,
    filter: Option<&str>,
    key: &str,
) {
    let n = rows.len();
    for r in rows.into_iter().take(GROUP_ROWS) {
        sec.push(r);
    }
    if n > GROUP_ROWS {
        sec.push(
            Row::new(
                format!("more-{key}"),
                vec![Span::hint(format!(
                    "and {} more {} {}",
                    n - GROUP_ROWS,
                    arrow(cx.ascii),
                    view.title()
                ))],
            )
            .jump(view, filter),
        );
    }
}

/// A bin, setting or service that needs attention: what is wrong and what to run.
fn other_row(i: &Value, cx: &Ctx) -> Row {
    let area = s(i, "area");
    let kind = match area {
        "bins" => "command",
        "settings" => "setting",
        "services" => "service",
        a => a,
    };
    let mut preview = vec![
        Line::new(vec![
            Span::accent(s(i, "name")).bold(),
            Span::muted(format!("  {kind}")),
        ]),
        Line::new(vec![
            cx.state_word(s(i, "state")),
            Span::muted(format!("  {}", s(i, "detail"))),
        ]),
    ];
    if let Some(p) = opt(i, "package") {
        preview.push(Line::muted(format!("from the package {p}")));
    }
    for h in arr(i, "hints") {
        preview.push(Line::blank());
        preview.push(Line::new(vec![
            Span::hint(format!("{} ", arrow(cx.ascii))),
            Span::hint(crate::util::scalar(h)),
        ]));
    }
    Row::new(
        format!("{area}:{}", s(i, "name")),
        vec![
            cx.state_word(s(i, "state")),
            Span::accent(s(i, "name")),
            Span::muted(kind),
            Span::muted(s(i, "detail")),
        ],
    )
    .preview(preview)
}

/// `~/dotfiles · master @ f9d383c · host · macos aarch64`.
/// `level` drops parts for narrow screens: 0 is everything, 1 drops the tags, 2 the OS and
/// architecture, 3 the machine, 4 the commit.
pub fn context_line(h: &Value, level: usize) -> Line {
    let mut spans = vec![Span::muted(s(h, "root").to_string())];
    if let Some(b) = opt(h, "branch") {
        spans.push(Span::muted(" · "));
        spans.push(Span::accent(b));
        if level < 4
            && let Some(c) = opt(h, "commit")
        {
            spans.push(Span::muted(format!(" @ {c}")));
        }
        if h.get("dirty").and_then(Value::as_bool) == Some(true) {
            spans.push(Span::new(" dirty", Tok::Warn));
        }
    }
    let keys: &[&str] = match level {
        0 | 1 => &["machine", "os", "arch"],
        2 => &["machine"],
        _ => &[],
    };
    for k in keys {
        if let Some(v) = opt(h, k) {
            spans.push(Span::muted(format!(" · {v}")));
        }
    }
    let tags: Vec<String> = arr(h, "tags").iter().map(crate::util::scalar).collect();
    if level == 0 && !tags.is_empty() {
        spans.push(Span::muted(format!(" · tags {}", tags.join(", "))));
    }
    Line::new(spans)
}
