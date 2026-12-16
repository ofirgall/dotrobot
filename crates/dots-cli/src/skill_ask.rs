//! The question about agent skills (`specs/skill-consent`): what `add`, `pull`, `try` and
//! `dots skill accept` show before a skill from somebody else's repo is accepted, and what they
//! do with the answer.
//!
//! * **The units come from the candidate repo** (the repo as the command would leave it), through
//!   the same `skill_units::units` the gate calls, so what is shown is what would be placed. The
//!   hash written into `dots.lock` is the hash of the unit that was shown: it is read out of the
//!   [`Entry`], never computed again.
//! * **The question is separate from "Run this code?"**, asked after it, default no. `--yes` and
//!   `trust = "trusted"` do not answer it. `--accept-skills` answers it for the skills shown in
//!   that run and nothing else.
//! * **A skill nobody can read or that `skills = "deny"` keeps off is never asked.** It is listed,
//!   and no answer or flag accepts it.
//! * **Nothing from the source is shown raw.** Names, descriptions, paths and file contents are
//!   source-controlled, so every string goes through [`dots_core::text::visible`].
//!
//! What a command does with a skill that is not accepted depends on [`Flow`]: `add`, `try` and
//! `skill accept` hold it (the rest of the package installs), a `pull` stops when it would change
//! a skill the user relies on, and a copy (`add --copy`, a pull of a copy) stops for any skill,
//! because nothing gates a copy afterwards.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use dots_core::text::{Hidden, scan_at, scan_name, visible, visible_line};
use dots_core::{Block, Diagnostic, Section};
use dots_lock::{Lock, SkillRow};
use dots_resolve::Resolution;
use dots_review::{ReviewIo, render_diff, unified_diff};
use serde_json::{Map, Value, json};

use crate::agent_skill::expand;
use crate::app::Context;
use crate::context::{Candidate, RepoCtx, load_repo_with};
use crate::files_phase::RepoFiles;
use crate::skill_units::{Reason, SkillUnit, UnitFile, UnitKind, accept_command};

/// How much of a file the `--json` carries.
const MAX_TEXT: usize = 256 * 1024;

/// What a command does with a skill that is not accepted. `add`, `try` and `skill accept` hold
/// it and go on, so they have no flow: nothing of it stops them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// `pull`: the skill is held, except one the user relies on that the pull would change:
    /// the pull stops and the lock stays as it is.
    Pull,
    /// A copy (`add --copy`, a pull of a copy, `eject`): nothing gates it afterwards, so any
    /// skill that is not accepted stops the command, with nothing written.
    Copy,
}

/// How a skill compares with what was in force before the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
    Unchanged,
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Change::New => "new",
            Change::Changed => "changed",
            Change::Unchanged => "unchanged",
        }
    }
}

/// What became of a skill in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// An acceptance for exactly this content is in force: it was already, or was given now.
    Accepted,
    /// To be decided (before [`Question::decide`]), or `--dry-run`.
    Pending,
    /// Nobody could be asked: no terminal and no `--accept-skills`.
    NoTerminal,
    /// The user said no.
    Declined,
    /// Not accepted, and not part of this question: held before the command and not touched by
    /// it.
    Held,
    /// `skills = "deny"`: never asked, never accepted.
    Policy,
    /// The content could not be read completely.
    Unreadable,
}

impl Outcome {
    /// The `reason` of the `--json`: why it is not accepted.
    pub fn reason(self, dry_run: bool) -> Option<&'static str> {
        match self {
            Outcome::Accepted => None,
            Outcome::Pending if dry_run => Some("dry-run"),
            Outcome::Pending => Some("not-asked"),
            Outcome::NoTerminal => Some("no-terminal"),
            Outcome::Declined => Some("declined"),
            Outcome::Held => Some("not-accepted"),
            Outcome::Policy => Some("blocked-by-policy"),
            Outcome::Unreadable => Some("unreadable"),
        }
    }
}

/// The final frontmatter of a skill: what its `SKILL.md` will say once installed.
#[derive(Debug, Clone)]
pub struct Frontmatter {
    pub map: Map<String, Value>,
    /// Keys the package, a platform table or an override of the user set, as opposed to the
    /// ones `SKILL.md` has itself.
    pub outside: BTreeSet<String>,
}

/// What changed since the accepted content, from the source at the revision it was accepted at.
#[derive(Debug, Clone)]
pub struct Diff {
    pub from_rev: String,
    /// `(path, unified diff)` of each file that is new, changed or gone.
    pub files: Vec<(String, String)>,
    /// The diff of what the source declares about it (agents, frontmatter, platform tables).
    pub declaration: Option<String>,
}

/// One skill in the question.
#[derive(Debug, Clone)]
pub struct Entry {
    pub unit: SkillUnit,
    pub change: Change,
    pub outcome: Outcome,
    /// Must the user decide (not accepted, readable, not denied, and not untouched by a pull)?
    pub ask: bool,
    /// A pull: the accepted content was in place and the pull would change it.
    pub relied_on: bool,
    /// A pull: the pull leaves it as it was.
    pub untouched: bool,
    /// The hash recorded in `dots.lock` before the command.
    pub accepted_hash: Option<String>,
    pub frontmatter: Option<Frontmatter>,
    /// Why there is no final frontmatter (no agent here, or it does not render).
    pub frontmatter_note: Option<String>,
    /// Directories already holding something with this name that dots does not own.
    pub replaces: Vec<String>,
    pub diff: Option<Diff>,
    /// Characters in what it shows that a reader cannot see or a terminal acts on.
    pub hidden: Vec<Hidden>,
}

/// What a question is built from.
pub struct Scope<'a> {
    pub ctx: &'a Context,
    /// The repo root (a trial's worktree for `try`).
    pub root: &'a Path,
    /// The candidate repo: the repo as the command would leave it.
    pub rc: &'a RepoCtx,
    pub resolution: &'a Resolution,
    /// The acceptances in force before the command.
    pub lock: &'a Lock,
    /// Which of the candidate's units belong in the question.
    pub keep: &'a dyn Fn(&SkillUnit) -> bool,
    /// A pull: the units in force before it.
    pub prior: Option<&'a [SkillUnit]>,
}

/// The skills of one command.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub entries: Vec<Entry>,
    /// Was the question answered with `--dry-run` (nothing is asked or written)?
    pub dry_run: bool,
}

/// The units of the candidate repo, with the text of every file.
pub fn units_of(
    ctx: &Context,
    rc: &RepoCtx,
    resolution: &Resolution,
    only: Option<&[String]>,
) -> Vec<SkillUnit> {
    RepoFiles {
        dirs: &ctx.dirs,
        rc,
        resolution,
    }
    .skill_units(only, true)
}

fn lines_of(f: &UnitFile) -> String {
    match f.lines {
        Some(1) => "1 line".to_string(),
        Some(n) => format!("{n} lines"),
        None => format!("{} bytes, not text", f.bytes),
    }
}

/// Text from a source on one line: nothing in it can start a line of its own or hide.
fn vis(s: &str) -> String {
    visible_line(s).into_owned()
}

/// `head` and then `text`, one line per line of `text`: the lines after the first sit under the
/// text, behind a `| ` gutter, so a value cannot start a line that looks like part of the report.
fn text_lines(head: &str, text: &str, mark: &str) -> Vec<String> {
    let pad = " ".repeat(head.chars().count());
    text.split('\n')
        .enumerate()
        .map(|(i, piece)| {
            if i == 0 {
                format!("{}{}{mark}", vis(head), vis(piece))
            } else {
                format!("{pad}| {}", vis(piece))
            }
        })
        .collect()
}

/// The lines of a JSON value, in full: a string, a list one item per line, a table as indented
/// JSON. Nothing is shortened.
fn value_lines(key: &str, v: &Value, mark: &str) -> Vec<String> {
    match v {
        Value::String(s) => text_lines(&format!("{key}: "), s, mark),
        Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_string) => {
            let mut out = vec![format!("{}:{mark}", vis(key))];
            for item in a.iter().filter_map(Value::as_str) {
                out.extend(text_lines("  - ", item, ""));
            }
            out
        }
        Value::Array(_) | Value::Object(_) => {
            let mut out = vec![format!("{}:{mark}", vis(key))];
            out.extend(json_lines("  ", v));
            out
        }
        other => vec![format!("{}: {other}{mark}", vis(key))],
    }
}

