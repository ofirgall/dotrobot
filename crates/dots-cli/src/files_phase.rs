//! The real files phase: a package's `[[files]]` entries go through `dots-files`
//! (`resolve_entry` -> `plan` -> `apply`) and surface as the engine's [`FileStep`]s.
//!
//! The engine's step is a summary (package, destination, mode, action, one-line detail) plus an
//! opaque [`Payload`] holding the full `dots_files::FileStep`; `apply` takes that back out.
//! Steps that would change nothing are not planned at all, so a converged machine has an
//! empty plan.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use dots_core::{Diagnostic, Dirs};
use dots_engine::{FileStep, FileStepResult, FilesPhase, FilesRequest, Payload};
use dots_env::{Contribution, EnvCtx, Shell};
use dots_facts::{Condition, EvalCtx};
use dots_files::{
    Action, BackupKind, FilesCtx, Ledger, Mode, OutcomeStatus, expand_path, resolve_path_vars,
};
use dots_resolve::Resolution;
use serde_json::json;

use crate::context::RepoCtx;

/// What a planned step carries back to `apply`.
enum Planned {
    File(Box<dots_files::FileStep>),
    /// The `[env]` files and the single rc inject, as one step.
    Env,
    /// A file whose `dst` uses a variable its package's provider fills once the package is
    /// installed (`{plugin_config}`): resolved again when its turn comes.
    Deferred(String),
}

pub struct RepoFiles<'a> {
    pub dirs: &'a Dirs,
    pub rc: &'a RepoCtx,
    pub resolution: &'a Resolution,
}

/// `~/x` for paths under home.
fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", dots_core::paths::slashed(rest)),
        Err(_) => p.display().to_string(),
    }
}

fn mode_word(m: Mode) -> &'static str {
    match m {
        Mode::Link => "link",
        Mode::Copy => "copy",
        Mode::Render => "render",
        Mode::Inject => "inject",
        Mode::Dir => "dir",
        Mode::Terminfo => "terminfo",
        Mode::Reverse => "reverse",
    }
}

fn action_word(a: Action) -> &'static str {
    match a {
        Action::Unchanged => "unchanged",
        Action::Create => "create",
        Action::Update => "update",
        Action::Replace => "replace",
        Action::Remove => "remove",
        Action::Failed => "failed",
    }
}

fn message(d: &Diagnostic) -> String {
    // A required setting without a value says what to run: `msg → dots config set ...`.
    if d.code == "setting-required" {
        format!("{} \u{2192} {}", d.message, d.hint)
    } else {
        d.message.clone()
    }
}

