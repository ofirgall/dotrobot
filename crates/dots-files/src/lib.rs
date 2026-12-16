//! File management: modes (link, copy, render, inject, dir), layers, format-aware merges,
//! generated headers, ownership, backups, atomic writes and drift states.
//!
//! The engine calls three entry points:
//!
//! * [`resolve_entry`] turns a package's `[[files]]` entry into a [`ResolvedFile`];
//! * [`plan`] turns resolved files into serializable [`FileStep`]s (nothing is written);
//! * [`apply`] performs one step; [`status`] reports drift; [`plan_removals`] covers owned
//!   paths that are no longer desired; [`restore`] puts backups back.

mod adopt;
mod diff3;
mod directives;
mod filediff;
mod fragments;
mod frontmatter;
mod fsops;
mod ledger;
mod merge;
mod model;
mod ops;
mod patch;
mod pathvars;
mod render;
mod resolve;
mod restore;
mod scope;
mod set;
mod stamp;
mod status;
mod structured;
pub mod terminfo;

pub use adopt::{AdoptOpts, Adopted, adopt, adopt_as_patch};
pub use diff3::{Conflict, Merged, merge3};
pub use directives::{has_directives, lint_layers};
pub use filediff::{DiffLine, FileDiff, file_diff};
pub use fragments::{FRAGMENT_OWNER, FragmentSource, compose_fragments, lint_collisions};
pub use fsops::{
    LinkKind, Stage, atomic_symlink, atomic_write, atomic_write_follow, atomic_write_hooked,
    make_link, refuse_symlinks, resolve_link, sha256_hex, symlinks_refused,
};
pub use ledger::{LEDGER_SCHEMA, Ledger, Record};
pub use merge::{DELETE_MARKER, Node, Strategy};
pub use model::{
    Action, BackupKind, CondEnv, Extras, FileOutcome, FileState, FileStatus, FileStep, FilesCtx,
    LayerSrc, Mode, OutcomeStatus, Policy, Resolution, ResolvedFile, SetPatch, SettingUse,
    path_hints_code,
};
pub use ops::{apply, plan, plan_removals, sync_poke};
pub use pathvars::{expand_path, pick_platform, resolve_path_vars};
pub use render::{markdown_frontmatter, render_layers};
pub use resolve::{
    detect_format, entry_dst, infer_comment, is_patch_layer, lint_poke, lint_sources,
    override_layer_rel, override_patch_rel, resolve_entry,
};
pub use restore::{RestoreReport, list_runs, restore};
pub use stamp::{Stamp, StatCache, stamp_of};
pub use status::{deployed_hash, record_policy, status};
