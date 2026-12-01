//! What the sharing commands (`add`, `search`, `sources`, `pull`, ...) have in common: opening
//! the mirror store, and turning what the user typed into a [`Source`]. The reading itself
//! (mirrors, refs, trees, no code run) lives in the `dots-source` crate.

use dots_core::Diagnostic;
use dots_model::{Repo, Upstream};
use dots_source::{Base, Git, Source, Store};

use crate::app::Context;

/// The mirror store under `<cache>/remotes/`, honoring `--offline`.
pub fn open_store(ctx: &Context) -> Result<Store, Diagnostic> {
    Ok(Store::new(
        Git::find()?,
        ctx.dirs.remotes(),
        ctx.opts.offline,
    ))
}

/// The `[[upstream]]` entries of the main repo, for resolving an alias. Empty when there is no
/// usable repo yet (a source can be searched before the user has one).
pub fn configured_upstreams(ctx: &Context) -> Vec<Upstream> {
    Repo::load(&crate::context::main_root(ctx))
        .map(|l| l.value.manifest.upstream)
        .unwrap_or_default()
}

/// A source as the user named it.
pub struct Named {
    pub source: Source,
    /// The alias, when the argument named a configured `[[upstream]]`.
    pub alias: Option<String>,
}

/// Parse a source argument: an `[[upstream]]` alias of the main repo, else the address grammar
/// (`owner/repo`, `github:owner/repo[@ref]`, `git+ssh://…`, `git+https://…`, a local path).
pub fn parse_source(ctx: &Context, input: &str) -> Result<Named, Diagnostic> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    // A bare word cannot be an address, so it can only be an alias.
    if !input.contains(['/', ':', '\\', '~', '.']) {
        let ups = configured_upstreams(ctx);
        if let Some(u) = ups.iter().find(|u| u.alias.as_deref() == Some(input)) {
            let src = Source::parse(&u.url, &base)?.with_ref(u.follow.clone());
            return Ok(Named {
                source: src,
                alias: Some(input.to_string()),
            });
        }
        let known: Vec<&str> = ups.iter().filter_map(|u| u.alias.as_deref()).collect();
        let mut d = Diagnostic::from_code(
            "source-invalid",
            &[
                ("input", input),
                (
                    "detail",
                    "it is not an address and no [[upstream]] has that alias",
                ),
            ],
        );
        if !known.is_empty() {
            d.hint = format!("Configured sources: {}.", known.join(", "));
        }
        return Err(d);
    }
    Ok(Named {
        source: Source::parse(input, &base)?,
        alias: None,
    })
}
