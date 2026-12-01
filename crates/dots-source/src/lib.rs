//! Sources: other people's dots repositories, read without running any of their code.
//!
//! This crate is the foundation of sharing (`add`, `search`, `sources`, `pull`, `eject`):
//!
//! - [`Source`] parses the address grammar (`owner/repo`, `github:owner/repo@ref`,
//!   `git+ssh://…`, `git+https://…`, a local path);
//! - [`Store`] keeps one bare git mirror per remote under `<cache>/remotes/` (fetched on
//!   demand, cloned atomically, serialized with a lock file, readable offline) and resolves a
//!   ref to a commit ([`Resolved`]);
//! - [`Store::read_repo`] and [`Store::materialize`] read the repo model at a commit by
//!   unpacking blobs with git plumbing. Nothing is checked out through git, so no hook, filter
//!   or attribute of the source can run (design D10); entries that could escape the target
//!   directory are skipped.
//!
//! It depends on `dots-core` (diagnostics) and `dots-model` (the repo model), and on nothing
//! that renders, so the CLI, the TUI and the engine can all use it.

mod dirtree;
mod git;
mod spec;
mod store;
mod tree;

pub use git::Git;
pub use spec::{Base, Kind, Source, is_item_name, split_source_name};
pub use store::{Resolved, Store, SyncState};
pub use tree::{Entry, Filter, SourceRepo, short};
