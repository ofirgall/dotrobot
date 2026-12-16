//! The code review of a source (`add`, `pull`; design D10 "Order of trust").
//!
//! Given a source repo at a commit and the bundles and packages being added or pulled,
//! [`review`] lists every piece of code that will run or be installed: package scripts, hooks,
//! manual-action checks, declarative provider commands, plugin build commands, env sources,
//! render-time executables, deployed scripts, files into an agent's config directory and Claude
//! plugins. Agent skills are not here: each one is a unit with its own question (`dots-cli`).
//! Each item has a path, a kind, a line count and a content hash. Against what this machine reviewed last ([`ReviewRecord`]) each
//! is `new`, `changed` (with a diff) or `unchanged`, and a removal is listed too.
//!
//! The per-source policies ([`Policy`]) are `trust` (`review`: new and changed code needs a
//! confirmation) and `scripts` (`deny`: script packages, hooks, checks and render-time
//! commands are dropped and marked blocked).
//!
//! Nothing from the source runs here: the model is read from the mirror's object database and
//! so is every file.
//!
//! Typical use by `add` and `pull`:
//!
//! ```ignore
//! let policy = Policy::from_upstream(&upstream)?;
//! let path = dirs.review_record(alias);
//! let record = ReviewRecord::load(&path)?;
//! let r = review(&Input { store, resolved, repo, selection, policy, plugins, agents }, record.as_ref())?;
//! match confirm(&r, &mut TtyIo { ui, interactive }, yes)? {
//!     Decision::Declined => return Err(review_declined(&r)),
//!     _ => {}
//! }
//! // ... pin the lock, write the upstream entry ...
//! r.accepted_record(record.as_ref()).save(&path)?;
//! ```

mod diff;
mod items;
mod policy;
mod prompt;
mod record;
mod review;

pub use diff::{DiffLine, render as render_diff, unified as unified_diff};
pub use items::{
    AgentFiles, CodeItem, CodeKind, DenyScope, Files, Origin, PluginManifests, UnreadPlugin,
    count_lines, hash,
};
pub use policy::{Policy, Scripts, Skills, Trust};
pub use prompt::{Decision, ReviewIo, TtyIo, confirm};
pub use record::{RecordedItem, ReviewRecord};
pub use review::{
    BlockedPackage, Change, Input, RemovedItem, Review, ReviewItem, Selection, StoreFiles, review,
};

use dots_core::Diagnostic;

/// The error for a review the user declined.
pub fn review_declined(review: &Review) -> Diagnostic {
    Diagnostic::from_code("review-declined", &[("source", &review.source)])
}
