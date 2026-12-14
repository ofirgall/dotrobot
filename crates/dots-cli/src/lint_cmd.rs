//! `dots lint`: check the repo without changing anything.

use dots_core::report::Diagnostic;
use dots_core::{ExitCode, Report, Tone};
use dots_resolve::{LintInputs, lint};
use serde_json::json;

use crate::app::Context;
use crate::context::load_repo;

/// Everything `dots lint` found, before it is turned into a report.
pub struct Collected {
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    /// False when the repo did not load (the errors are then the load errors).
    pub loaded: bool,
    pub packages: usize,
    pub bundles: usize,
}

pub fn run(ctx: &Context) -> Report {
    let c = collect(ctx);
    finish(c.errors, c.warnings, c.packages, c.bundles)
}

/// Load the repo and lint it; the shared first half of `dots lint` and `dots edit --write`.
pub fn collect(ctx: &Context) -> Collected {
    let (errors, warnings, packages, bundles, loaded) = match load_repo(ctx, None) {
        Err((errors, warnings)) => (errors, warnings, 0, 0, false),
        Ok(rc) => {
            let mut rep = lint(&LintInputs {
                repo: &rc.repo,
                machine: Some(&rc.m.machine),
                chain: &rc.chain,
            });
            // Directives must sit behind the file's comment leader.
            let resolution = dots_resolve::Resolution::default();
            let rf = crate::files_phase::RepoFiles {
                dirs: &ctx.dirs,
                rc: &rc,
                resolution: &resolution,
            };
            let fctx = rf.base_ctx(&ctx.dirs.home, &ctx.dirs.state, "lint");
            for pkg in rc.repo.packages.values() {
                for (i, entry) in pkg.files.iter().enumerate() {
                    if entry.poke {
                        let (file, line) = rf.poke_location(pkg, entry, Some(i));
                        let extra = rf.extra_layers(&pkg.name, entry, &fctx);
                        rep.errors.extend(dots_files::lint_poke(
                            &pkg.name,
                            entry,
                            &extra,
                            (&file, line),
                        ));
                    }
                    rep.errors.extend(dots_files::lint_layers(&pkg.dir, entry));
                    rep.errors.extend(dots_files::lint_sources(
                        &pkg.name, &pkg.dir, &rc.m.root, entry,
                    ));
                }
            }
            let mut warnings = rc.m.warnings.clone();
            warnings.append(&mut rep.warnings);
            // Overrides whose target is gone, and ones that change nothing.
            if let Some(info) = &rc.repo.effective {
                let (stale, redundant) = info.lint();
                rep.errors.extend(stale);
                warnings.extend(redundant);
            }
            // Package settings: invalid values, conflicting bundles, committed secrets.
            let settings = crate::config_cmd::settings_for(&rc);
            rep.errors.extend(settings.errors);
            warnings.extend(settings.warnings);
            (
                rep.errors,
                warnings,
                rc.repo.packages.len(),
                rc.repo.bundles.len(),
                true,
            )
        }
    };
    Collected {
        errors,
        warnings,
        loaded,
        packages,
        bundles,
    }
}

fn finish(
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    packages: usize,
    bundles: usize,
) -> Report {
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let headline = if errors.is_empty() && warnings.is_empty() {
        format!(
            "lint: ok ({}, {} checked)",
            plural(packages, "package"),
            plural(bundles, "bundle")
        )
    } else {
        format!(
            "lint: {}, {}",
            plural(errors.len(), "error"),
            plural(warnings.len(), "warning")
        )
    };
    let mut report = Report::ok(
        "lint",
        json!({
            "packages": packages,
            "bundles": bundles,
            "errors": errors.len(),
            "warnings": warnings.len(),
        }),
    );
    let tone = if !errors.is_empty() {
        Tone::Err
    } else if !warnings.is_empty() {
        Tone::Warn
    } else {
        Tone::Ok
    };
    report = report.with_headline(tone, headline);
    report.warnings = warnings;
    if !errors.is_empty() {
        report.errors = errors;
        report.exit = ExitCode::Error;
    }
    report
}