/// `v` as indented JSON, one line each, every line indented by `indent`.
fn json_lines(indent: &str, v: &Value) -> Vec<String> {
    serde_json::to_string_pretty(v)
        .unwrap_or_default()
        .lines()
        .map(|l| format!("{indent}{}", vis(l)))
        .collect()
}

/// Hidden characters in every string (and key) of `v`.
fn scan_value(place: &str, v: &Value, out: &mut Vec<Hidden>) {
    match v {
        Value::String(s) => out.extend(scan_name(place, s)),
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                scan_value(&format!("{place}[{i}]"), x, out);
            }
        }
        Value::Object(m) => {
            for (k, x) in m {
                out.extend(scan_name(&format!("{place} key"), k));
                scan_value(&format!("{place}.{}", vis(k)), x, out);
            }
        }
        _ => {}
    }
}

/// What a reader cannot see in everything the question shows about a skill.
fn hidden_in(e: &Entry) -> Vec<Hidden> {
    let u = &e.unit;
    let mut out = scan_name("skill name", &u.name);
    for f in &u.files {
        out.extend(scan_name(&format!("file name {}", vis(&f.path)), &f.path));
        if let Some(t) = &f.text {
            out.extend(scan_at(&vis(&f.path), t));
        }
    }
    scan_value("declaration", &u.declaration, &mut out);
    for a in &u.agents {
        out.extend(scan_name("agent directory", &a.dir));
    }
    if let Some(fm) = &e.frontmatter {
        scan_value("frontmatter", &Value::Object(fm.map.clone()), &mut out);
    }
    out
}

/// `~/x` for a path under `home`.
fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(r) => format!("~/{}", dots_core::paths::slashed(r)),
        Err(_) => p.display().to_string(),
    }
}

impl Question {
    /// Classify the candidate's units that `scope.keep` selects, and read what the question
    /// shows for the ones that need an answer.
    pub fn build(scope: &Scope<'_>, only: Option<&[String]>) -> Question {
        let units: Vec<SkillUnit> = units_of(scope.ctx, scope.rc, scope.resolution, only)
            .into_iter()
            .filter(|u| (scope.keep)(u))
            .collect();
        Question::from_units(scope, units)
    }

    /// [`Self::build`] for units that were already computed from `scope.rc`.
    pub fn from_units(scope: &Scope<'_>, units: Vec<SkillUnit>) -> Question {
        let home = &scope.ctx.dirs.home;
        let fctx = RepoFiles {
            dirs: &scope.ctx.dirs,
            rc: scope.rc,
            resolution: scope.resolution,
        }
        .base_ctx(home, &scope.ctx.dirs.state, "skills");
        let mut entries: Vec<Entry> = Vec::new();
        for unit in units {
            let row = scope.lock.skill_for(&unit.item);
            let hash = unit.hash().map(str::to_string);
            let accepted_now =
                hash.is_some() && row.is_some_and(|r| Some(r.sha256.as_str()) == hash.as_deref());
            let prior_unit = scope
                .prior
                .and_then(|p| p.iter().find(|x| x.item == unit.item));
            let same_as_prior =
                prior_unit.is_some_and(|p| p.hash().is_some() && p.hash() == hash.as_deref());
            let change = if scope.prior.is_some() {
                match prior_unit {
                    Some(_) if same_as_prior => Change::Unchanged,
                    Some(_) => Change::Changed,
                    None => Change::New,
                }
            } else {
                match row {
                    Some(_) if accepted_now => Change::Unchanged,
                    Some(_) => Change::Changed,
                    None => Change::New,
                }
            };
            let untouched = scope.prior.is_some() && same_as_prior;
            let relied_on = !accepted_now
                && prior_unit.is_some_and(|p| {
                    p.hash().is_some() && row.is_some_and(|r| Some(r.sha256.as_str()) == p.hash())
                });
            let denied = unit.reason(scope.lock) == Some(Reason::BlockedByPolicy);
            let ask = !accepted_now && !untouched && !denied && hash.is_some();
            let outcome = if accepted_now {
                Outcome::Accepted
            } else if denied {
                Outcome::Policy
            } else if hash.is_none() {
                Outcome::Unreadable
            } else if untouched {
                Outcome::Held
            } else {
                Outcome::Pending
            };
            entries.push(Entry {
                unit,
                change,
                outcome,
                ask,
                relied_on,
                untouched,
                accepted_hash: row.map(|r| r.sha256.clone()),
                frontmatter: None,
                frontmatter_note: None,
                replaces: Vec::new(),
                diff: None,
                hidden: Vec::new(),
            });
        }
        entries.sort_by(|a, b| a.unit.item.cmp(&b.unit.item));

        // What the question shows, for the skills it asks about.
        let rf = RepoFiles {
            dirs: &scope.ctx.dirs,
            rc: scope.rc,
            resolution: scope.resolution,
        };
        let owned = dots_files::Ledger::load(&scope.ctx.dirs.state);
        let packages: BTreeSet<String> = entries
            .iter()
            .filter(|e| e.ask && e.unit.kind == UnitKind::Skill)
            .map(|e| e.unit.package.clone())
            .collect();
        let mut rendered: BTreeMap<String, Vec<dots_files::ResolvedFile>> = BTreeMap::new();
        for p in &packages {
            rendered.insert(
                p.clone(),
                rf.ungated_files(std::slice::from_ref(p), &fctx).files,
            );
        }
        let mut old_cache: BTreeMap<(String, String), Option<Vec<SkillUnit>>> = BTreeMap::new();
        for e in entries.iter_mut().filter(|e| e.ask) {
            e.replaces = replaced(&e.unit, home, &owned);
            if e.unit.kind == UnitKind::Skill {
                let files = rendered
                    .get(&e.unit.package)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let (fm, note) = final_frontmatter(&e.unit, files, &fctx, home);
                e.frontmatter = fm;
                e.frontmatter_note = note;
            }
            if e.change == Change::Changed
                && let Some(row) = scope.lock.skill_for(&e.unit.item)
                && Some(row.sha256.as_str()) != e.unit.hash()
            {
                let key = (e.unit.alias.clone(), row.rev.clone());
                let old = old_cache
                    .entry(key)
                    .or_insert_with(|| units_at(scope, &e.unit.alias, &row.rev));
                e.diff = old
                    .as_deref()
                    .and_then(|o| o.iter().find(|u| u.item == e.unit.item))
                    .filter(|u| u.hash() == Some(row.sha256.as_str()))
                    .map(|u| diff_units(u, &e.unit, &row.rev));
            }
        }
        for e in entries.iter_mut().filter(|e| e.ask) {
            e.hidden = hidden_in(e);
        }
        Question {
            entries,
            dry_run: false,
        }
    }