impl RepoFiles<'_> {
    fn ctx(&self, req: &FilesRequest<'_>) -> FilesCtx {
        let mut c = self.base_ctx(req.home, req.state_dir, req.run_id);
        c.dry_run = req.dry_run;
        c
    }

    /// The files context shared by `apply`, `plan` and `status`, so they cannot disagree.
    pub fn base_ctx(&self, home: &Path, state_dir: &Path, run_id: &str) -> FilesCtx {
        let rc = self.rc;
        let mut c = FilesCtx::new(home, state_dir, &rc.m.root, &rc.m.ident.id, run_id);
        c.chain = rc.chain.levels().to_vec();
        if matches!(rc.m.facts.os.as_str(), "macos" | "linux" | "windows") {
            c.os = rc.m.facts.os.clone();
        }
        c.vars = resolve_path_vars(&rc.repo.manifest.paths, &c.chain);
        let facts: serde_json::Map<String, serde_json::Value> =
            rc.m.facts
                .entries()
                .into_iter()
                .map(|(n, v, _)| (n, v.to_json()))
                .collect();
        c.template_vars = json!({
            "os": rc.m.facts.os,
            "arch": rc.m.facts.arch,
            "hostname": rc.m.facts.hostname,
            "user": rc.m.facts.user,
            "tags": rc.m.machine.tags,
            "platform": c.chain,
            "facts": facts,
        });
        // Package settings: every applicable value with a name `<pkg>.<key>` (a file reads its
        // own package's as `setting.x`, others as `settings.<pkg>.x`), and the same in
        // `template_vars.settings` for jinja layers.
        let settings = crate::config_cmd::settings_for(rc);
        c.settings = settings
            .iter()
            .filter(|s| s.applies)
            .filter_map(|s| {
                Some(dots_files::SettingUse {
                    name: s.id(),
                    value: s.value()?.clone(),
                    scope: s.scope()?.as_str().to_string(),
                    secret: s.secret(),
                })
            })
            .collect();
        c.template_vars["settings"] = settings.vars("")["settings"].clone();
        // Conditions in `dots:if` directives and `[[files.set]] when`.
        c.cond = Some(std::sync::Arc::new(dots_files::CondEnv {
            facts: rc.m.facts.clone(),
            chain: rc.chain.clone(),
            tags: rc.m.machine.tags.iter().cloned().collect(),
            declared_tags: rc.repo.manifest.tags.keys().cloned().collect(),
        }));
        c
    }

    /// Conditions that can read package settings (`setting.x` is the lookup's own package).
    pub fn when_with<'s>(
        &'s self,
        settings: &'s dyn dots_facts::SettingLookup,
    ) -> impl Fn(&str) -> Result<bool, String> + 's {
        let tags: BTreeSet<String> = self.rc.m.machine.tags.iter().cloned().collect();
        let declared: BTreeSet<String> = self.rc.repo.manifest.tags.keys().cloned().collect();
        move |src: &str| {
            Condition::parse(src)
                .and_then(|c| {
                    c.eval(&EvalCtx {
                        facts: &self.rc.m.facts,
                        chain: &self.rc.chain,
                        tags: &tags,
                        declared_tags: &declared,
                        settings,
                    })
                })
                .map_err(|e| e.message)
        }
    }

    /// The override scopes of a file, lowest first: the repo's `overrides/`, the machine
    /// profile's and this machine's own.
    pub fn override_scopes(&self) -> Vec<std::path::PathBuf> {
        let root = &self.rc.m.root;
        let mut scopes = vec![root.join("overrides")];
        if let Some(profile) = &self.rc.m.machine.profile {
            scopes.push(root.join("machines").join(profile).join("overrides"));
        }
        scopes.push(self.dirs.config.join("overrides"));
        scopes
    }

    /// The repo-override, machine-profile and machine-override layers of one file, lowest
    /// first, for those whose path exists, each followed by the `*.patch` over the file in the
    /// same scope when there is one. The path is `overrides/` +
    /// [`dots_files::override_layer_rel`] (or `override_patch_rel`) of the resolved destination
    /// under each scope.
    pub fn extra_layers(
        &self,
        pkg: &str,
        entry: &dots_model::FileEntry,
        ctx: &FilesCtx,
    ) -> Vec<dots_files::LayerSrc> {
        let Some(dst) = dots_files::entry_dst(entry, ctx) else {
            return vec![];
        };
        let rel = dots_files::override_layer_rel(pkg, &dst, &ctx.home);
        let patch_rel = dots_files::override_patch_rel(pkg, &dst, &ctx.home);
        let root = &self.rc.m.root;
        let mut out = Vec::new();
        for scope in self.override_scopes() {
            for r in [&rel, &patch_rel] {
                let path = scope.join(r);
                if path.is_file() {
                    out.push(dots_files::LayerSrc {
                        label: dots_core::paths::slashed(path.strip_prefix(root).unwrap_or(&path)),
                        path,
                    });
                }
            }
        }
        out
    }

    /// The file and line of `entry`'s `poke` key: the override that set it when one did, else
    /// the package's own `package.toml` (`index` is the entry's place in `[[files]]`).
    pub fn poke_location(
        &self,
        pkg: &dots_model::Package,
        entry: &dots_model::FileEntry,
        index: Option<usize>,
    ) -> (String, Option<u32>) {
        let own = pkg.dir.join("package.toml").display().to_string();
        if let (Some(info), Some(dots_model::PlatformString::Plain(dst))) =
            (&self.rc.repo.effective, &entry.dst)
            && let Some(l) = info
                .objects
                .get(&format!("pkg:{}", pkg.name))
                .and_then(|o| o.prov.get(&format!("files.{dst}.poke")))
            && l.source.scope != dots_model::Scope::Definition
        {
            let f = Path::new(&l.source.file);
            let file = if f.is_absolute() {
                f.to_path_buf()
            } else {
                self.rc.m.root.join(f)
            };
            return (file.display().to_string(), l.line);
        }
        let line = index.and_then(|i| {
            ["poke", "mode", ""].iter().find_map(|k| {
                let key = if k.is_empty() {
                    format!("files.{i}")
                } else {
                    format!("files.{i}.{k}")
                };
                pkg.spans.get(&key).map(|p| p.0)
            })
        });
        (own, line)
    }

    /// The errors rendering the files of `packages` raises (`patch-does-not-apply` and the like):
    /// what `dots pull` checks before it moves a pin. Nothing is written.
    ///
    /// Skills that are held (not accepted yet) are rendered too: whether an override or a patch
    /// still fits the content is a fact about the content, and asking for acceptance is
    /// another step.
    pub fn render_failures(&self, packages: &[String], dirs: &Dirs) -> Vec<Diagnostic> {
        let ctx = self.base_ctx(&dirs.home, &dirs.state, "pull");
        let (steps, _) = self.desired_with(packages, &ctx, false);
        steps.into_iter().filter_map(|s| s.error).collect()
    }

    /// Every `[[files]]` entry of `packages` resolved (conditions evaluated, layers found),
    /// plus the entries that could not be, plus the built-in watcher's unit (an owned `copy`
    /// of package `@dots`) while a desired file has `poke`. `apply`, `plan` and `status` all
    /// go through this.
    ///
    /// Entries of a followed skill that is not accepted are dropped and returned as `held`
    /// (`skill_units`): they are no longer desired, so an installed copy goes through the
    /// ordinary removal path.
    pub fn resolved_files(&self, packages: &[String], ctx: &FilesCtx) -> ResolvedFiles<'_> {
        self.resolved_files_with(packages, ctx, true)
    }

    /// The files of `packages` as [`Self::resolved_files`], held skills included: what they
    /// would place, for showing it before it is accepted. Nothing is placed from this.
    pub fn ungated_files(&self, packages: &[String], ctx: &FilesCtx) -> ResolvedFiles<'_> {
        self.resolve_packages(packages, ctx, false)
    }

    fn resolved_files_with(
        &self,
        packages: &[String],
        ctx: &FilesCtx,
        gated: bool,
    ) -> ResolvedFiles<'_> {
        let mut out = self.resolve_packages(packages, ctx, gated);
        match self.watcher_unit(packages, &out.files, ctx) {
            Ok(Some(f)) => out.files.push(f),
            Ok(None) => {}
            Err(d) => out.failures.push((
                dots_services::watcher::OWNER.to_string(),
                Cow::Owned(dots_model::FileEntry::default()),
                d,
            )),
        }
        out
    }

    /// Is any desired file marked `poke`? `scoped` are the resolved files of `packages`; the
    /// other active packages with a `poke` entry are resolved too, so a targeted run agrees
    /// with a full one.
    pub fn poke_wanted(
        &self,
        packages: &[String],
        scoped: &[dots_files::ResolvedFile],
        ctx: &FilesCtx,
    ) -> bool {
        if scoped.iter().any(|f| f.poke) {
            return true;
        }
        let others: Vec<String> = self
            .resolution
            .order
            .iter()
            .filter(|n| {
                !packages.contains(*n) && self.resolution.get(n).is_some_and(|p| p.is_active())
            })
            .filter(|n| {
                self.rc
                    .repo
                    .packages
                    .get(*n)
                    .is_some_and(|p| p.files.iter().any(|f| f.poke))
            })
            .cloned()
            .collect();
        !others.is_empty()
            && self
                .resolve_packages(&others, ctx, true)
                .files
                .iter()
                .any(|f| f.poke)
    }

    /// The manager of the built-in watcher, when it is wanted (see [`Self::poke_wanted`]) and
    /// this OS has one.
    pub fn wants_watcher(
        &self,
        packages: &[String],
        scoped: &[dots_files::ResolvedFile],
        ctx: &FilesCtx,
    ) -> Option<dots_services::Manager> {
        let manager = crate::services_phase::watch_manager(&ctx.os)?;
        self.poke_wanted(packages, scoped, ctx).then_some(manager)
    }

    /// The watcher's unit as an owned `copy` file of `@dots`. The text is rendered in memory
    /// (planning writes nothing); only the apply writes it to the unit directory.
    fn watcher_unit(
        &self,
        packages: &[String],
        scoped: &[dots_files::ResolvedFile],
        ctx: &FilesCtx,
    ) -> Result<Option<dots_files::ResolvedFile>, Diagnostic> {
        let Some(manager) = self.wants_watcher(packages, scoped, ctx) else {
            return Ok(None);
        };
        let (Some(text), Some(file)) = (
            crate::services_phase::watch_unit_text(manager, self.dirs),
            dots_services::watcher::unit_file(manager),
        ) else {
            return Ok(None);
        };
        let Some(dst) = dots_services::unit_dst(manager, &ctx.home, file) else {
            return Ok(None);
        };
        Ok(Some(dots_files::ResolvedFile {
            package: dots_services::watcher::OWNER.to_string(),
            mode: Mode::Copy,
            dst,
            src: None,
            layers: Vec::new(),
            format: "text".into(),
            kind: None,
            template: None,
            merge: Default::default(),
            poke: false,
            comment: "#".into(),
            extras: Default::default(),
            integrity: Some(dots_files::Policy::Enforce),
            inline: Some(text.into_bytes()),
        }))
    }

    /// The files context of `name`'s entries: the provider's variables (`{plugin_config}`)
    /// filled in when it has any.
    fn package_ctx<'c>(&self, name: &str, ctx: &'c FilesCtx) -> Cow<'c, FilesCtx> {
        match self.resolution.get(name).and_then(|r| r.chosen_provider()) {
            Some(choice) => {
                let vars = crate::providers::provider_vars(
                    &self.rc.repo,
                    name,
                    &choice.id,
                    &self.rc.m.facts,
                    &ctx.home,
                );
                if vars.is_empty() {
                    Cow::Borrowed(ctx)
                } else {
                    let mut c = ctx.clone();
                    c.vars.extend(vars);
                    Cow::Owned(c)
                }
            }
            None => Cow::Borrowed(ctx),
        }
    }

    /// [`Self::resolved_files`] without the built-in watcher unit. `gated` is false for the
    /// questions that look at content whether or not it may be placed.
    fn resolve_packages(
        &self,
        packages: &[String],
        ctx: &FilesCtx,
        gated: bool,
    ) -> ResolvedFiles<'_> {
        let settings = crate::config_cmd::settings_for(self.rc);
        let mut out = ResolvedFiles::default();
        // A file several packages contribute to (`mode = "fragment"`) is assembled from every
        // active package, also those outside this run, so a targeted apply cannot drop a part.
        let outside: Vec<&String> = self
            .resolution
            .order
            .iter()
            .filter(|n| {
                !packages.contains(*n) && self.resolution.get(n).is_some_and(|p| p.is_active())
            })
            .collect();
        // The units of every followed package (`skill_units`): what it may place is decided
        // there, from its own definition at the pin and the acceptances of the lock.
        let env = crate::skill_units::Env {
            dirs: self.dirs,
            rc: self.rc,
            resolution: Some(self.resolution),
        };
        let mut gates: std::collections::BTreeMap<String, crate::skill_units::PackageUnits> =
            Default::default();
        if gated {
            for name in packages.iter().chain(outside.iter().copied()) {
                let Some(pkg) = self.rc.repo.packages.get(name) else {
                    continue;
                };
                if pkg.followed.is_none() {
                    continue;
                }
                let pctx = self.package_ctx(name, ctx);
                let unit = crate::services_phase::unit_entry(self.rc, self.resolution, name);
                let entries: Vec<&dots_model::FileEntry> =
                    pkg.files.iter().chain(unit.as_ref()).collect();
                if let Some(g) =
                    crate::skill_units::PackageUnits::build(&env, name, pkg, &entries, &pctx, false)
                {
                    gates.insert(name.clone(), g);
                }
            }
        }
        // Who places which skill where, over every active package (in this run or not): two
        // declarations of one skill for one agent place neither. A held skill claims nothing.
        let mut claims = crate::agent_skill::SkillClaims::default();
        for name in packages.iter().chain(outside.iter().copied()) {
            let Some(pkg) = self.rc.repo.packages.get(name) else {
                continue;
            };
            if pkg.skills.is_empty() && !pkg.providers.contains_key("agent-skill") {
                continue;
            }
            let lookup = settings.lookup(name);
            let when = self.when_with(&lookup);
            let places: Vec<_> = self
                .skill_places(
                    name,
                    pkg,
                    ctx,
                    &when,
                    &mut crate::agent_skill::Gate {
                        units: gates.get(name),
                        held: &mut Vec::new(),
                    },
                )
                .into_iter()
                .filter_map(Result::ok)
                .collect();
            claims.add(name, &places, &ctx.home);
        }
        let scoped = packages.iter().map(|n| (n, true));
        for (name, in_scope) in scoped.chain(outside.into_iter().map(|n| (n, false))) {
            let Some(pkg) = self.rc.repo.packages.get(name) else {
                continue;
            };
            // Variables the package's provider fills for its `dst`s (`{plugin_config}`).
            let provider_ctx = self.package_ctx(name, ctx);
            let ctx: &FilesCtx = &provider_ctx;
            let gate = gates.get(name);
            let lookup = settings.lookup(name);
            let when = self.when_with(&lookup);
            // A required setting without a value blocks this package's files, and only its.
            let blocked = settings
                .missing(name)
                .first()
                .map(|s| Diagnostic::from_code("setting-required", &[("setting", &s.id())]));
            // A service's `unit` is one more owned file: linked into the manager's unit dir.
            let unit = crate::services_phase::unit_entry(self.rc, self.resolution, name);
            // Entries of a skill (see `agent_skill`) carry `Some(frontmatter overrides)` on its
            // SKILL.md and `Some(None)` on its other files.
            let mut entries: Vec<(Cow<dots_model::FileEntry>, Option<Option<_>>)> = pkg
                .files
                .iter()
                .map(Cow::Borrowed)
                .chain(unit.map(Cow::Owned))
                .map(|e| (e, None))
                .collect();
            if in_scope {
                let skills = self.skill_files(
                    name,
                    pkg,
                    ctx,
                    &when,
                    &claims,
                    &mut crate::agent_skill::Gate {
                        units: gate,
                        held: &mut out.held,
                    },
                );
                entries.extend(
                    skills
                        .files
                        .into_iter()
                        .map(|f| (Cow::Owned(f.entry), Some(f.frontmatter))),
                );
                for (skill, d) in skills.failures {
                    let stub = dots_model::FileEntry {
                        dst: Some(dots_model::PlatformString::Plain(format!(
                            "(skill {skill})"
                        ))),
                        ..Default::default()
                    };
                    out.failures.push((name.clone(), Cow::Owned(stub), d));
                }
            }
            for (entry, skill_md) in entries {
                if !in_scope && entry.mode.as_deref() != Some("fragment") {
                    continue;
                }
                // A followed file that writes into an agent's skills directory is a skill
                // like any other. (The files a skill expands to are already checked.)
                if skill_md.is_none()
                    && let Some(g) = gate
                    && let Err(h) = g.check_entry(&entry, &self.rc.lock)
                {
                    if in_scope && !out.held.iter().any(|x| x.item == h.item) {
                        out.held.push(*h);
                    }
                    continue;
                }
                if let Some(d) = &blocked {
                    out.failures.push((name.clone(), entry, d.clone()));
                    continue;
                }
                let extra = self.extra_layers(name, &entry, ctx);
                match dots_files::resolve_entry(name, &pkg.dir, &entry, ctx, &when, &extra) {
                    Ok(None) => {}
                    Ok(Some(mut f)) => {
                        f.integrity = package_policy(pkg);
                        if let Some(fm) = skill_md {
                            // Skills are code for the agent: enforced unless the package says so.
                            f.integrity = f.integrity.or(Some(dots_files::Policy::Enforce));
                            f.extras.frontmatter = fm.unwrap_or_default();
                        }
                        out.files.push(f);
                    }
                    Err(d) if d.code == "poke-not-link" => {
                        // Located at the `poke` key, in the package or the override that set it.
                        let index = pkg.files.iter().position(|e| std::ptr::eq(e, &*entry));
                        let (file, line) = self.poke_location(pkg, &entry, index);
                        let d =
                            dots_files::lint_poke(name, &entry, &extra, (&file, line)).unwrap_or(d);
                        out.failures.push((name.clone(), entry, d))
                    }
                    Err(d) => out.failures.push((name.clone(), entry, d)),
                }
            }
        }
        if out
            .failures
            .iter()
            .any(|(_, e, _)| e.mode.as_deref() == Some("fragment"))
        {
            // One contribution is missing, so the assembled file would be wrong: leave it be.
            out.files.retain(|f| f.extras.fragment.is_none());
        } else {
            out.files = dots_files::compose_fragments(std::mem::take(&mut out.files));
        }
        out
    }

    /// Every file step of `packages`, unchanged ones included, plus the packages whose entries
    /// could not all be resolved.
    fn desired(
        &self,
        packages: &[String],
        ctx: &FilesCtx,
    ) -> (Vec<dots_files::FileStep>, BTreeSet<String>) {
        self.desired_with(packages, ctx, true)
    }

    fn desired_with(
        &self,
        packages: &[String],
        ctx: &FilesCtx,
        gated: bool,
    ) -> (Vec<dots_files::FileStep>, BTreeSet<String>) {
        let r = self.resolved_files_with(packages, ctx, gated);
        let mut steps = Vec::new();
        let mut unresolved = BTreeSet::new();
        // Keep package order: one entry at a time, as before.
        for f in &r.files {
            steps.extend(dots_files::plan(std::slice::from_ref(f), ctx));
        }
        for (name, entry, d) in r.failures {
            unresolved.insert(name.clone());
            if entry.mode.as_deref() == Some("fragment") {
                unresolved.insert(dots_files::FRAGMENT_OWNER.to_string());
            }
            steps.push(unresolved_step(&name, &entry, d, ctx));
        }
        hold_back_patch_failures(&mut steps, &mut unresolved);
        (steps, unresolved)
    }
}

