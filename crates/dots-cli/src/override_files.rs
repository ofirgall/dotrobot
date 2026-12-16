//! Where override files live and what a new one starts with. Shared by `dots override edit` and
//! `dots edit`.

use std::path::{Path, PathBuf};

use dots_model::{Address, EffectiveInfo, Scope, Sub};

use crate::app::Context;

/// The override file for an address's object, relative to an override directory.
pub(crate) fn file_for(addr: &Address) -> Option<PathBuf> {
    match addr {
        Address::Pkg { name, .. } => Some(Path::new("packages").join(name).join("override.toml")),
        Address::Bundle { name, .. } => Some(Path::new("bundles").join(format!("{name}.toml"))),
        Address::Item { .. } => None,
        _ => Some(PathBuf::from("dots.toml")),
    }
}

/// What a new override file starts with: `schema = 1` and, for a part of an object, the table
/// that targets it.
pub(crate) fn scaffold(addr: &Address) -> String {
    let sub = match addr {
        Address::Pkg { sub, .. } | Address::Item { sub, .. } | Address::Bundle { sub, .. } => {
            sub.as_ref()
        }
        _ => None,
    };
    let q = |s: &str| toml_edit::Key::new(s).to_string();
    let table = match sub {
        Some(Sub::File(v)) => Some(format!("[files.{}]", q(v))),
        Some(Sub::Skill(v)) => Some(format!("[skills.{}]", q(v))),
        Some(Sub::Setting(v)) => Some(format!("[settings.{}]", q(v))),
        Some(Sub::Provider(v)) => Some(format!("[providers.{}]", q(v))),
        Some(Sub::Manual(v)) => Some(format!("[manual.{}]", q(v))),
        Some(Sub::Hook(v)) => Some(format!("[hooks.{}]", q(v))),
        Some(Sub::Member(v)) => Some(format!("[members.{}]", q(v))),
        None => None,
    };
    match table {
        Some(t) => format!("schema = 1\n\n{t}\n"),
        None => "schema = 1\n".to_string(),
    }
}

/// The scope an override edit targets and its override directory: `<root>/overrides` for the
/// repo, `<config>/overrides` for the machine.
pub(crate) fn scope_dir(ctx: &Context, root: &Path, machine: bool) -> (Scope, PathBuf) {
    if machine {
        (Scope::Machine, ctx.dirs.config.join("overrides"))
    } else {
        (Scope::Repo, root.join("overrides"))
    }
}

/// Where an override address's file is, when the object it belongs to exists (a part of it need
/// not: an override can add one). `None` means nothing to edit at that address.
pub(crate) fn override_target(
    ctx: &Context,
    root: &Path,
    info: &EffectiveInfo,
    addr: &Address,
    machine: bool,
) -> Option<(Scope, PathBuf)> {
    if !info.objects.contains_key(&addr.object()) {
        return None;
    }
    let rel = file_for(addr)?;
    let (scope, dir) = scope_dir(ctx, root, machine);
    Some((scope, dir.join(rel)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_quotes_keys_as_valid_toml() {
        for key in ["~/.zshrc", "a\"b", "back\\slash", "plain", "del\u{7f}"] {
            let addr = Address::Pkg {
                name: "p".into(),
                sub: Some(Sub::File(key.into())),
            };
            let doc: toml_edit::DocumentMut = scaffold(&addr).parse().unwrap();
            let files = doc["files"].as_table().unwrap();
            assert!(files.contains_key(key), "{key}: {doc}");
        }
    }
}
