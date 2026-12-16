//! `dots skill install [<name>...] [--agent <id>...]` and `dots skill list`: the agent skills
//! that ship inside the binary (ARCHITECTURE 19).
//!
//! These need no dotfiles repo: the files are embedded at build time and written straight into
//! each agent's skills directory (`~/.claude/skills/<name>/`, ...). Agents are the ones
//! [`agent_skill`](crate::agent_skill) knows: the built-in ones plus any `dots.toml` declares
//! under `[provider.agent-skill.agents]`. Without `--agent`, every agent found on this machine
//! is used. A skill a package of the user's repo already places there is left to that package.
//!
//! More bundled skills are added to [`BUNDLED`]; nothing else changes. `dots-migrate` is the
//! migration skill that replaced the old `dots import` command.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::{Block, Cell, Diagnostic, ExitCode, Lead, Report, Row, Section, Table, Tone};
use dots_files::{Ledger, atomic_write};
use serde_json::json;

use crate::agent_skill::{agent_targets, detected, expand};
use crate::app::Context;
use crate::cli::SkillAction;

/// A skill embedded in the binary.
pub struct Bundled {
    pub name: &'static str,
    pub summary: &'static str,
    /// `(path inside the skill directory, content)`; `SKILL.md` is always there.
    pub files: &'static [(&'static str, &'static str)],
}

/// Every skill `dots skill install` knows.
pub const BUNDLED: &[Bundled] = &[
    Bundled {
        name: "dots",
        summary: "teaches an agent to set up and debug a machine with dots",
        files: &[("SKILL.md", include_str!("../../../skill/dots/SKILL.md"))],
    },
    Bundled {
        name: "dots-migrate",
        summary: "migrates an existing dotfiles directory (dotbot, stow, scripts, Brewfile) to dots, in a worktree, with a cutover checklist",
        files: &[
            (
                "SKILL.md",
                include_str!("../../../skill/dots-migrate/SKILL.md"),
            ),
            (
                "references/mapping.md",
                include_str!("../../../skill/dots-migrate/references/mapping.md"),
            ),
            (
                "references/templates.md",
                include_str!("../../../skill/dots-migrate/references/templates.md"),
            ),
            (
                "references/pitfalls.md",
                include_str!("../../../skill/dots-migrate/references/pitfalls.md"),
            ),
            (
                "references/migration-md.md",
                include_str!("../../../skill/dots-migrate/references/migration-md.md"),
            ),
        ],
    },
];

pub fn run(ctx: &Context, action: &SkillAction) -> Report {
    match action {
        SkillAction::Install { names, agent } => install(ctx, names, agent),
        SkillAction::List => list(ctx),
        SkillAction::Accept {
            items,
            accept_skills,
            dry_run,
            ..
        } => accept(ctx, items, *accept_skills, *dry_run),
    }
}