/// The outcome of [`RepoFiles::resolved_files`].
#[derive(Default)]
pub struct ResolvedFiles<'a> {
    pub files: Vec<dots_files::ResolvedFile>,
    /// Package, entry and why it could not be resolved.
    pub failures: Vec<(String, Cow<'a, dots_model::FileEntry>, Diagnostic)>,
    /// Followed skills (and files into a skills directory) that are not placed, and why.
    pub held: Vec<crate::skill_units::Held>,
}

/// The package's explicit `integrity = "warn" | "enforce"`; author pins and no key leave the
/// default for the kind of file (`ResolvedFile::policy`).
fn package_policy(pkg: &dots_model::Package) -> Option<dots_files::Policy> {
    match &pkg.integrity {
        Some(dots_model::Integrity::Policy(s)) => dots_files::Policy::parse(s),
        _ => None,
    }
}

/// A step standing for an entry that could not even be resolved.
fn unresolved_step(
    package: &str,
    entry: &dots_model::FileEntry,
    error: Diagnostic,
    ctx: &FilesCtx,
) -> dots_files::FileStep {
    let dst = match &entry.dst {
        Some(dots_model::PlatformString::Plain(s)) => expand_path(s, ctx).unwrap_or(s.into()),
        _ => "(unresolved)".into(),
    };
    dots_files::FileStep {
        package: package.into(),
        dst,
        mode: match entry.mode.as_deref() {
            Some("copy") => Mode::Copy,
            Some("render" | "fragment") => Mode::Render,
            Some("inject") => Mode::Inject,
            Some("dir") => Mode::Dir,
            Some("terminfo") => Mode::Terminfo,
            Some("reverse") => Mode::Reverse,
            _ => Mode::Link,
        },
        action: Action::Failed,
        from: None,
        backup: BackupKind::None,
        link_target: None,
        gen_path: None,
        src: None,
        sha256: None,
        layers: vec![],
        marker: None,
        comment: None,
        error: Some(error),
        poke: false,
        enforce: false,
        content: None,
        exec: false,
        relink: false,
    }
}

