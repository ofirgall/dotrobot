//! Patch layers as provenance: which files of which packages a `*.patch` changes, for `plan`,
//! `apply`, `status` and `why`. The patches themselves are layers of the files engine (see
//! `RepoFiles::extra_layers` and `dots_files::adopt_as_patch`); this only reports them.

use dots_core::{Block, Cell, Lead, Report, Row, Section, Style, Table};
use dots_files::ResolvedFile;
use dots_resolve::Resolution;
use serde_json::{Value, json};

use crate::app::Context;
use crate::context::RepoCtx;
use crate::files_phase::RepoFiles;

/// One file that patches change.
pub struct Patched {
    pub package: String,
    /// The destination, `~/...` under home.
    pub dst: String,
    /// The patch layers, lowest scope first (repo-relative where they are in the repo).
    pub patches: Vec<String>,
}

/// The labels of the `*.patch` layers of a resolved file, lowest scope first.
pub fn patch_labels(f: &ResolvedFile) -> Vec<String> {
    f.layers
        .iter()
        .filter(|l| dots_files::is_patch_layer(l))
        .map(|l| l.label.clone())
        .collect()
}

fn tilde(p: &std::path::Path, home: &std::path::Path) -> String {
    match p.strip_prefix(home) {
        Ok(r) => format!("~/{}", dots_core::paths::slashed(r)),
        Err(_) => p.display().to_string(),
    }
}

/// The patched files among those of `packages`.
pub fn patched(rf: &RepoFiles<'_>, packages: &[String]) -> Vec<Patched> {
    let ctx = rf.base_ctx(&rf.dirs.home, &rf.dirs.state, "patches");
    rf.resolved_files(packages, &ctx)
        .files
        .iter()
        .filter(|f| packages.contains(&f.package))
        .filter_map(|f| {
            let patches = patch_labels(f);
            (!patches.is_empty()).then(|| Patched {
                package: f.package.clone(),
                dst: tilde(&f.dst, &rf.dirs.home),
                patches,
            })
        })
        .collect()
}

/// The `patched` list of the `--json` data.
pub fn to_json(list: &[Patched]) -> Value {
    Value::Array(
        list.iter()
            .map(|p| json!({ "package": p.package, "dst": p.dst, "patches": p.patches }))
            .collect(),
    )
}

/// On a `plan` or `apply` report: which files of the active packages carry a patch, as a
/// `patched` list in the data and a section in the output. Nothing for a repo with no patches.
pub fn annotate(report: &mut Report, ctx: &Context, rc: &RepoCtx, resolution: &Resolution) {
    let rf = RepoFiles {
        dirs: &ctx.dirs,
        rc,
        resolution,
    };
    let packages: Vec<String> = resolution.active().map(|r| r.name.clone()).collect();
    let list = patched(&rf, &packages);
    if list.is_empty() {
        return;
    }
    if let Some(obj) = report.data.as_object_mut() {
        obj.insert("patched".into(), to_json(&list));
    }
    let mut table = Table::new().styled_column("patch", 3, Style::Muted);
    for p in &list {
        table.push(Row::new(Lead::None, p.dst.clone()).cell(Cell::muted(p.patches.join(", "))));
    }
    report.push(Block::Section(
        Section::new("Patched").block(Block::Table(table)),
    ));
}

/// On a `why <pkg>` report: the patched files of that package.
pub fn annotate_why(report: &mut Report, ctx: &Context, rc: &RepoCtx, pkg: &str) {
    let none = Resolution::default();
    let rf = RepoFiles {
        dirs: &ctx.dirs,
        rc,
        resolution: &none,
    };
    let list = patched(&rf, &[pkg.to_string()]);
    if list.is_empty() {
        return;
    }
    if let Some(obj) = report.data.as_object_mut() {
        obj.insert("patches".into(), to_json(&list));
    }
    for p in &list {
        report.push(Block::text(format!(
            "patched: {} by {}",
            p.dst,
            p.patches.join(", ")
        )));
    }
}
