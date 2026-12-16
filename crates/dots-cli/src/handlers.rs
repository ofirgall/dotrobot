//! Command handlers. Unimplemented commands return a "not-implemented" report; later waves
//! replace the stub for their command. None of them prints directly.

use dots_core::Report;

use crate::app::Context;
use crate::cli::Cmd;

pub fn dispatch(cmd: Option<&Cmd>, ctx: &Context) -> Report {
    // `dots` with no arguments behaves like `dots status`.
    let name = cmd.map_or("status", Cmd::name);
    // `adopt` writes repo and machine files, so it is exclusive with `apply` and friends.
    let _adopt_lock = match cmd {
        Some(Cmd::Adopt { .. }) => match crate::adopt::lock(ctx) {
            Ok(l) => Some(l),
            Err(r) => return *r,
        },
        _ => None,
    };
    // `dots adopt defaults:<domain>:<key>` (and the other setting ids) adopts a system setting.
    if let Some(Cmd::Adopt { dst, .. }) = cmd
        && let Some(report) = crate::settings_phase::adopt(ctx, dst)
    {
        return report;
    }
    match cmd {
        Some(Cmd::Facts) => facts(ctx),
        Some(Cmd::Ui { .. }) => crate::tui::refusal(ctx),
        Some(Cmd::Web { .. }) => crate::web::refusal(ctx),
        Some(Cmd::Why { pkg }) => crate::why::run(ctx, pkg),
        None => crate::status::dashboard_cmd(ctx),
        Some(Cmd::Status {
            pkg,
            all,
            strict,
            refresh,
        }) => crate::status::run(ctx, pkg.as_deref(), *all, *strict, *refresh),
        Some(Cmd::Outdated { pkgs, refresh }) => crate::outdated::run(ctx, pkgs, *refresh),
        Some(Cmd::Which { bin, refresh }) => crate::bins::which_cmd(ctx, bin, *refresh),
        Some(Cmd::Bins {
            target,
            managed,
            unmanaged,
            unknown,
            shadowed,
            refresh,
        }) => crate::bins::bins_cmd(
            ctx,
            &crate::bins::BinsArgs {
                target: target.as_deref(),
                managed: *managed,
                unmanaged: *unmanaged,
                unknown: *unknown,
                shadowed: *shadowed,
                refresh: *refresh,
            },
        ),
        Some(Cmd::Doctor { refresh }) => crate::doctor::run(ctx, *refresh),
        Some(Cmd::Adopt {
            dst,
            layer,
            as_patch,
            machine,
        }) => crate::adopt::run(
            ctx,
            &crate::adopt::Args {
                dst,
                layer: layer.as_deref(),
                as_patch: *as_patch,
                machine: *machine,
            },
        ),
        Some(Cmd::Watch { list }) => watch(ctx, *list),
        Some(Cmd::Restore { run_id, .. }) => crate::restore::run(ctx, run_id),
        Some(Cmd::Add {
            target,
            copy,
            as_name,
            category,
            no_deps,
            dry_run,
            yes,
            accept_skills,
            exclude,
            commit,
        }) => crate::add::run(
            ctx,
            &crate::add::Args {
                target,
                copy: *copy,
                as_name: as_name.as_deref(),
                category: category.as_deref(),
                no_deps: *no_deps,
                dry_run: *dry_run,
                yes: *yes,
                accept_skills: *accept_skills,
                exclude,
                commit: *commit,
                root: None,
            },
        ),
        Some(Cmd::Search { source, query }) => crate::search::run(ctx, source, query.as_deref()),
        Some(Cmd::Sources { refresh }) => crate::sources::run(ctx, *refresh),
        Some(Cmd::Pull {
            target,
            dry_run,
            to,
            yes,
            accept_skills,
            commit,
        }) => crate::pull::run(
            ctx,
            &crate::pull::Args {
                target: target.as_deref(),
                dry_run: *dry_run,
                to: to.as_deref(),
                yes: *yes,
                accept_skills: *accept_skills,
                commit: *commit,
            },
        ),
        Some(Cmd::Eject {
            address,
            category,
            dry_run,
            commit,
        }) => crate::eject::eject(
            ctx,
            &crate::eject::Args {
                address,
                category: category.as_deref(),
                dry_run: *dry_run,
                commit: *commit,
            },
        ),
        Some(Cmd::Uneject {
            address,
            dry_run,
            commit,
        }) => crate::eject::uneject(
            ctx,
            &crate::eject::Args {
                address,
                category: None,
                dry_run: *dry_run,
                commit: *commit,
            },
        ),
        Some(Cmd::Log { pkg, since, host }) => {
            crate::history::run(ctx, pkg.as_deref(), since.as_deref(), host.as_deref())
        }
        Some(Cmd::Lint) => crate::lint_cmd::run(ctx),
        Some(Cmd::Lock { .. }) => crate::lock_cmd::run(ctx),
        Some(Cmd::Upgrade {
            pkgs,
            all,
            provider,
            commit,
            with_sudo,
            sudo_only,
            ..
        }) => crate::upgrade::run(
            ctx,
            &crate::upgrade::UpgradeArgs {
                pkgs,
                all: *all,
                provider: provider.as_deref(),
                commit: *commit,
                sudo: crate::reconcile::sudo_policy(*with_sudo, *sudo_only),
            },
        ),
        Some(Cmd::Pin {
            args,
            from_build,
            staged,
            allow_downgrade,
            commit,
        }) => {
            if !*from_build && args.len() > 2 {
                let d = dots_core::Diagnostic::from_code(
                    "usage-error",
                    &[
                        (
                            "detail",
                            "pin takes a package and at most one version or commit",
                        ),
                        ("help", "dots pin --help"),
                    ],
                );
                return Report::failure("pin", dots_core::ExitCode::Usage, vec![d]);
            }
            let (pkg, version, pkgs): (&str, Option<&str>, &[String]) = if *from_build {
                ("", None, args.as_slice())
            } else {
                (args[0].as_str(), args.get(1).map(String::as_str), &[][..])
            };
            crate::pin::run(
                ctx,
                &crate::pin::PinArgs {
                    pkg,
                    version,
                    unpin: false,
                    commit: *commit,
                    from_build: *from_build,
                    staged: *staged,
                    allow_downgrade: *allow_downgrade,
                    pkgs,
                },
            )
        }
        Some(Cmd::Unpin { pkg, commit }) => crate::pin::run(
            ctx,
            &crate::pin::PinArgs {
                pkg,
                version: None,
                unpin: true,
                commit: *commit,
                from_build: false,
                staged: false,
                allow_downgrade: false,
                pkgs: &[],
            },
        ),
        Some(Cmd::Init {
            from,
            root,
            defaults,
        }) => crate::init::run(
            ctx,
            &crate::init::Args {
                from: from.clone(),
                root: root.clone(),
                defaults: *defaults,
            },
        ),
        Some(Cmd::Plan {
            targets,
            files_only,
            packages_only,
            check,
        }) => crate::reconcile::plan_cmd(
            ctx,
            &crate::reconcile::Args {
                targets: targets.clone(),
                files_only: *files_only,
                packages_only: *packages_only,
            },
            *check,
        ),
        Some(Cmd::Apply {
            targets,
            files_only,
            packages_only,
            yes,
            dry_run,
            allow_downgrade,
            root,
            with_sudo,
            sudo_only,
            ..
        }) => crate::reconcile::apply_cmd(
            ctx,
            &crate::reconcile::ApplyArgs {
                common: crate::reconcile::Args {
                    targets: targets.clone(),
                    files_only: *files_only,
                    packages_only: *packages_only,
                },
                yes: *yes,
                dry_run: *dry_run,
                allow_downgrade: *allow_downgrade,
                root: root.clone(),
                sudo: crate::reconcile::sudo_policy(*with_sudo, *sudo_only),
            },
        ),
        Some(Cmd::Config { action }) => crate::config_cmd::run(ctx, action),
        Some(Cmd::Questions) => crate::questions::run(ctx),
        Some(Cmd::Todo { refresh, action }) => crate::todo::run(ctx, action.as_ref(), *refresh),
        Some(Cmd::Migrate { pkg, to, from, yes }) => crate::migrate::run(
            ctx,
            &crate::migrate::MigrateArgs {
                pkg,
                to,
                from: from.as_deref(),
                yes: *yes,
            },
        ),
        Some(Cmd::Verify { item }) => crate::verify::run(ctx, item.as_deref()),
        Some(Cmd::Show { address, effective }) => crate::show::run(ctx, address, *effective),
        Some(Cmd::Override { action }) => crate::override_cmd::run(ctx, action),
        Some(Cmd::Edit {
            target,
            kind,
            machine,
            write,
            expect,
        }) => crate::edit_cmd::run(
            ctx,
            &crate::edit_cmd::EditArgs {
                target,
                kind: *kind,
                machine: *machine,
                write: *write,
                expect: expect.as_deref(),
            },
        ),
        Some(Cmd::Skill { action }) => crate::skill_cmd::run(ctx, action),
        Some(Cmd::Try {
            name,
            from,
            packages,
            yes,
            accept_skills,
        }) => crate::worktrees::try_cmd(
            ctx,
            name,
            from.as_deref(),
            packages.as_deref(),
            *yes,
            *accept_skills,
        ),
        Some(Cmd::Use { root, packages }) => {
            crate::worktrees::use_cmd(ctx, root, packages.as_deref())
        }
        Some(Cmd::Roots) => crate::worktrees::roots_cmd(ctx),
        Some(Cmd::Diff { range }) => crate::worktrees::diff_cmd(ctx, range),
        Some(Cmd::Completions { shell }) => crate::completions::run(ctx, *shell),
        _ => not_implemented(name, ctx),
    }
}