fn detail(s: &dots_files::FileStep, root: &Path) -> String {
    let rel = |p: &Path| dots_core::paths::slashed(p.strip_prefix(root).unwrap_or(p));
    let mut d = if let Some(e) = &s.error {
        message(e)
    } else if s.action == Action::Remove {
        "no longer declared".to_string()
    } else {
        match s.mode {
            Mode::Link => format!("-> {}", s.src.as_deref().map(rel).unwrap_or_default()),
            Mode::Copy => format!("from {}", s.src.as_deref().map(rel).unwrap_or_default()),
            Mode::Render => format!("{} layer(s): {}", s.layers.len(), s.layers.join(" + ")),
            Mode::Inject => format!("block `{}`", s.marker.as_deref().unwrap_or("")),
            Mode::Dir => "directory".to_string(),
            Mode::Reverse => format!("-> {}", s.src.as_deref().map(rel).unwrap_or_default()),
            Mode::Terminfo => format!(
                "tic -x -o {}",
                s.dst
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ),
        }
    };
    match s.backup {
        BackupKind::None => {}
        _ if s.mode == Mode::Inject && s.from == Some(dots_files::FileState::Conflict) => {
            let to = std::fs::read_link(&s.dst)
                .map(|t| t.display().to_string())
                .unwrap_or_default();
            d.push_str(&format!(
                "; target is a symlink to {to} not managed by dots, backed up first"
            ));
        }
        _ => d.push_str("; existing file backed up first"),
    }
    d
}