/// `dots skill accept [<item>...] [--accept-skills] [--dry-run]`: show the held skills of
/// followed sources and, when the user accepts, record each one's hash in `dots.lock`. Nothing
/// is placed: `dots apply` does that. `--yes` is not a way to accept: without a terminal
/// only `--accept-skills` does.
fn accept(ctx: &Context, items: &[String], accept_flag: bool, dry_run: bool) -> Report {
    use crate::skill_ask::{Flow, Outcome, Question, Scope, apply_rows, matches, units_of};
    let fail = |errors: Vec<Diagnostic>| Report::failure("skill", ExitCode::Error, errors);
    let rc = match crate::context::load_repo(ctx, None) {
        Ok(rc) => rc,
        Err((errors, _)) => return fail(errors),
    };
    let resolution = crate::preview::offline_resolution(&rc);
    let units = units_of(ctx, &rc, &resolution, None);
    let held: Vec<_> = units
        .into_iter()
        .filter(|u| u.reason(&rc.lock).is_some())
        .collect();
    let chosen: Vec<_> = if items.is_empty() {
        held.clone()
    } else {
        let mut unknown = Vec::new();
        for spec in items {
            if !held.iter().any(|u| matches(u, spec)) {
                unknown.push(spec.as_str());
            }
        }
        if !unknown.is_empty() {
            let known = if held.is_empty() {
                "no skill is held".to_string()
            } else {
                format!(
                    "held: {}",
                    held.iter()
                        .map(|u| dots_core::text::visible(&u.item).into_owned())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            return fail(vec![Diagnostic::from_code(
                "skill-unknown",
                &[
                    (
                        "item",
                        &unknown
                            .iter()
                            .map(|s| dots_core::text::visible(s).into_owned())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                    ("known", &known),
                ],
            )]);
        }
        held.iter()
            .filter(|u| items.iter().any(|s| matches(u, s)))
            .cloned()
            .collect()
    };
    let mut q = Question::from_units(
        &Scope {
            ctx,
            root: &rc.m.root,
            rc: &rc,
            resolution: &resolution,
            lock: &rc.lock,
            keep: &|_| true,
            prior: None,
        },
        chosen,
    );
    let mut report = Report::ok("skill", serde_json::Value::Null);
    for b in q.blocks() {
        report.push(b);
    }
    let again = format!(
        "dots skill accept{}{} --dry-run",
        if items.is_empty() { "" } else { " " },
        items
            .iter()
            .map(|i| crate::skill_units::shell_word(i))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if dry_run {
        q.dry_run = true;
    } else {
        crate::review_glue::ask_skills(ctx, &mut q, accept_flag);
    }
    // No terminal and no flag is an error, and so is naming a skill that can never be
    // accepted (a denied source, content that cannot be read).
    let blocked = Question {
        entries: q
            .entries
            .iter()
            .filter(|e| match e.outcome {
                Outcome::NoTerminal => true,
                Outcome::Policy | Outcome::Unreadable => !items.is_empty(),
                _ => false,
            })
            .cloned()
            .collect(),
        dry_run: false,
    };
    if let Some(d) = blocked.stop_error(Flow::Copy, &again) {
        let mut r = fail(vec![d]);
        r.data = json!({
            "action": "accept", "dry_run": dry_run, "applied": false,
            "accepted": [], "files": [], "skills": q.to_json(),
        });
        return r;
    }
    let rows = q.rows();
    let accepted: Vec<String> = rows.iter().map(|r| r.item.clone()).collect();
    let mut files: Vec<&str> = Vec::new();
    if !rows.is_empty() {
        let _ = ctx.dirs.ensure_all();
        let _run_lock = match dots_engine::RunLock::acquire(&ctx.dirs.run_lock()) {
            Ok(l) => l,
            Err(d) => {
                let exit = if d.code == "lock-busy" {
                    ExitCode::LockBusy
                } else {
                    ExitCode::Error
                };
                return Report::failure("skill", exit, vec![d]);
            }
        };
        // Re-read the lock under the run lock, so a row another command wrote is kept.
        let path = crate::lock_cmd::path(&rc.m.root);
        let mut lock = match dots_lock::Lock::load(&path) {
            Ok(l) => l,
            Err(d) => return fail(vec![d]),
        };
        apply_rows(&mut lock, &q, None);
        lock.normalize();
        if let Err(d) = lock.save(&path) {
            return fail(vec![d]);
        }
        files.push(dots_lock::FILE);
    }
    let remaining: Vec<crate::skill_units::Held> = held
        .iter()
        .filter(|u| !accepted.contains(&u.item))
        .filter_map(|u| u.reason(&rc.lock).map(|r| u.held(r, &rc.lock)))
        .collect();
    report.data = json!({
        "action": "accept",
        "dry_run": dry_run,
        "applied": !rows.is_empty(),
        "accepted": accepted,
        "held": crate::skill_units::held_json(&remaining),
        "files": files,
        "skills": q.to_json(),
    });
    report.warnings.extend(q.warnings());
    let headline = if dry_run {
        let n = q.asked().count();
        if n == 0 {
            "No held skill to accept".to_string()
        } else {
            format!(
                "Would show {}: nothing was changed",
                dots_core::blocks::plural(n, "held skill", "held skills")
            )
        }
    } else if !rows.is_empty() {
        format!(
            "Accepted {}",
            dots_core::blocks::plural(rows.len(), "skill", "skills")
        )
    } else if q.asked().next().is_some() {
        "Nothing accepted".to_string()
    } else {
        "No held skill to accept".to_string()
    };
    let tone = if dry_run || rows.is_empty() {
        Tone::Info
    } else {
        Tone::Ok
    };
    report = report.with_headline(tone, headline);
    if !rows.is_empty() {
        report.push(dots_core::Block::Hint(
            "dots apply   places the accepted skills".to_string(),
        ));
    }
    report
}

fn usage(detail: String, help: &str) -> Report {
    Report::failure(
        "skill",
        ExitCode::Usage,
        vec![Diagnostic::from_code(
            "usage-error",
            &[("detail", &detail), ("help", help)],
        )],
    )
}

/// Every agent dots can install for, by id (directory with `~`).
fn targets(ctx: &Context) -> BTreeMap<String, String> {
    let provider = crate::context::load_machine(ctx, None)
        .ok()
        .and_then(|m| dots_model::Repo::load(&m.root).ok())
        .map(|l| l.value.manifest.provider)
        .unwrap_or_default();
    agent_targets(&provider)
}

fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(r) => format!("~/{}", dots_core::paths::slashed(r)),
        Err(_) => p.display().to_string(),
    }
}

/// Where the skill goes for one agent.
fn skill_dir(agent_dir: &str, skill: &Bundled, home: &Path) -> PathBuf {
    expand(agent_dir, home).join(skill.name)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Missing,
    Outdated,
    Current,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Missing => "not-installed",
            State::Outdated => "outdated",
            State::Current => "installed",
        }
    }
}