/// `dots watch`: macOS and Linux only. `--json` without `--list` is a usage error everywhere,
/// checked before the platform.
fn watch(ctx: &Context, list: bool) -> Report {
    if ctx.opts.json && !list {
        let d = dots_core::Diagnostic::from_code(
            "usage-error",
            &[
                (
                    "detail",
                    "`--json` needs `--list`: `dots watch` itself runs until it is stopped",
                ),
                ("help", "dots watch --help"),
            ],
        );
        return Report::failure("watch", dots_core::ExitCode::Usage, vec![d]);
    }
    watch_platform(ctx, list)
}

#[cfg(unix)]
fn watch_platform(ctx: &Context, list: bool) -> Report {
    crate::watch::run(ctx, list)
}

#[cfg(not(unix))]
fn watch_platform(_ctx: &Context, _list: bool) -> Report {
    let mut d = dots_core::Diagnostic::from_code("not-implemented", &[("command", "watch")]);
    d.message =
        "`dots watch` is not available on this platform: the link watcher supports macOS and Linux"
            .to_string();
    d.hint = "Links with `poke` are still linked and recorded here.".to_string();
    Report::failure("watch", dots_core::ExitCode::Error, vec![d])
}

fn not_implemented(name: &str, _ctx: &Context) -> Report {
    Report::not_implemented(name)
}