impl RepoFiles<'_> {
    /// `[env]` of every active package, in resolution order (not just this run's scope, so a
    /// targeted apply never drops the others' variables).
    fn contributions(&self) -> Vec<Contribution> {
        self.resolution
            .order
            .iter()
            .filter(|n| self.resolution.get(n).is_some_and(|p| p.is_active()))
            .filter_map(|n| {
                let pkg = self.rc.repo.packages.get(n)?;
                let e = &pkg.env;
                (!e.path.is_empty() || !e.vars.is_empty() || !e.source.is_empty())
                    .then(|| Contribution::new(n.clone(), e.clone()))
            })
            .collect()
    }

    fn shell(&self) -> Option<Shell> {
        std::env::var("SHELL")
            .ok()
            .and_then(|s| Shell::detect(&s))
            .or_else(|| Shell::detect(&self.rc.m.facts.shell))
            // A Windows session reached through cmd.exe (or any shell dots has no env file
            // for) still has PowerShell as the shell people use.
            .or_else(|| (self.rc.m.facts.os == "windows").then_some(Shell::PowerShell))
    }

    /// Is `d` the failure of a `dst` that waits for a variable its package's provider fills?
    fn waits_for_provider(&self, package: &str, d: &Diagnostic) -> bool {
        let Some(var) = d
            .message
            .split("unknown name `")
            .nth(1)
            .and_then(|r| r.split('`').next())
        else {
            return false;
        };
        self.resolution
            .get(package)
            .and_then(|r| r.chosen_provider())
            .and_then(|c| crate::providers::custom_def(&self.rc.repo, package, &c.id))
            .is_some_and(|def| def.vars.contains_key(var))
    }

    /// Resolve a deferred package's files again (the provider's variables have values now) and
    /// apply what is still to do.
    fn apply_deferred(&self, package: &str, ctx: &FilesCtx) -> (bool, Option<String>) {
        let r = self.resolved_files(&[package.to_string()], ctx);
        if let Some((_, _, d)) = r.failures.first() {
            return (false, Some(message(d)));
        }
        let mut last = (true, None);
        for f in r
            .files
            .iter()
            .filter(|f| f.package != dots_services::watcher::OWNER)
        {
            for step in dots_files::plan(std::slice::from_ref(f), ctx) {
                if step.action == Action::Unchanged {
                    continue;
                }
                last = result_of(dots_files::apply(&step, ctx));
                if !last.0 {
                    return last;
                }
            }
        }
        last
    }

    fn env_ctx(&self, home: &Path) -> EnvCtx {
        let mut c = EnvCtx::new(home);
        c.vars = resolve_path_vars(&self.rc.repo.manifest.paths, self.rc.chain.levels());
        c
    }

    /// One step when the env files or the rc inject are not what they should be.
    fn env_step(&self, req: &FilesRequest<'_>) -> Option<FileStep> {
        let contribs = self.contributions();
        let sh = self.dirs.env_file("sh");
        let existed = sh.exists();
        if contribs.is_empty() && !existed {
            return None;
        }
        let shell = self.shell();
        let rc = shell.map(|s| dots_env::default_rc(s, req.home));
        let (stale, error) = match dots_env::generate(&contribs, &self.env_ctx(req.home)) {
            Err(e) => (true, Some(e.to_string())),
            Ok(files) => {
                let files_stale = Shell::ALL.iter().any(|s| {
                    std::fs::read_to_string(self.dirs.env_file(s.ext()))
                        .ok()
                        .as_deref()
                        != Some(files.get(*s))
                });
                let rc_stale = match (shell, &rc) {
                    (Some(s), Some(rc)) => {
                        let target =
                            dots_core::paths::canonicalize(rc).unwrap_or_else(|_| rc.clone());
                        let want = format!(
                            "{}\n{}\n{}\n",
                            dots_env::MARKER_OPEN,
                            dots_env::rc_line(s, &self.dirs.env_file(s.ext()), req.home),
                            dots_env::MARKER_CLOSE
                        );
                        let text = std::fs::read_to_string(target).unwrap_or_default();
                        text.matches(dots_env::MARKER_OPEN).count() != 1 || !text.contains(&want)
                    }
                    _ => false,
                };
                let rc_stale = if contribs.is_empty() {
                    // Nothing contributes: the block should be gone, not merely current.
                    rc.as_deref().is_some_and(|r| {
                        std::fs::read_to_string(
                            dots_core::paths::canonicalize(r).unwrap_or(r.into()),
                        )
                        .is_ok_and(|t| t.contains(dots_env::MARKER_OPEN))
                    })
                } else {
                    rc_stale
                };
                (files_stale || rc_stale, None)
            }
        };
        if !stale {
            return None;
        }
        let dst = rc.as_deref().unwrap_or(&sh);
        Some(FileStep {
            package: "env".into(),
            dst: tilde(dst, req.home),
            kind: "env".into(),
            detail: error
                .unwrap_or_else(|| "env.sh, env.fish, env.ps1 and the shell rc line".to_string()),
            owned: existed,
            action: if existed { "update" } else { "create" }.into(),
            early: false,
            relink: false,
            payload: Payload::new(Planned::Env),
        })
    }

    fn sync_env(&self, req: &FilesRequest<'_>) -> Result<(), String> {
        let shell = self.shell();
        let rc = shell.map(|s| dots_env::default_rc(s, req.home));
        let contribs = self.contributions();
        if contribs.is_empty() {
            return dots_env::clear(self.dirs, &self.env_ctx(req.home), rc.as_deref())
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        dots_env::sync(
            self.dirs,
            &self.env_ctx(req.home),
            &self.contributions(),
            shell.unwrap_or(Shell::Zsh),
            rc.as_deref(),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

/// The code of a patch layer that no longer applies to its source.
const PATCH_FAILED: &str = "patch-does-not-apply";
/// The code of a frontmatter edit that matched nothing: held back like a failed patch.
const EDIT_FAILED: &str = "stale-override";
/// The code of a skill that two declarations would place in one directory.
const SKILL_CONFLICT: &str = "skill-conflict";

/// A package whose patch layers do not apply is all-or-nothing: of its file steps only the
/// failed ones stay (they carry the error), so none of its other files is written or removed
/// while the package is in that state.
fn hold_back_patch_failures(
    steps: &mut Vec<dots_files::FileStep>,
    unresolved: &mut BTreeSet<String>,
) {
    let broken: BTreeSet<String> = steps
        .iter()
        .filter(|s| {
            s.error
                .as_ref()
                .is_some_and(|d| d.code == PATCH_FAILED || d.code == EDIT_FAILED)
        })
        .map(|s| s.package.clone())
        .collect();
    if broken.is_empty() {
        return;
    }
    steps.retain(|s| !broken.contains(&s.package) || s.action == Action::Failed);
    unresolved.extend(broken);
}

/// `path` is a symlink whose target does not exist.
fn is_dangling_link(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
        && std::fs::metadata(path).is_err()
}

impl FilesPhase for RepoFiles<'_> {
    fn plan(&self, req: &FilesRequest<'_>) -> Result<Vec<FileStep>, String> {
        let ctx = self.ctx(req);
        let (mut desired, unresolved) = self.desired(req.packages, &ctx);
        let owner = dots_services::watcher::OWNER;
        // Without a services phase in this run the watcher's unit stays as it is: neither
        // added nor removed, so the unit never disagrees with the service the ledger owns.
        if !req.watcher {
            desired.retain(|s| s.package != owner);
        }
        let removals: Vec<_> = dots_files::plan_removals(&desired, &ctx, None)
            .into_iter()
            .filter(|r| req.watcher || r.package != owner)
            .filter(|r| !unresolved.contains(&r.package))
            .filter(|r| {
                // Files of a package left out of this run stay; files of packages that are
                // gone from the machine entirely, or that dropped the entry, go.
                req.packages.contains(&r.package)
                    || self
                        .resolution
                        .get(&r.package)
                        .is_none_or(|p| !p.is_active())
            })
            .collect();
        let ledger = Ledger::load(&ctx.state);
        let mut steps: Vec<FileStep> = Vec::new();
        let files_steps = desired
            .into_iter()
            .chain(removals)
            .filter(|s| s.action != Action::Unchanged)
            .map(|s| {
                let owned = s.action != Action::Replace
                    && s.action != Action::Remove
                    && ledger.get(&s.dst, s.mode, &s.package).is_some();
                let early = s.mode == Mode::Link
                    && s.action != Action::Remove
                    && s.error.is_none()
                    && is_dangling_link(&s.dst);
                if s.action == Action::Failed
                    && s.error
                        .as_ref()
                        .is_some_and(|d| self.waits_for_provider(&s.package, d))
                {
                    return FileStep {
                        early: false,
                        relink: false,
                        package: s.package.clone(),
                        dst: tilde(&s.dst, req.home),
                        kind: mode_word(s.mode).into(),
                        detail: "resolved after install".into(),
                        owned: false,
                        action: "create".into(),
                        payload: Payload::new(Planned::Deferred(s.package.clone())),
                    };
                }
                FileStep {
                    early,
                    relink: s.relink,
                    package: s.package.clone(),
                    dst: tilde(&s.dst, req.home),
                    kind: mode_word(s.mode).into(),
                    detail: detail(&s, &self.rc.m.root),
                    owned,
                    action: action_word(s.action).into(),
                    payload: Payload::new(Planned::File(Box::new(s))),
                }
            })
            .collect::<Vec<_>>();
        steps.extend(files_steps);
        steps.extend(self.env_step(req));
        Ok(steps)
    }

    fn apply(
        &self,
        req: &FilesRequest<'_>,
        steps: &[FileStep],
        done: &mut dyn FnMut(FileStepResult),
    ) -> Result<(), String> {
        let ctx = self.ctx(req);
        for s in steps {
            let started = Instant::now();
            // A patch that no longer applies, a frontmatter edit that matches nothing or a
            // `poke` on a file that is not a link is reported as itself, not as a failed write.
            let mut error = None;
            let (ok, note) = match s.payload.get::<Planned>() {
                None => (
                    false,
                    Some("internal error: file step lost its plan".into()),
                ),
                Some(Planned::Env) => match self.sync_env(req) {
                    Ok(()) => (true, None),
                    Err(e) => (false, Some(e)),
                },
                Some(Planned::File(fs)) => {
                    let out = dots_files::apply(fs, &ctx);
                    error = out.error.clone().filter(|d| {
                        [PATCH_FAILED, EDIT_FAILED, SKILL_CONFLICT, "poke-not-link"]
                            .contains(&d.code.as_str())
                    });
                    result_of(out)
                }
                Some(Planned::Deferred(package)) => self.apply_deferred(package, &ctx),
            };
            done(FileStepResult {
                step: s.clone(),
                ok,
                detail: note,
                error,
                dur_ms: started.elapsed().as_millis() as u64,
            });
        }
        Ok(())
    }

    /// Record a changed `poke` flag on links that were already in place (no plan action for it).
    /// Skipped, without resolving anything, when neither the ledger nor the repo knows `poke`.
    fn sync_records(&self, req: &FilesRequest<'_>) -> Result<(), String> {
        let ctx = self.ctx(req);
        let ctx = &ctx;
        if req.dry_run {
            return Ok(());
        }
        let wanted = req.packages.iter().any(|p| {
            self.rc
                .repo
                .packages
                .get(p)
                .is_some_and(|pkg| pkg.files.iter().any(|f| f.poke))
        });
        if !wanted && !Ledger::load(&ctx.state).owned.values().any(|r| r.poke) {
            return Ok(());
        }
        let (steps, _) = self.desired(req.packages, ctx);
        dots_files::sync_poke(&steps, ctx).map_err(|e| format!("recording poke: {e}"))
    }
}

/// The outcome of one file action as `(ok, note)`.
fn result_of(out: dots_files::FileOutcome) -> (bool, Option<String>) {
    match out.status {
        OutcomeStatus::Failed => (
            false,
            Some(
                out.error
                    .as_ref()
                    .map_or("file action failed".into(), message),
            ),
        ),
        OutcomeStatus::Skipped => (true, Some("left as is".to_string())),
        _ => (
            true,
            out.backup
                .map(|b| format!("existing file backed up to {}", b.display())),
        ),
    }
}

#[cfg(all(test, unix))]
mod dangling_tests {
    use super::is_dangling_link;

    #[test]
    fn only_a_link_to_a_missing_target_is_dangling() {
        let d = std::env::temp_dir().join(format!("dots-dangling-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (file, good, bad) = (d.join("f"), d.join("good"), d.join("bad"));
        std::fs::write(&file, "x").unwrap();
        std::os::unix::fs::symlink(&file, &good).unwrap();
        std::os::unix::fs::symlink(d.join("gone"), &bad).unwrap();
        assert!(!is_dangling_link(&file));
        assert!(!is_dangling_link(&good));
        assert!(!is_dangling_link(&d.join("missing")));
        assert!(is_dangling_link(&bad));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
