//! What the CLI adds around `dots-review`: the plugin-manifest reader (backed by the providers),
//! the terminal, and the per-upstream policy that drops denied script packages at resolution.

use std::collections::BTreeMap;

use dots_core::Diagnostic;
use dots_facts::Facts;
use dots_model::{Package, Repo, Upstream};
use dots_review::{
    Decision, Input, PluginManifests, Policy, Review, ReviewRecord, Selection, TtyIo,
};
use dots_source::{Resolved, Store};

use crate::app::Context;

/// Reads the commands a plugin's manifest lists, through the declarative provider of the source
/// repo that defines the plugin manager.
pub struct Plugins<'a> {
    pub repo: &'a Repo,
    pub facts: &'a Facts,
    pub ctx: dots_providers::Ctx,
}

impl PluginManifests for Plugins<'_> {
    fn commands(
        &self,
        provider: &str,
        package: &Package,
        _manifest: &str,
        _paths: &[String],
    ) -> Result<Vec<String>, String> {
        let def = crate::providers::custom_def(self.repo, &package.name, provider)
            .ok_or_else(|| format!("no declaration of the `{provider}` provider"))?;
        let cfg = package.providers.get(provider);
        let native = cfg
            .and_then(|c| c.common().name)
            .unwrap_or_else(|| package.name.clone());
        let spec = dots_resolve::spec_for_in(&native, cfg, Some(&package.dir));
        dots_providers::custom::CustomProvider::new(def, self.facts)
            .review(&self.ctx, &spec, None)
            .map_err(|e| e.to_string())
    }
}

/// Everything one review of a source needs.
pub struct Job<'a> {
    pub ctx: &'a Context,
    pub store: &'a Store,
    pub resolved: &'a Resolved,
    /// The source's own repo at `resolved` (raw: no overrides, no chain).
    pub repo: &'a Repo,
    pub selection: &'a Selection,
    pub policy: Policy,
    pub facts: &'a Facts,
    /// The `[provider]` table of the user's `dots.toml`: the agents it adds count as agents.
    pub user_provider: &'a BTreeMap<String, serde_json::Value>,
}

/// Run the review.
pub fn run(job: &Job<'_>, record: Option<&ReviewRecord>) -> Result<Review, Diagnostic> {
    let plugins = Plugins {
        repo: job.repo,
        facts: job.facts,
        ctx: crate::providers::exec_ctx(&job.ctx.dirs, job.ctx.opts.offline, true, "review"),
    };
    let agents = crate::skill_units::ReviewAgents::new(
        job.repo,
        &[job.user_provider, &job.repo.manifest.provider],
        &job.ctx.dirs.home,
        &job.facts.os,
    );
    dots_review::review(
        &Input {
            store: job.store,
            resolved: job.resolved,
            repo: job.repo,
            selection: job.selection,
            policy: job.policy,
            plugins: Some(&plugins),
            agents: Some(&agents),
        },
        record,
    )
}

/// Ask (or accept under `--yes`, or fail `review-required`).
pub fn decide(ctx: &Context, review: &Review, yes: bool) -> Result<Decision, Diagnostic> {
    let interactive = !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stderr());
    let ui = dots_ui::Ui::from_process(&ctx.opts, &dots_core::ProcessEnv);
    dots_review::confirm(
        review,
        &mut TtyIo {
            ui: &ui,
            interactive,
        },
        yes,
    )
}

/// Ask the skills question (`Question::decide`) on the terminal: after the one about code, never
/// answered by `--yes`. `accept_flag` is `--accept-skills`.
pub fn ask_skills(ctx: &Context, q: &mut crate::skill_ask::Question, accept_flag: bool) {
    let interactive = !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stderr());
    let ui = dots_ui::Ui::from_process(&ctx.opts, &dots_core::ProcessEnv);
    q.decide(
        &mut TtyIo {
            ui: &ui,
            interactive,
        },
        accept_flag,
        false,
    );
}

/// The packages of followed upstreams that `scripts = "deny"` keeps off this machine, by key in
/// the composed repo, with the reason. Reads each such upstream's pinned rev from the mirror (no
/// fetch when it is there); one that cannot be read is a warning and blocks nothing.
pub fn blocked_packages(
    ctx: &Context,
    repo: &Repo,
    facts: &Facts,
    warnings: &mut Vec<Diagnostic>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for up in &repo.follows.upstreams {
        let entry = Upstream {
            trust: up.trust.clone(),
            scripts: up.scripts.clone(),
            ..Upstream::default()
        };
        let policy = match Policy::from_upstream(&entry) {
            Ok(p) => p,
            Err(d) => {
                warnings.push(d);
                continue;
            }
        };
        if policy.scripts != dots_review::Scripts::Deny {
            continue;
        }
        let Some(blocked) = names_blocked(ctx, repo, facts, up, policy) else {
            warnings.push(Diagnostic::from_code(
                "upstream-missing",
                &[
                    ("alias", &up.alias),
                    ("rev", up.rev.get(..7).unwrap_or(&up.rev)),
                    (
                        "detail",
                        "its scripts could not be checked against `scripts = \"deny\"`",
                    ),
                ],
            ));
            continue;
        };
        for (key, p) in &repo.packages {
            let Some(f) = p.followed.as_ref().filter(|f| f.alias == up.alias) else {
                continue;
            };
            if blocked.contains(&f.name) {
                out.insert(
                    key.clone(),
                    format!("scripts = \"deny\" on the upstream `{}`", up.alias),
                );
            }
        }
    }
    out
}

fn names_blocked(
    ctx: &Context,
    repo: &Repo,
    facts: &Facts,
    up: &dots_model::FollowedUpstream,
    policy: Policy,
) -> Option<std::collections::BTreeSet<String>> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = dots_source::Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    let source = dots_source::Source::parse(&up.url, &base).ok()?;
    let store = crate::share::open_store(ctx).ok()?;
    let resolved = store.resolve(&source, Some(&up.rev)).ok()?;
    let raw = store.read_repo(&resolved).ok()?;
    let mut selection = Selection::default();
    for (key, b) in &repo.bundles {
        if let Some(f) = b
            .followed
            .as_ref()
            .filter(|f| f.alias == up.alias && !key.starts_with("upstream:"))
        {
            selection.bundles.push(f.name.clone());
        }
    }
    for p in repo.packages.values() {
        if let Some(f) = p.followed.as_ref().filter(|f| f.alias == up.alias) {
            selection.packages.push(f.name.clone());
        }
    }
    let job = Job {
        ctx,
        store: &store,
        resolved: &resolved,
        repo: &raw.repo,
        selection: &selection,
        policy,
        facts,
        user_provider: &repo.manifest.provider,
    };
    let review = run(&job, None).ok()?;
    Some(
        review
            .blocked_package_names()
            .into_iter()
            .map(str::to_string)
            .collect(),
    )
}
