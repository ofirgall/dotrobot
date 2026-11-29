//! Declarative provider definitions that ship in the binary (spec `provider-contract` "Bundled
//! provider definitions"): `gh-ext`, `herdr-plugin`, `pi-package`, `hyprpm` and `psmodule`.
//!
//! A repo enables them with `[providers] use = ["gh-ext", ...]` in `dots.toml`. A
//! `[providers.<id>]` table next to `use` overrides single keys of the bundled definition
//! (shallow: an overridden key replaces the bundled one, the rest stay). A table for an id that
//! `use` does not list is an ordinary user-defined provider, as before.

use serde_json::{Map, Value};

/// `(id, definition)`: the files in `crates/dots-providers/bundled/`.
const DEFS: &[(&str, &str)] = &[
    ("gh-ext", include_str!("../bundled/gh-ext.toml")),
    ("herdr-plugin", include_str!("../bundled/herdr-plugin.toml")),
    ("pi-package", include_str!("../bundled/pi-package.toml")),
    ("hyprpm", include_str!("../bundled/hyprpm.toml")),
    ("psmodule", include_str!("../bundled/psmodule.toml")),
];

/// The ids of the bundled definitions.
pub fn ids() -> impl Iterator<Item = &'static str> {
    DEFS.iter().map(|(id, _)| *id)
}

pub fn is_bundled(id: &str) -> bool {
    DEFS.iter().any(|(i, _)| *i == id)
}

/// The bundled definition of `id`, as a provider table.
pub fn definition(id: &str) -> Option<Value> {
    let (_, text) = DEFS.iter().find(|(i, _)| *i == id)?;
    // Our own files: a parse failure is a bug caught by the tests.
    toml_edit::de::from_str(text).ok()
}

/// The ids a `[providers]` table lists in `use`.
pub fn use_list(providers: &std::collections::BTreeMap<String, Value>) -> Vec<String> {
    providers
        .get("use")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The definition of `id` for a repo whose `dots.toml` has `table` for it (if any) and lists
/// `used` in `use`: the bundled one with the table's keys on top when `used` names it, else
/// the table as a user-defined provider.
pub fn effective(id: &str, table: Option<&Value>, used: &[String]) -> Option<Value> {
    if used.iter().any(|u| u == id)
        && let Some(base) = definition(id)
    {
        let mut m: Map<String, Value> = base.as_object().cloned().unwrap_or_default();
        for (k, v) in table.and_then(Value::as_object).into_iter().flatten() {
            m.insert(k.clone(), v.clone());
        }
        return Some(Value::Object(m));
    }
    table.cloned()
}

/// Why a bundled provider the repo does not list in `use` is unknown.
pub fn not_enabled_hint(id: &str) -> Option<String> {
    is_bundled(id).then(|| {
        format!("`{id}` is a bundled provider: enable it with `[providers] use = [\"{id}\"]` in dots.toml")
    })
}

/// The keys of a provider definition (`[providers.<id>]` in `dots.toml`).
pub const DEFINITION_KEYS: &[&str] = &[
    "available",
    "bootstrap",
    "installed",
    "version",
    "install",
    "upgrade",
    "uninstall",
    "latest",
    "batch",
    "shell",
    "vars",
    "review",
    "lock",
];

/// The keys a package's `[providers.<id>]` block of a declarative provider takes: the common
/// provider keys, `source` (what `{source}` stands for) and `version`.
pub const PACKAGE_KEYS: &[&str] = &[
    "name",
    "id",
    "bin",
    "bins",
    "shim",
    "when",
    "requires_sudo",
    "source",
    "version",
];

/// The definition keys of a table (a package's block may hold both a definition and its own
/// `source`, `name`, ...).
pub fn definition_keys(table: &Value) -> Value {
    const KEYS: &[&str] = DEFINITION_KEYS;
    Value::Object(
        table
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| KEYS.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom::CustomDef;

    #[test]
    fn every_bundled_definition_parses() {
        for id in ids() {
            let t = definition(id).unwrap_or_else(|| panic!("{id} does not parse as TOML"));
            CustomDef::from_json(id, &t).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }
}