fn state_of(dir: &Path, skill: &Bundled) -> State {
    let mut any = false;
    let mut all = true;
    for (rel, content) in skill.files {
        match std::fs::read_to_string(dir.join(rel)) {
            Ok(have) => {
                any = true;
                all &= have == *content;
            }
            Err(_) => all = false,
        }
    }
    match (any, all) {
        (false, _) => State::Missing,
        (true, true) => State::Current,
        (true, false) => State::Outdated,
    }
}

fn install(ctx: &Context, names: &[String], agents: &[String]) -> Report {
    let home = &ctx.dirs.home;
    let skills: Vec<&Bundled> = if names.is_empty() {
        BUNDLED.iter().collect()
    } else {
        let mut v = Vec::new();
        for n in names {
            match BUNDLED.iter().find(|b| b.name == n) {
                Some(b) => v.push(b),
                None => {
                    let known: Vec<_> = BUNDLED.iter().map(|b| b.name).collect();
                    return usage(
                        format!("no bundled skill `{n}` (known: {})", known.join(", ")),
                        "dots skill list",
                    );
                }
            }
        }
        v
    };
    let known = targets(ctx);
    let chosen: Vec<(String, String)> = if agents.is_empty() {
        known
            .iter()
            .filter(|(_, d)| detected(d, home))
            .map(|(a, d)| (a.clone(), d.clone()))
            .collect()
    } else {
        let mut v = Vec::new();
        for a in agents {
            match known.get(a) {
                Some(d) => v.push((a.clone(), d.clone())),
                None => {
                    let ids: Vec<_> = known.keys().cloned().collect();
                    return usage(
                        format!(
                            "unknown agent `{a}` (known: {}); add one under \
                             `[provider.agent-skill.agents]` in dots.toml",
                            ids.join(", ")
                        ),
                        "dots skill install --help",
                    );
                }
            }
        }
        v
    };
    if chosen.is_empty() {
        let ids: Vec<_> = known.keys().cloned().collect();
        return usage(
            format!(
                "no coding agent found on this machine (looked for {}); name one with --agent",
                ids.join(", ")
            ),
            "dots skill install --agent claude",
        );
    }

    let owned: Vec<PathBuf> = Ledger::load(&ctx.dirs.state)
        .owned
        .into_values()
        .map(|r| r.dst)
        .collect();
    let mut rows = Vec::new();
    let mut results = Vec::new();
    let mut warnings = Vec::new();
    let mut failed = false;
    for skill in &skills {
        for (agent, agent_dir) in &chosen {
            let dir = skill_dir(agent_dir, skill, home);
            let shown = tilde(&dir, home);
            let item = |status: &str, detail: Option<String>| {
                json!({
                    "skill": skill.name, "agent": agent, "dir": shown,
                    "status": status, "detail": detail,
                })
            };
            if owned.iter().any(|p| p.starts_with(&dir)) {
                results.push(item(
                    "managed",
                    Some("a package in your repo places this skill".into()),
                ));
                rows.push((
                    Lead::None,
                    format!("{} for {agent}", skill.name),
                    "left to the package that manages it".to_string(),
                    shown,
                ));
                continue;
            }
            let before = state_of(&dir, skill);
            let mut err = None;
            if before != State::Current {
                for (rel, content) in skill.files {
                    let p = dir.join(rel);
                    let r = p
                        .parent()
                        .map_or(Ok(()), std::fs::create_dir_all)
                        .and_then(|()| atomic_write(&p, content.as_bytes()));
                    if let Err(e) = r {
                        err = Some(format!("{}: {e}", p.display()));
                        break;
                    }
                }
            }
            let status = match (&err, before) {
                (Some(_), _) => "failed",
                (None, State::Current) => "unchanged",
                (None, State::Outdated) => "updated",
                (None, State::Missing) => "installed",
            };
            if let Some(e) = &err {
                failed = true;
                warnings.push(Diagnostic::from_code(
                    "write-failed",
                    &[("path", &shown), ("detail", e)],
                ));
            }
            results.push(item(status, err.clone()));
            rows.push((
                Lead::None,
                format!("{} for {agent}", skill.name),
                status.to_string(),
                shown,
            ));
        }
    }

    let data = json!({ "action": "install", "installed": results });
    let mut report = if failed {
        let mut r = Report::failure("skill", ExitCode::Error, std::mem::take(&mut warnings));
        r.data = data;
        r
    } else {
        Report::ok("skill", data)
    };
    let changed = results_changed(&report);
    report = report.with_headline(
        if failed { Tone::Err } else { Tone::Ok },
        if failed {
            "some skills could not be installed".to_string()
        } else if changed == 0 {
            "skills are already up to date".to_string()
        } else {
            format!(
                "{} installed or updated",
                dots_core::blocks::plural(changed, "skill", "skills")
            )
        },
    );
    let mut table = Table::new()
        .styled_column("result", 4, dots_core::Style::Plain)
        .styled_column("where", 3, dots_core::Style::Muted);
    for (lead, name, status, shown) in rows {
        table.push(
            Row::new(lead, name)
                .cell(Cell::from(status))
                .cell(Cell::muted(shown)),
        );
    }
    report.push(Block::Table(table));
    report
}