/// `dots facts`: every fact with its source, the platform chain and the tags, from the real
/// machine config (`[facts]` overrides, tags, `platform_extra`) and the repo's `[platforms]`.
fn facts(ctx: &Context) -> Report {
    use dots_core::ExitCode;
    use serde_json::{Map, json};

    let m = match crate::context::load_machine(ctx, None) {
        Ok(m) => m,
        Err(errors) => return Report::failure("facts", ExitCode::Error, errors),
    };
    let mut warnings = m.warnings.clone();
    // Platform parents live in the effective repo (overrides can declare `[platforms]`); a
    // missing or broken repo only costs those.
    let (chain, skipped) = match crate::context::load_repo(ctx, None) {
        Ok(rc) => {
            let skipped = crate::inventory::skipped(&rc);
            (rc.chain, skipped)
        }
        Err((errors, _)) => {
            if m.root.join("dots.toml").is_file() {
                warnings.extend(errors.into_iter().take(1));
            }
            (crate::context::build_chain(&m, None), Vec::new())
        }
    };
    let f = &m.facts;
    let tags: Vec<String> = m.machine.tags.clone();

    let entries = f.entries();
    let mut map = Map::new();
    for (name, value, source) in &entries {
        let mut entry = json!({ "value": value.to_json(), "source": source.as_str() });
        if let Some(n) = f.notes.get(name) {
            entry["detail"] = json!(n);
        }
        map.insert(name.clone(), entry);
    }
    let mut report = Report::ok(
        "facts",
        json!({
            "facts": map,
            "platform_chain": chain.levels(),
            "arch": chain.arch(),
            "tags": tags,
            "skipped": skipped,
        }),
    );
    report.warnings = warnings;

    use dots_core::{Block, Cell, Section, Tone};
    // One key/value block: stays whole on a narrow terminal, where table columns would drop.
    let detected: Vec<(String, Cell)> = entries
        .iter()
        .map(|(n, v, _)| {
            let shown = v.render();
            let shown = if shown.is_empty() { "-".into() } else { shown };
            (
                n.clone(),
                Cell::from(format!("{shown}  ({})", f.source_label(n))),
            )
        })
        .collect();
    report = report.with_headline(Tone::Info, "Facts about this machine");
    report.push(Block::Section(
        Section::new("Detected").block(Block::Facts(detected)),
    ));
    report.push(Block::facts([
        ("platform", Cell::from(chain.pretty())),
        (
            "tags",
            Cell::from(if tags.is_empty() {
                "(none)".to_string()
            } else {
                tags.join(", ")
            }),
        ),
    ]));
    report
}
