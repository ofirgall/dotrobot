//! `dots edit <target> [--kind <kind>] [--machine] [--write --expect <sha|none>]`.
//!
//! Resolution, read, editor and write modes arrive in later steps of the `cli-edit` change;
//! for now every call reports `not-implemented`.

use dots_core::Report;

use crate::app::Context;
use crate::cli::EditKind;

/// The parsed arguments of `dots edit`.
#[derive(Debug)]
pub struct EditArgs<'a> {
    pub target: &'a str,
    pub kind: Option<EditKind>,
    pub machine: bool,
    pub write: bool,
    pub expect: Option<&'a str>,
}

pub fn run(_ctx: &Context, args: &EditArgs<'_>) -> Report {
    let _ = (args.target, args.kind, args.machine, args.write, args.expect);
    Report::not_implemented("edit")
}