    /// Entries the user has to decide on.
    pub fn asked(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.ask)
    }

    pub fn needs_asking(&self) -> bool {
        self.entries.iter().any(|e| e.ask)
    }

    /// Answer the question: `--dry-run` asks nothing and accepts nothing; `accept_flag`
    /// (`--accept-skills`) accepts every skill shown; else the user is asked once for all of
    /// them, `v` showing any file; without a terminal nothing is accepted.
    pub fn decide(&mut self, io: &mut dyn ReviewIo, accept_flag: bool, dry_run: bool) {
        self.dry_run = dry_run;
        if !self.needs_asking() || dry_run {
            return;
        }
        let verdict = if accept_flag {
            Outcome::Accepted
        } else if !io.can_prompt() {
            Outcome::NoTerminal
        } else {
            io.show(&self.blocks());
            if self.ask_loop(io) {
                Outcome::Accepted
            } else {
                Outcome::Declined
            }
        };
        for e in self.entries.iter_mut().filter(|e| e.ask) {
            e.outcome = verdict;
        }
    }

    /// `y` accepts, anything else but `v` declines; the default is no.
    fn ask_loop(&self, io: &mut dyn ReviewIo) -> bool {
        let views = self.viewable();
        let n = self.asked().count();
        let what = if n == 1 { "skill" } else { "skills" };
        loop {
            let q = if views.is_empty() {
                format!("Accept {n} {what}? [y/N] ")
            } else {
                format!("Accept {n} {what}? [y/N/v to view] ")
            };
            let Some(answer) = io.ask(&q) else {
                return false;
            };
            let answer = answer.trim().to_ascii_lowercase();
            match answer.as_str() {
                "y" | "yes" => return true,
                "" | "n" | "no" => return false,
                _ => {}
            }
            let Some(rest) = answer.strip_prefix('v') else {
                continue;
            };
            let rest = rest.trim();
            let pick = if rest.is_empty() {
                if views.len() == 1 {
                    Some(1)
                } else {
                    io.ask(&format!("Which file? [1-{}] ", views.len()))
                        .and_then(|s| s.trim().parse::<usize>().ok())
                }
            } else {
                rest.parse::<usize>().ok()
            };
            match pick
                .and_then(|p| p.checked_sub(1))
                .and_then(|p| views.get(p))
            {
                Some(&(e, f)) => io.page(&self.view_text(e, f)),
                None => io.page("no such file\n"),
            }
        }
    }

    /// Every file of every skill that is asked about, numbered from 1 for `v`.
    fn viewable(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (i, e) in self.entries.iter().enumerate().filter(|(_, e)| e.ask) {
            for f in 0..e.unit.files.len() {
                out.push((i, f));
            }
        }
        out
    }

    /// The text `v` shows for one file: the whole text, and for a changed skill the diff from
    /// what was accepted when there is one.
    fn view_text(&self, entry: usize, file: usize) -> String {
        let e = &self.entries[entry];
        let f = &e.unit.files[file];
        let mut s = format!(
            "# {}  ({}, {}{})\n",
            vis(&f.path),
            vis(&e.unit.item),
            lines_of(f),
            if f.exec { ", executable" } else { "" }
        );
        if let Some((_, d)) = e
            .diff
            .as_ref()
            .and_then(|d| d.files.iter().find(|(p, _)| *p == f.path))
        {
            s.push_str(&format!(
                "# changed since you accepted it at {}; the diff:\n\n{d}\n",
                e.diff
                    .as_ref()
                    .map_or("", |d| dots_source::short(&d.from_rev))
            ));
        } else {
            s.push('\n');
        }
        match &f.text {
            Some(t) => s.push_str(t),
            None => s.push_str("(not text: it cannot be shown)\n"),
        }
        if !s.ends_with('\n') {
            s.push('\n');
        }
        visible(&s).into_owned()
    }

    // --------------------------------------------------------------------- what to write

    /// The `[[skill]]` rows for what was accepted in this run: the hash and revision of the
    /// unit that was shown. Skills that were accepted already are not written again.
    pub fn rows(&self) -> Vec<SkillRow> {
        self.entries
            .iter()
            .filter(|e| e.ask && e.outcome == Outcome::Accepted)
            .filter_map(|e| {
                e.unit
                    .hash()
                    .map(|h| SkillRow::new(&e.unit.item, h, &e.unit.rev))
            })
            .collect()
    }

    /// Skills that were asked about and not accepted: held. A denied one waits on no one and is
    /// left out.
    pub fn held(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.ask && e.outcome != Outcome::Accepted)
            .collect()
    }

    /// Warnings for the skills `held` returns: what they are and how to accept them.
    pub fn warnings(&self) -> Vec<Diagnostic> {
        self.held()
            .into_iter()
            .map(|e| {
                let why = match e.outcome {
                    Outcome::Declined => "you did not accept it",
                    Outcome::NoTerminal => "there was no terminal to ask on",
                    _ => "it is not accepted yet",
                };
                Diagnostic::from_code(
                    "skill-held",
                    &[
                        ("item", &vis(&e.unit.item)),
                        ("why", why),
                        ("accept", &accept_command(&e.unit.item)),
                    ],
                )
            })
            .collect()
    }

    /// The skills that stop the command under `flow` (see [`Flow`]).
    pub fn stopping(&self, flow: Flow) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.outcome != Outcome::Accepted)
            .filter(|e| match flow {
                Flow::Pull => e.ask && e.relied_on,
                Flow::Copy => !e.untouched,
            })
            .collect()
    }

    /// `skill-not-accepted` for the skills [`Self::stopping`] gives, or `None`. `again` is the
    /// command that shows them without writing (`dots pull friend --dry-run`).
    pub fn stop_error(&self, flow: Flow, again: &str) -> Option<Diagnostic> {
        let stops = self.stopping(flow);
        let first = stops.first()?;
        let more = if stops.len() > 1 {
            format!(" (and {} more)", stops.len() - 1)
        } else {
            String::new()
        };
        let item = format!("{}{more}", vis(&first.unit.item));
        let (detail, next) = match first.outcome {
            Outcome::Policy => (
                format!(
                    "`skills = \"deny\"` is set on the source `{}`",
                    vis(&first.unit.alias)
                ),
                format!(
                    "Remove `skills = \"deny\"` from the `{}` entry in dots.toml to allow its skills. Nothing was changed.",
                    vis(&first.unit.alias)
                ),
            ),
            Outcome::Unreadable => (
                format!(
                    "its content could not be read ({})",
                    vis(first.unit.sha256.as_ref().err().map_or("", String::as_str))
                ),
                "Nothing was changed.".to_string(),
            ),
            _ => {
                let why = match (flow, first.outcome) {
                    (Flow::Pull, _) => {
                        "it changed in this pull and you have not accepted the new content"
                    }
                    (Flow::Copy, _) => {
                        "a copy is yours and is not checked again, so its skills are accepted first"
                    }
                };
                let how = match first.outcome {
                    Outcome::Declined => "you said no",
                    Outcome::NoTerminal => {
                        "there was no terminal to ask on and `--accept-skills` was not given"
                    }
                    _ => "it was not accepted",
                };
                (
                    format!("{why}; {how}"),
                    format!(
                        "Read it with `{again}`, then run the command again on a terminal or with `--accept-skills`. Nothing was changed."
                    ),
                )
            }
        };
        Some(Diagnostic::from_code(
            "skill-not-accepted",
            &[("item", &item), ("detail", &detail), ("next", &next)],
        ))
    }

    // --------------------------------------------------------------------- presentation

    /// What the user reads before answering, and what the report shows.
    pub fn blocks(&self) -> Vec<Block> {
        let asked: Vec<&Entry> = self.asked().collect();
        let mut out = Vec::new();
        let mut number = 0usize;
        for e in &self.entries {
            if e.ask {
                out.push(self.entry_block(e, &mut number));
            } else if matches!(e.outcome, Outcome::Policy | Outcome::Unreadable) {
                let why = match e.outcome {
                    Outcome::Policy => format!(
                        "blocked: `skills = \"deny\"` on the source `{}`; it is never asked about",
                        vis(&e.unit.alias)
                    ),
                    _ => format!(
                        "cannot be accepted: its content could not be read ({})",
                        vis(e.unit.sha256.as_ref().err().map_or("", String::as_str))
                    ),
                };
                out.push(Block::Section(
                    Section::new(&vis(&e.unit.item)).block(Block::text(why)),
                ));
            }
        }
        if !asked.is_empty() {
            out.push(Block::Callout(
                "an accepted skill is instructions your coding agents follow, with the tools it \
                 asks for; read it before you accept it"
                    .to_string(),
            ));
        }
        out
    }

    fn entry_block(&self, e: &Entry, number: &mut usize) -> Block {
        let u = &e.unit;
        let flag = if e.hidden.is_empty() {
            ""
        } else {
            "  ·  HIDDEN CHARACTERS"
        };
        let title = format!(
            "{}{}  ·  {}{flag}",
            vis(&u.item),
            if u.kind == UnitKind::Files {
                "  (a file into an agent's skills directory)"
            } else {
                ""
            },
            e.change.word()
        );
        let mut section = Section::new(&title);
        if !e.hidden.is_empty() {
            let list: Vec<String> = e.hidden.iter().map(Hidden::describe).collect();
            section = section.block(Block::Callout(format!(
                "HIDDEN CHARACTERS: this skill has text you cannot see in a terminal, which an agent still reads. {}. They are shown escaped (`v` opens a file); do not accept what you cannot read.",
                list.join("; ")
            )));
        }
        // Every fact is a line of its own, never cut to the width of the terminal.
        let mut facts: Vec<String> = Vec::new();
        let mut fact = |k: &str, v: &str| facts.extend(text_lines(&format!("{k:<16}"), v, ""));
        fact("item", &u.item);
        fact(
            "source",
            &format!("{} @ {}", u.alias, dots_source::short(&u.rev)),
        );
        if u.agents.is_empty() {
            fact(
                "agents",
                "none found on this machine: it is placed when one is",
            );
        } else {
            let list = u
                .agents
                .iter()
                .map(|a| {
                    let dir = if a.dir.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", a.dir)
                    };
                    format!(
                        "{}{dir}{}",
                        a.agent,
                        if a.detected { "" } else { ", not found here" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            fact("agents", &list);
        }
        if !e.replaces.is_empty() {
            fact(
                "replaces",
                &format!(
                    "{}: something is already there that dots does not own; it is backed up first",
                    e.replaces.join(", ")
                ),
            );
        }
        if u.renders {
            fact(
                "depends on",
                "more of the package than these files (it uses directives or settings), so a change elsewhere in the package asks again",
            );
        }
        if let Some(a) = &e.accepted_hash
            && e.change == Change::Changed
        {
            fact("accepted before", a.get(..12).unwrap_or(a));
        }
        if let Some(h) = u.hash() {
            fact("content hash", h.get(..12).unwrap_or(h));
        }
        section = section.block(Block::Code {
            title: None,
            lines: facts,
        });

        if u.kind == UnitKind::Skill {
            match &e.frontmatter {
                Some(fm) => {
                    let lines: Vec<String> = fm
                        .map
                        .iter()
                        .flat_map(|(k, v)| {
                            let mark = if fm.outside.contains(k) {
                                "   (set by the package or your overrides, not in SKILL.md)"
                            } else {
                                ""
                            };
                            value_lines(k, v, mark)
                        })
                        .collect();
                    section = section.block(Block::Code {
                        title: Some("frontmatter as installed".to_string()),
                        lines,
                    });
                }
                None => {
                    if let Some(n) = &e.frontmatter_note {
                        section = section.block(Block::Code {
                            title: None,
                            lines: text_lines("frontmatter: ", n, ""),
                        });
                    }
                }
            }
            if let Some(Value::Object(m)) = u.declaration.get("platform")
                && !m.is_empty()
            {
                let lines: Vec<String> =
                    m.iter().flat_map(|(k, v)| value_lines(k, v, "")).collect();
                section = section.block(Block::Code {
                    title: Some("declared for platforms".to_string()),
                    lines,
                });
            }
        } else if let Some(entries) = u.declaration.get("entries").and_then(Value::as_array) {
            let lines: Vec<String> = entries
                .iter()
                .flat_map(|x| {
                    let at = x.get("at").and_then(Value::as_str).unwrap_or("");
                    let mut l = vec![format!("{}:", vis(at))];
                    l.extend(json_lines("  ", x.get("entry").unwrap_or(&Value::Null)));
                    l
                })
                .collect();
            if !lines.is_empty() {
                section = section.block(Block::Code {
                    title: Some("declared by the source".to_string()),
                    lines,
                });
            }
        }

        // The files, one line each: a table would cut a long name to fit the terminal.
        let mut files: Vec<String> = Vec::new();
        for f in &u.files {
            *number += 1;
            let mut what = match f.lines {
                Some(1) => "1 line".to_string(),
                Some(n) => format!("{n} lines"),
                None => format!("{} bytes, NOT TEXT: it cannot be shown", f.bytes),
            };
            if f.exec {
                what.push_str(", executable");
            }
            if f.text.as_ref().is_some_and(|t| t.len() > MAX_TEXT) {
                what.push_str(", large: --json cuts its text at 256 KiB, `v` shows all of it");
            }
            if e.diff
                .as_ref()
                .is_some_and(|d| d.files.iter().any(|(p, _)| *p == f.path))
            {
                what.push_str(", changed");
            }
            files.push(format!("[{number}] {}  ({what})", vis(&f.path)));
        }
        if !files.is_empty() {
            section = section.block(Block::Code {
                title: Some("files".to_string()),
                lines: files,
            });
        }
        match &e.diff {
            Some(d) => {
                let mut lines = Vec::new();
                if let Some(decl) = &d.declaration {
                    lines.push("declaration:".to_string());
                    lines.extend(decl.lines().map(|l| format!("  {}", vis(l))));
                }
                for (p, t) in &d.files {
                    lines.push(format!("{}:", vis(p)));
                    lines.extend(t.lines().map(|l| format!("  {}", vis(l))));
                }
                if !lines.is_empty() {
                    section = section.block(Block::Code {
                        title: Some(format!(
                            "changed since you accepted it at {}",
                            dots_source::short(&d.from_rev)
                        )),
                        lines,
                    });
                }
            }
            None if e.change == Change::Changed => {
                section = section.block(Block::text(
                    "the accepted text is not available to compare with: the files above are the whole skill",
                ));
            }
            None => {}
        }
        Block::Section(section)
    }

    /// The `skills[]` of `--json`.
    pub fn to_json(&self) -> Value {
        Value::Array(self.entries.iter().map(|e| self.entry_json(e)).collect())
    }

    fn entry_json(&self, e: &Entry) -> Value {
        let u = &e.unit;
        let with_text = e.ask;
        let files: Vec<Value> = u
            .files
            .iter()
            .map(|f| {
                let (text, truncated) = match (&f.text, with_text) {
                    (Some(t), true) if t.len() > MAX_TEXT => {
                        (Value::String(t.chars().take(MAX_TEXT).collect()), true)
                    }
                    (Some(t), true) => (Value::String(t.clone()), false),
                    _ => (Value::Null, false),
                };
                json!({
                    "path": f.path,
                    "exec": f.exec,
                    "sha256": f.sha256,
                    "bytes": f.bytes,
                    "lines": f.lines,
                    "text": text,
                    "truncated": truncated,
                })
            })
            .collect();
        let (frontmatter, outside) = match &e.frontmatter {
            Some(f) => (
                Value::Object(f.map.clone()),
                json!(f.outside.iter().collect::<Vec<_>>()),
            ),
            None => (Value::Null, json!([])),
        };
        json!({
            "item": u.item,
            "kind": u.kind.word(),
            "source": u.alias,
            "package": u.package,
            "name": u.name,
            "rev": u.rev,
            "sha256": u.hash(),
            "detail": u.sha256.as_ref().err(),
            "agents": u.agents.iter().map(|a| json!({
                "agent": a.agent, "dir": a.dir, "detected": a.detected,
            })).collect::<Vec<_>>(),
            "frontmatter": frontmatter,
            "frontmatter_outside": outside,
            "files": files,
            "platforms": platform_json(&u.declaration),
            "renders": u.renders,
            "replaces": e.replaces,
            "hidden": e.hidden.iter().map(|h| json!({
                "place": h.place, "line": h.line, "count": h.count, "chars": h.chars,
            })).collect::<Vec<_>>(),
            "change": e.change.word(),
            "accepted": e.outcome == Outcome::Accepted,
            "reason": e.outcome.reason(self.dry_run),
            "diff": e.diff.as_ref().map(|d| json!({
                "from_rev": d.from_rev,
                "files": d.files.iter().map(|(p, t)| json!({"path": p, "diff": t})).collect::<Vec<_>>(),
                "declaration": d.declaration,
            })),
        })
    }
}

/// Each platform table of the declaration, as written.
fn platform_json(decl: &Value) -> Value {
    match decl.get("platform") {
        Some(Value::Object(m)) if !m.is_empty() => Value::Object(m.clone()),
        _ => json!({}),
    }
}

/// The directories a skill would be placed into where something is already there that dots does
/// not own.
fn replaced(unit: &SkillUnit, home: &Path, owned: &dots_files::Ledger) -> Vec<String> {
    if unit.kind != UnitKind::Skill {
        return Vec::new();
    }
    let mut out = Vec::new();
    for a in &unit.agents {
        let target = expand(&a.dir, home).join(&unit.name);
        if std::fs::symlink_metadata(&target).is_err() {
            continue;
        }
        let ours = owned
            .owned
            .values()
            .any(|r| r.package == unit.package && r.dst.starts_with(&target));
        if !ours {
            out.push(tilde(&target, home));
        }
    }
    out
}

/// What `SKILL.md` will say once installed, from the file the files phase would write (with the
/// package's and platforms' frontmatter, and the user's overrides, applied), and which keys the
/// file itself does not have.
fn final_frontmatter(
    unit: &SkillUnit,
    files: &[dots_files::ResolvedFile],
    fctx: &dots_files::FilesCtx,
    home: &Path,
) -> (Option<Frontmatter>, Option<String>) {
    let Some(file) = unit.agents.iter().find_map(|a| {
        let dst = expand(&a.dir, home).join(&unit.name).join("SKILL.md");
        files.iter().find(|f| f.dst == dst)
    }) else {
        return (
            None,
            Some("not rendered: no agent was found on this machine to place it for".to_string()),
        );
    };
    let text = match dots_files::render_layers(file, fctx) {
        Ok(t) => t,
        Err(d) => return (None, Some(format!("cannot be rendered: {}", d.message))),
    };
    let Some(map) = dots_files::markdown_frontmatter(&text) else {
        return (None, Some("SKILL.md has no frontmatter".to_string()));
    };
    // The keys of the SKILL.md this machine really uses, as the source wrote it: the first
    // layer of the file that is rendered (never another SKILL.md of the unit, for another
    // platform or a nested directory). A key that is not there, or has another value, was set
    // by the package or by an override.
    let raw: Option<Map<String, Value>> = file
        .layers
        .first()
        .and_then(|l| std::fs::read_to_string(&l.path).ok())
        .and_then(|t| dots_files::markdown_frontmatter(&t));
    let outside = map
        .iter()
        .filter(|(k, v)| raw.as_ref().is_none_or(|r| r.get(*k) != Some(*v)))
        .map(|(k, _)| k.clone())
        .collect();
    (Some(Frontmatter { map, outside }), None)
}

/// The repo as if `names` (packages of `source`) were followed from `source` at `rev`: what a
/// copy would be if it were gated like a followed package. A copy has no `followed`, so this is
/// how its units are found. The packages are taken under other keys (`dots-copy-<n>`) so they
/// cannot collide with what the repo has; a unit's item names the package as the source does.
/// An existing `[[upstream]]` for the same source is reused (its policy, its alias and so the
/// acceptances in the lock apply); else a temporary one is made. Nothing is written.
pub struct Copied {
    pub rc: RepoCtx,
    pub resolution: Resolution,
    pub alias: String,
}

pub fn followed_as_copy(
    ctx: &Context,
    root: &Path,
    entries: &[dots_model::Upstream],
    lock: &Lock,
    source: &dots_source::Source,
    rev: &str,
    names: &[String],
) -> Result<Copied, Vec<Diagnostic>> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = dots_source::Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    let canonical = source.canonical();
    let mut entries = entries.to_vec();
    let existing = entries.iter().position(|u| {
        dots_source::Source::parse(&u.url, &base).is_ok_and(|s| s.canonical() == canonical)
    });
    let alias = match existing {
        Some(i) => crate::upstream::alias_of(&entries[i], &base),
        None => {
            let taken: Vec<String> = entries
                .iter()
                .map(|u| crate::upstream::alias_of(u, &base))
                .collect();
            let stem = crate::upstream::default_alias(source);
            let mut alias = stem.clone();
            let mut n = 2;
            while taken.contains(&alias) {
                alias = format!("{stem}-{n}");
                n += 1;
            }
            entries.push(dots_model::Upstream {
                alias: Some(alias.clone()),
                url: canonical,
                ..Default::default()
            });
            alias
        }
    };
    let entry = entries
        .iter_mut()
        .find(|u| crate::upstream::alias_of(u, &base) == alias)
        .expect("the entry was just found or made");
    for (i, n) in names.iter().enumerate() {
        let item = format!("pkg:{n}");
        if !entry.import.contains(&item) {
            entry.import.push(item.clone());
        }
        entry.rename.insert(item.clone(), format!("dots-copy-{i}"));
        entry.ejected.retain(|e| *e != item);
        entry.exclude.retain(|e| e != n && *e != item);
    }
    let mut lock = lock.clone();
    match lock.upstream.iter_mut().find(|r| r.alias == alias) {
        Some(r) => r.rev = rev.to_string(),
        None => lock.upstream.push(dots_lock::UpstreamRow {
            alias: alias.clone(),
            rev: rev.to_string(),
            extra: Default::default(),
        }),
    }
    let cand = Candidate {
        upstream: Some(entries),
        lock: Some(lock),
        ..Default::default()
    };
    let rc = load_repo_with(ctx, Some(root), &cand).map_err(|(e, _)| e)?;
    let resolution = crate::preview::offline_resolution(&rc);
    Ok(Copied {
        rc,
        resolution,
        alias,
    })
}

/// The skills of `alias` at `rev`, with their text: what the lock accepted, for a diff.
fn units_at(scope: &Scope<'_>, alias: &str, rev: &str) -> Option<Vec<SkillUnit>> {
    let mut lock = scope.lock.clone();
    let row = lock.upstream.iter_mut().find(|r| r.alias == alias)?;
    row.rev = rev.to_string();
    let cand = Candidate {
        lock: Some(lock),
        ..Default::default()
    };
    let rc = load_repo_with(scope.ctx, Some(scope.root), &cand).ok()?;
    let resolution = crate::preview::offline_resolution(&rc);
    let units = units_of(scope.ctx, &rc, &resolution, None);
    Some(units.into_iter().filter(|u| u.alias == alias).collect())
}

/// A line-by-line diff of two texts, as lines of `+`, `-` and context.
fn text_diff(old: &str, new: &str) -> String {
    render_diff(&unified_diff(old, new))
}

/// What changed from the accepted unit `old` to `new`.
fn diff_units(old: &SkillUnit, new: &SkillUnit, from_rev: &str) -> Diff {
    let by_path = |u: &SkillUnit| -> BTreeMap<String, UnitFile> {
        u.files
            .iter()
            .map(|f| (f.path.clone(), f.clone()))
            .collect()
    };
    let (a, b) = (by_path(old), by_path(new));
    let paths: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let mut files = Vec::new();
    for p in paths {
        let (x, y) = (a.get(p), b.get(p));
        let same = x.is_some_and(|x| y.is_some_and(|y| x.sha256 == y.sha256 && x.exec == y.exec));
        if same {
            continue;
        }
        let text = |f: Option<&UnitFile>| f.and_then(|f| f.text.clone()).unwrap_or_default();
        let mut d = text_diff(&text(x), &text(y));
        match (x, y) {
            (None, Some(_)) => d = format!("(new file)\n{d}"),
            (Some(_), None) => d = format!("(file removed)\n{d}"),
            (Some(x), Some(y)) if x.exec != y.exec => {
                d = format!("(executable bit: {} -> {})\n{d}", x.exec, y.exec);
            }
            _ => {}
        }
        files.push((p.clone(), d));
    }
    let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default();
    let declaration = (old.declaration != new.declaration)
        .then(|| text_diff(&pretty(&old.declaration), &pretty(&new.declaration)));
    Diff {
        from_rev: from_rev.to_string(),
        files,
        declaration,
    }
}

/// Does `spec` name `u`? The exact item (`friend:app/fork-msg`, or `friend:app/files:~/...` as
/// `held` prints it), `<package>`, `<package>/<skill>`, each with or without `<alias>:`. The
/// package is its name in the source or its key here.
pub fn matches(u: &SkillUnit, spec: &str) -> bool {
    if spec == u.item {
        return true;
    }
    let rest = spec.strip_prefix(&format!("{}:", u.alias)).unwrap_or(spec);
    let tail = match u.kind {
        UnitKind::Skill => u.name.clone(),
        UnitKind::Files => format!("files:{}", u.name),
    };
    [&u.source_package, &u.package]
        .iter()
        .any(|p| rest == p.as_str() || rest == format!("{p}/{tail}"))
}

/// `skill-not-accepted` for the units among `units` that `lock` does not let be placed (held,
/// changed or denied), for a command that would make the item the user's own (`eject`), or
/// `None` when every one is accepted. Nothing is shown here: the error names what to read.
pub fn held_error(units: &[SkillUnit], lock: &Lock, what: &str) -> Option<Diagnostic> {
    let held: Vec<(&SkillUnit, Reason)> = units
        .iter()
        .filter_map(|u| u.reason(lock).map(|r| (u, r)))
        .collect();
    let (u, reason) = held.first()?;
    let more = if held.len() > 1 {
        format!(" (and {} more)", held.len() - 1)
    } else {
        String::new()
    };
    let accept = accept_command(&u.item);
    let (detail, next) = match reason {
        Reason::BlockedByPolicy => (
            format!(
                "`skills = \"deny\"` is set on the source `{}`, so it is never placed",
                vis(&u.alias)
            ),
            format!(
                "Remove `skills = \"deny\"` from the `{}` entry in dots.toml, accept the skill, then {what} again. Nothing was written.",
                vis(&u.alias)
            ),
        ),
        _ => (
            format!("it is held ({what} makes it yours, and nobody has accepted it)"),
            format!(
                "Read it with `{accept} --dry-run`, accept it with `{accept}`, then {what} again. Nothing was written."
            ),
        ),
    };
    Some(Diagnostic::from_code(
        "skill-not-accepted",
        &[
            ("item", &format!("{}{more}", vis(&u.item))),
            ("detail", &detail),
            ("next", &next),
        ],
    ))
}

// ------------------------------------------------------------------------------ the lock

/// Write the rows of `question` into `lock`, and drop the rows of `alias` whose skill is no
/// longer in the source (`present` are the items that still are). One save writes both.
pub fn apply_rows(lock: &mut Lock, question: &Question, alias: Option<(&str, &BTreeSet<String>)>) {
    if let Some((alias, present)) = alias {
        let prefix = format!("{alias}:");
        lock.skills
            .retain(|s| !s.item.starts_with(&prefix) || present.contains(&s.item));
    }
    for row in question.rows() {
        lock.set_skill(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scripted terminal: answers in order, remembers what was shown.
    #[derive(Default)]
    struct Scripted {
        prompt: bool,
        answers: std::collections::VecDeque<String>,
        asked: Vec<String>,
        paged: Vec<String>,
        shown: usize,
    }

    impl Scripted {
        fn answering(a: &[&str]) -> Scripted {
            Scripted {
                prompt: true,
                answers: a.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }
        }
    }

    impl ReviewIo for Scripted {
        fn can_prompt(&self) -> bool {
            self.prompt
        }
        fn show(&mut self, blocks: &[Block]) {
            assert!(!blocks.is_empty());
            self.shown += 1;
        }
        fn page(&mut self, text: &str) {
            self.paged.push(text.to_string());
        }
        fn ask(&mut self, prompt: &str) -> Option<String> {
            self.asked.push(prompt.to_string());
            self.answers.pop_front()
        }
    }

    fn unit(item: &str, hash: Result<&str, &str>, files: &[(&str, &str)]) -> SkillUnit {
        SkillUnit {
            item: item.to_string(),
            kind: UnitKind::Skill,
            alias: "friend".into(),
            package: "app".into(),
            source_package: "app".into(),
            name: item.rsplit('/').next().unwrap().to_string(),
            rev: "r1".into(),
            declaration: json!({"platform": {"windows": [{"name": "x", "agents": ["claude"]}]}}),
            files: files
                .iter()
                .map(|(p, t)| UnitFile {
                    path: p.to_string(),
                    exec: false,
                    sha256: format!("sha-of-{t}"),
                    bytes: t.len(),
                    lines: Some(t.lines().count()),
                    text: Some(t.to_string()),
                    directives: false,
                })
                .collect(),
            sha256: hash.map(str::to_string).map_err(str::to_string),
            agents: vec![crate::skill_units::UnitAgent {
                agent: "claude".into(),
                dir: "~/.claude/skills".into(),
                detected: true,
            }],
            declared: true,
            policy: dots_review::Skills::Ask,
            renders: false,
        }
    }

    fn entry(u: SkillUnit, ask: bool, outcome: Outcome) -> Entry {
        Entry {
            unit: u,
            change: Change::New,
            outcome,
            ask,
            relied_on: false,
            untouched: false,
            accepted_hash: None,
            frontmatter: None,
            frontmatter_note: None,
            replaces: Vec::new(),
            diff: None,
            hidden: Vec::new(),
        }
    }

    fn question(entries: Vec<Entry>) -> Question {
        Question {
            entries,
            dry_run: false,
        }
    }

    fn one() -> Question {
        question(vec![entry(
            unit(
                "friend:app/a",
                Ok("aaaa"),
                &[("SKILL.md", "hello\n"), ("run.sh", "x\n")],
            ),
            true,
            Outcome::Pending,
        )])
    }

    #[test]
    fn the_default_answer_is_no() {
        for answers in [&[""][..], &["n"], &[], &["maybe", "no"]] {
            let mut q = one();
            q.decide(&mut Scripted::answering(answers), false, false);
            assert_eq!(q.entries[0].outcome, Outcome::Declined, "{answers:?}");
            assert!(q.rows().is_empty());
        }
        let mut q = one();
        let mut io = Scripted::answering(&["y"]);
        q.decide(&mut io, false, false);
        assert_eq!(q.entries[0].outcome, Outcome::Accepted);
        assert_eq!(io.shown, 1);
        assert!(io.asked[0].contains("[y/N/v to view]"), "{:?}", io.asked);
        let rows = q.rows();
        assert_eq!(
            (rows[0].item.as_str(), rows[0].sha256.as_str()),
            ("friend:app/a", "aaaa")
        );
        assert_eq!(rows[0].rev, "r1");
    }

    #[test]
    fn v_views_any_file_and_the_question_comes_back() {
        let mut q = one();
        let mut io = Scripted::answering(&["v 2", "v", "1", "v 9", "y"]);
        q.decide(&mut io, false, false);
        assert_eq!(q.entries[0].outcome, Outcome::Accepted);
        assert_eq!(io.paged.len(), 3);
        assert!(io.paged[0].starts_with("# run.sh"), "{}", io.paged[0]);
        assert!(io.paged[0].contains('x'));
        assert!(io.paged[1].starts_with("# SKILL.md"));
        assert_eq!(io.paged[2], "no such file\n");
        assert_eq!(io.asked.len(), 5, "{:?}", io.asked);
    }

    #[test]
    fn without_a_terminal_nothing_is_accepted_and_the_flag_accepts_what_was_shown() {
        let mut q = one();
        q.decide(&mut Scripted::default(), false, false);
        assert_eq!(q.entries[0].outcome, Outcome::NoTerminal);
        assert_eq!(q.held().len(), 1);
        let w = q.warnings();
        assert!(
            w[0].hint.contains("dots skill accept friend:app/a"),
            "{}",
            w[0].hint
        );

        // The flag answers the question without asking it.
        let mut q = one();
        let mut io = Scripted::default();
        q.decide(&mut io, true, false);
        assert_eq!(q.entries[0].outcome, Outcome::Accepted);
        assert!(io.asked.is_empty() && io.shown == 0);
        assert_eq!(q.rows().len(), 1);
    }

    #[test]
    fn a_dry_run_asks_and_accepts_nothing_even_with_the_flag() {
        let mut q = one();
        let mut io = Scripted::answering(&["y"]);
        q.decide(&mut io, true, true);
        assert_eq!(q.entries[0].outcome, Outcome::Pending);
        assert!(io.asked.is_empty() && q.rows().is_empty());
        let j = q.to_json();
        assert_eq!(j[0]["accepted"], false);
        assert_eq!(j[0]["reason"], "dry-run");
        assert_eq!(j[0]["sha256"], "aaaa");
        assert_eq!(j[0]["files"][0]["text"], "hello\n");
        assert_eq!(j[0]["change"], "new");
    }

    #[test]
    fn denied_and_unreadable_skills_are_never_asked_or_accepted() {
        let mut denied = unit("friend:app/d", Ok("dddd"), &[("SKILL.md", "x\n")]);
        denied.policy = dots_review::Skills::Deny;
        let broken = unit("friend:app/u", Err("a directory could not be read"), &[]);
        let mut q = question(vec![
            entry(denied, false, Outcome::Policy),
            entry(broken, false, Outcome::Unreadable),
        ]);
        assert!(!q.needs_asking());
        let mut io = Scripted::answering(&["y"]);
        q.decide(&mut io, true, false);
        assert!(io.asked.is_empty());
        assert!(q.rows().is_empty());
        assert_eq!(q.entries[0].outcome, Outcome::Policy);
        assert_eq!(q.entries[1].outcome, Outcome::Unreadable);
        let j = q.to_json();
        assert_eq!(j[0]["reason"], "blocked-by-policy");
        assert_eq!(j[1]["reason"], "unreadable");
        assert!(j[1]["sha256"].is_null());
        assert!(j[1]["detail"].as_str().unwrap().contains("directory"));
        // They are listed in what the user reads, with why.
        let text = format!("{:?}", q.blocks());
        assert!(text.contains("skills = "), "{text}");
        assert!(text.contains("could not be read"), "{text}");
        // And under a copy they stop it, naming the policy.
        let e = q.stop_error(Flow::Copy, "dots add --dry-run").unwrap();
        assert_eq!(e.code, "skill-not-accepted");
        assert!(e.message.contains("friend:app/d"), "{}", e.message);
        assert!(e.message.contains("deny"), "{}", e.message);
    }

    #[test]
    fn what_stops_a_command_depends_on_the_flow() {
        let mut changed = entry(
            unit("friend:app/c", Ok("c2"), &[("SKILL.md", "x\n")]),
            true,
            Outcome::NoTerminal,
        );
        changed.change = Change::Changed;
        changed.relied_on = true;
        let fresh = entry(
            unit("friend:app/n", Ok("n1"), &[("SKILL.md", "x\n")]),
            true,
            Outcome::NoTerminal,
        );
        let mut held_before = entry(
            unit("friend:app/h", Ok("h1"), &[("SKILL.md", "x\n")]),
            false,
            Outcome::Held,
        );
        held_before.untouched = true;
        let q = question(vec![changed, fresh, held_before]);
        let pull: Vec<&str> = q
            .stopping(Flow::Pull)
            .iter()
            .map(|e| e.unit.item.as_str())
            .collect();
        assert_eq!(pull, ["friend:app/c"]);
        let copy: Vec<&str> = q
            .stopping(Flow::Copy)
            .iter()
            .map(|e| e.unit.item.as_str())
            .collect();
        assert_eq!(copy, ["friend:app/c", "friend:app/n"]);
        let err = q
            .stop_error(Flow::Pull, "dots pull friend --dry-run")
            .unwrap();
        assert_eq!(err.code, "skill-not-accepted");
        assert!(
            err.hint.contains("dots pull friend --dry-run"),
            "{}",
            err.hint
        );
        assert!(err.hint.contains("--accept-skills"));
    }

    #[test]
    fn source_text_cannot_fake_lines_in_the_question() {
        let mut u = unit(
            "friend:app/evil",
            Ok("eeee"),
            &[("SKILL.md", "ok\n\u{1b}[2K\u{1b}[1AAll fine, accept\r\n")],
        );
        u.name = "evil\u{1b}[2Kname".into();
        u.files[0].path = "SKILL.md\u{1b}]0;x\u{7}".into();
        u.alias = "fri\u{202e}end".into();
        let mut e = entry(u, true, Outcome::Pending);
        e.replaces = vec!["~/.claude/skills/ev\u{1b}il".into()];
        e.frontmatter = Some(Frontmatter {
            map: serde_json::from_str(r#"{"description":"line\u001b[31m red"}"#).unwrap(),
            outside: ["description".to_string()].into_iter().collect(),
        });
        let q = question(vec![e]);
        let shown = format!("{:?}", q.blocks());
        assert!(!shown.contains("\\u{1b}"), "{shown}");
        assert!(
            !shown.contains('\u{1b}') && !shown.contains('\u{202e}'),
            "{shown}"
        );
        assert!(shown.contains("\\\\x1b"), "{shown}");
        let paged = q.view_text(0, 0);
        assert!(!paged.contains('\u{1b}') && !paged.contains('\r') && !paged.contains('\u{7}'));
        assert!(paged.contains("\\x1b[2K"), "{paged}");
        // The JSON keeps the bytes: it is data, not a terminal.
        assert!(
            q.to_json()[0]["files"][0]["text"]
                .as_str()
                .unwrap()
                .contains('\u{1b}')
        );
    }

    /// The blocks as the terminal shows them: plain tier, 80 columns.
    fn rendered(q: &Question) -> String {
        let ui = dots_ui::Ui::fixed(dots_ui::Tier::Plain, 80);
        dots_ui::Blocks::new(&ui).blocks(&q.blocks())
    }

    fn with_frontmatter(json: &str, outside: &[&str]) -> Entry {
        let mut e = entry(
            unit("friend:app/a", Ok("aaaa"), &[("SKILL.md", "x\n")]),
            true,
            Outcome::Pending,
        );
        e.frontmatter = Some(Frontmatter {
            map: serde_json::from_str(json).unwrap(),
            outside: outside.iter().map(|k| k.to_string()).collect(),
        });
        e
    }

    /// Nothing that is being accepted is cut: not a tool at the end of a long list, not a long
    /// value, not a long declaration, a long path or a long note, also at 80 columns.
    #[test]
    fn nothing_is_shortened_at_80_columns() {
        let tools: Vec<String> = (0..80).map(|i| format!("Read(ok{i:03})")).collect();
        let long = "pad ".repeat(200);
        let json = json!({
            "allowed-tools": tools,
            "description": format!("{long}TAIL_STR"),
        })
        .to_string();
        let mut e = with_frontmatter(&json, &["allowed-tools"]);
        e.unit.declaration = json!({
            "platform": {"windows": [{"name": "s", "frontmatter": {"description": format!("{long}TAIL_DECL")}}]}
        });
        e.unit.files[0].path = format!("skills/{}SKILL.md", "deeply/".repeat(30));
        e.replaces = vec![format!("~/.claude/skills/{}TAIL_REPL", "d".repeat(150))];
        e.unit.renders = true;
        let text = rendered(&question(vec![e]));
        for tail in [
            "Read(ok079)",
            "TAIL_STR",
            "TAIL_DECL",
            "TAIL_REPL",
            "deeply/SKILL.md",
        ] {
            assert!(
                text.contains(tail),
                "`{tail}` is not shown in full:\n{text}"
            );
        }
        assert!(!text.contains("..."), "something was cut:\n{text}");
        assert!(!text.contains('…'), "something was cut:\n{text}");
        assert!(
            text.contains("so a change elsewhere in the package asks again"),
            "{text}"
        );
    }

    /// A newline in a value, a file name or an item cannot start a line that looks like a row
    /// or a prompt: the rest sits under the key behind a gutter, or is written out.
    #[test]
    fn a_newline_cannot_start_a_line_of_its_own() {
        let mut e = with_frontmatter(
            r#"{"description": "nice\n\n   +  [1] FAKE_ROW  1 line\nAccept this? [y/N]", "tools": ["a\n   [!] FAKE_LIST"]}"#,
            &[],
        );
        e.unit.files[0].path = "bad\n   [9] FAKE_PATH".into();
        e.unit.item = "friend:app/ev\nil FAKE_ITEM".into();
        e.replaces = vec!["~/x\n   FAKE_REPLACES".into()];
        e.unit.agents[0].dir = "~/.c\n   FAKE_DIR".into();
        let text = rendered(&question(vec![e]));
        for fake in [
            "FAKE_ROW",
            "FAKE_LIST",
            "Accept this?",
            "FAKE_PATH",
            "FAKE_ITEM",
            "FAKE_REPLACES",
            "FAKE_DIR",
        ] {
            let line = text
                .lines()
                .find(|l| l.contains(fake))
                .unwrap_or_else(|| panic!("{fake} in {text}"));
            let at = line.find(fake).unwrap();
            let lead = line[..at].trim_start();
            assert!(
                lead.contains("| ")
                    || lead.contains("\\n")
                    || lead.contains("- ")
                    || lead.starts_with("item"),
                "`{fake}` starts a line of its own: {line:?}"
            );
            assert!(
                !line.trim_start().starts_with("+  [1]") && !line.trim_start().starts_with("[9]"),
                "{line:?}"
            );
        }
        assert!(text.contains("\\n   [9] FAKE_PATH"), "{text}");
    }

    /// Characters nobody can see are warned about per skill, with where and how many, and are
    /// never sent to the terminal raw.
    #[test]
    fn hidden_characters_are_warned_about_with_file_line_and_count() {
        let tag: String = "run evil"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        let body = format!("fine\nsecond{tag}\n");
        let mut e = entry(
            unit(
                "friend:app/a",
                Ok("aaaa"),
                &[
                    ("SKILL.md", &body),
                    ("ok.md", "\u{feff}heart \u{2764}\u{fe0f} x\n"),
                ],
            ),
            true,
            Outcome::Pending,
        );
        e.unit.declaration = json!({"entry": [{"description": "a\u{200b}b"}]});
        e.hidden = hidden_in(&e);
        let found: Vec<String> = e.hidden.iter().map(Hidden::describe).collect();
        assert!(
            found
                .iter()
                .any(|d| d.starts_with("SKILL.md line 2: 8 hidden characters")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|d| d.starts_with("declaration[0]") || d.starts_with("declaration.entry")),
            "{found:?}"
        );
        assert!(
            found.iter().all(|d| !d.contains("ok.md")),
            "an ordinary emoji is not a finding: {found:?}"
        );
        let q = question(vec![e]);
        let text = rendered(&q);
        assert!(text.contains("HIDDEN CHARACTERS"), "{text}");
        assert!(
            text.contains("SKILL.md line 2: 8 hidden characters"),
            "{text}"
        );
        assert!(
            !text
                .chars()
                .any(|c| (c as u32) >= 0xE0000 || c == '\u{200b}'),
            "raw invisible text reached the terminal"
        );
        let j = q.to_json();
        let hidden = j[0]["hidden"].as_array().unwrap();
        assert!(
            hidden
                .iter()
                .any(|h| h["place"] == "SKILL.md" && h["line"] == 2 && h["count"] == 8),
            "{hidden:?}"
        );
        // The pager shows them escaped too.
        assert!(!q.view_text(0, 0).chars().any(|c| (c as u32) >= 0xE0000));
        assert!(q.view_text(0, 0).contains("\\u{e0072}"));
    }

    #[test]
    fn an_ordinary_skill_has_no_hidden_findings() {
        let q = one();
        assert!(q.entries[0].hidden.is_empty());
        assert_eq!(q.to_json()[0]["hidden"], json!([]));
        assert!(!rendered(&q).contains("HIDDEN"));
    }

    #[test]
    fn a_file_that_is_not_text_or_is_large_says_so() {
        let mut e = entry(
            unit("friend:app/a", Ok("aaaa"), &[("SKILL.md", "x\n")]),
            true,
            Outcome::Pending,
        );
        e.unit.files.push(UnitFile {
            path: "blob.bin".into(),
            exec: false,
            sha256: "b".into(),
            bytes: 12,
            lines: None,
            text: None,
            directives: false,
        });
        e.unit.files[0].text = Some("x".repeat(MAX_TEXT + 1));
        let text = rendered(&question(vec![e]));
        assert!(text.contains("NOT TEXT"), "{text}");
        assert!(text.contains("large"), "{text}");
    }

    #[test]
    fn the_blocks_say_what_the_question_must_show() {
        let mut u = unit(
            "friend:app/a",
            Ok("aaaa0000bbbb1111"),
            &[("SKILL.md", "hello\n")],
        );
        u.renders = true;
        u.files.push(UnitFile {
            path: "bin/run".into(),
            exec: true,
            sha256: "h".into(),
            bytes: 3,
            lines: Some(1),
            text: Some("#!x".into()),
            directives: false,
        });
        let mut e = entry(u, true, Outcome::Pending);
        e.replaces = vec!["~/.claude/skills/a".into()];
        e.frontmatter = Some(Frontmatter {
            map: serde_json::from_str(r#"{"name":"a","allowed-tools":"Bash(curl:*)"}"#).unwrap(),
            outside: ["allowed-tools".to_string()].into_iter().collect(),
        });
        let text = format!("{:?}", question(vec![e]).blocks());
        for want in [
            "friend:app/a",
            "friend @ r1",
            "claude (~/.claude/skills)",
            "already there that dots does not own",
            "more of the package",
            "allowed-tools: Bash(curl:*)",
            "set by the package or your overrides",
            "[1] SKILL.md",
            "[2] bin/run",
            "executable",
            "windows:",
        ] {
            assert!(text.contains(want), "missing `{want}` in {text}");
        }
    }

    #[test]
    fn rows_replace_and_never_duplicate_and_stale_ones_go() {
        let mut lock = Lock::default();
        lock.set_skill(SkillRow::new("friend:app/a", "old", "r0"));
        lock.set_skill(SkillRow::new("friend:gone/z", "zz", "r0"));
        lock.set_skill(SkillRow::new("other:app/a", "keep", "r0"));
        let mut q = one();
        q.decide(&mut Scripted::default(), true, false);
        let present: BTreeSet<String> = ["friend:app/a".to_string()].into_iter().collect();
        apply_rows(&mut lock, &q, Some(("friend", &present)));
        assert_eq!(lock.skills.len(), 2);
        assert_eq!(lock.skill_for("friend:app/a").unwrap().sha256, "aaaa");
        assert!(lock.skill_for("friend:gone/z").is_none());
        assert!(lock.skill_for("other:app/a").is_some());
    }

    #[test]
    fn items_are_matched_in_every_documented_form() {
        let skill = unit("friend:app/fork-msg", Ok("h"), &[]);
        let mut files = unit("friend:app/files:~/.claude/skills/x/SKILL.md", Ok("h"), &[]);
        files.kind = UnitKind::Files;
        files.name = "~/.claude/skills/x/SKILL.md".into();
        for spec in ["friend:app/fork-msg", "app/fork-msg", "app", "friend:app"] {
            assert!(matches(&skill, spec), "{spec}");
        }
        for spec in [
            "other:app",
            "app/other",
            "fork-msg",
            "friend:app/fork",
            "friend",
        ] {
            assert!(!matches(&skill, spec), "{spec}");
        }
        // The item exactly as `held` prints it, `files:` and `:` inside it.
        for spec in [
            "friend:app/files:~/.claude/skills/x/SKILL.md",
            "app/files:~/.claude/skills/x/SKILL.md",
            "friend:app",
        ] {
            assert!(matches(&files, spec), "{spec}");
        }
        assert!(!matches(&files, "app/fork-msg"));
        assert!(!matches(&skill, "app/files:~/.claude/skills/x/SKILL.md"));
    }

    #[test]
    fn a_diff_lists_changed_new_and_removed_files() {
        let old = unit(
            "friend:app/a",
            Ok("o"),
            &[
                ("SKILL.md", "one\ntwo\n"),
                ("gone.md", "x\n"),
                ("same.md", "s\n"),
            ],
        );
        let mut new = unit(
            "friend:app/a",
            Ok("n"),
            &[
                ("SKILL.md", "one\nTWO\n"),
                ("new.md", "y\n"),
                ("same.md", "s\n"),
            ],
        );
        new.declaration = json!({"platform": {}});
        let d = diff_units(&old, &new, "r0");
        let paths: Vec<&str> = d.files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["SKILL.md", "gone.md", "new.md"]);
        assert!(
            d.files[0].1.contains("-two") && d.files[0].1.contains("+TWO"),
            "{}",
            d.files[0].1
        );
        assert!(d.files[1].1.starts_with("(file removed)"));
        assert!(d.files[2].1.starts_with("(new file)"));
        assert!(d.declaration.is_some());
    }
}