fn results_changed(r: &Report) -> usize {
    r.data["installed"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| matches!(i["status"].as_str(), Some("installed" | "updated")))
                .count()
        })
        .unwrap_or(0)
}

fn list(ctx: &Context) -> Report {
    let home = &ctx.dirs.home;
    let known = targets(ctx);
    let mut skills = Vec::new();
    let mut table = Table::new()
        .styled_column("agent", 4, dots_core::Style::Plain)
        .styled_column("state", 4, dots_core::Style::Plain)
        .styled_column("where", 3, dots_core::Style::Muted);
    for skill in BUNDLED {
        let mut per_agent = Vec::new();
        for (agent, dir) in &known {
            let d = skill_dir(dir, skill, home);
            let st = state_of(&d, skill);
            per_agent.push(json!({
                "agent": agent,
                "detected": detected(dir, home),
                "state": st.word(),
                "dir": tilde(&d, home),
            }));
            if detected(dir, home) || st != State::Missing {
                table.push(
                    Row::new(Lead::None, format!("{} / {agent}", skill.name))
                        .cell(Cell::from(st.word().to_string()))
                        .cell(Cell::muted(tilde(&d, home))),
                );
            }
        }
        skills.push(json!({
            "name": skill.name,
            "summary": skill.summary,
            "files": skill.files.iter().map(|(p, _)| p).collect::<Vec<_>>(),
            "agents": per_agent,
        }));
    }
    let mut report = Report::ok("skill", json!({ "action": "list", "skills": skills }));
    report = report.with_headline(
        Tone::Info,
        dots_core::blocks::plural(BUNDLED.len(), "bundled skill", "bundled skills"),
    );
    for s in BUNDLED {
        report.push(Block::text(format!("{}: {}", s.name, s.summary)));
    }
    if !table.rows.is_empty() {
        report.push(Block::Section(
            Section::new("On this machine").block(Block::Table(table)),
        ));
    }
    report.push(Block::hint("dots skill install"));
    report
}
