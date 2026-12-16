//! Schema types and strict loaders for `dots.toml`, bundles, packages and machine files.
//!
//! Parsing is strict (unknown keys, wrong types and unsupported schemas are errors with
//! `file:line:col` and "did you mean" hints) and collects every error instead of stopping at
//! the first. Entry points: [`Repo::load`] and [`MachineConfig::load`].

mod address;
mod defs;
mod effective;
mod explain;
mod express;
mod follow;
mod load;
mod machine;
pub mod manual;
mod merge;
mod repo;
mod schema;
mod setting;
mod source;
mod spans;
mod tree;
mod types;
pub mod version;
pub mod vspec;

pub use address::{Address, Found, Sub};
pub use defs::BUILTIN_PROVIDERS;
pub use effective::merge_override;
pub use effective::{
    EffObject, EffectiveInfo, Located, Miss, OverrideFile, OverrideLocation, PlatformKeyRef, Prov,
    Scope, Source,
};
pub use explain::{Change, Origin, RenderLine, Rendered};
pub use express::{Expressed, express, to_toml};
pub use follow::{
    FollowedUpstream, Follows, ItemKind, UpstreamLayer, closure_of, parse_import, rewrite_followed,
};
pub use load::SUPPORTED_SCHEMA;
pub use machine::MachineConfig;
pub use manual::{After, ManualAction, NativeCheck, Requires};
pub use merge::strip_layers;
pub use repo::{LoadErrors, Loaded, Repo, check_dots_version_early};
pub use schema::escapes_package;
pub use setting::DeclProblem;
pub use spans::Spans;
pub use tree::{Duplicate, PackageWalk, index_tree, walk_bundles, walk_packages};
pub use types::Origin as CopyOrigin;
pub use types::*;
pub use version::check_requires_dots;

/// The key tables of every TOML file kind (`dots.toml`, bundle, package, machine, and each
/// provider table) as JSON. Only for the compatibility snapshot in `dots-cli/tests/compat.rs`.
#[doc(hidden)]
pub fn compat_key_tables() -> serde_json::Value {
    let mut providers = serde_json::Map::new();
    for id in defs::BUILTIN_PROVIDERS {
        if let Some(t) = defs::provider_ty(id) {
            providers.insert((*id).to_string(), t.shape());
        }
    }
    serde_json::json!({
        "dots.toml": defs::REPO.shape(),
        "bundle": defs::BUNDLE.shape(),
        "package": defs::PACKAGE.shape(),
        "machine": defs::MACHINE.shape(),
        "providers": providers,
    })
}
