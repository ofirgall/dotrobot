//! Following upstreams (ARCHITECTURE §13.2): fold the bundles and packages an `[[upstream]]`
//! imports into a repo, under their bare names, with the provenance that says where each one
//! came from.
//!
//! The caller resolves each upstream on its own first (its own upstreams, its committed
//! overrides, never a machine profile or machine scope) and hands the result in as a [`UpstreamLayer`];
//! this module only composes. It never touches the disk, so what a source contains is data
//! here, never something that runs.
//!
//! What a layer contributes:
//! - the imported bundles and packages, and everything they need (a bundle's `include` and
//!   members, a package's `requires`), keyed by bare name. A bare name that a local item or
//!   another upstream already has is `name-collision`, until `rename` (`--as`) moves it;
//! - the upstream's `dots.toml` contributions, as the lowest layer (tags, paths, platforms,
//!   providers, provider options, priorities; the repo's own keys win);
//! - the upstream's `[settings]` values, as the `upstream` scope of the settings precedence.
//!
//! The effective definition of every followed item (the upstream's committed overrides folded
//! in) is kept in [`Follows::defs`]: the local overrides layer on top of that, not on top of the
//! raw file in the checkout.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use dots_core::Diagnostic;
use serde_json::Value;

use crate::repo::Repo;
use crate::types::{Bundle, Followed, Package, SettingValues, Upstream};

/// Bundle or package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKind {
    Bundle,
    Package,
}

impl ItemKind {
    /// The word of an import entry and of `dots add`: `bundle` or `pkg`.
    pub fn word(self) -> &'static str {
        match self {
            ItemKind::Bundle => "bundle",
            ItemKind::Package => "pkg",
        }
    }

    pub fn noun(self) -> &'static str {
        match self {
            ItemKind::Bundle => "bundle",
            ItemKind::Package => "package",
        }
    }
}

/// An upstream, resolved: the unit [`Repo::follow`] composes.
#[derive(Debug, Clone)]
pub struct UpstreamLayer {
    /// The alias that addresses it (`<alias>:<name>`).
    pub alias: String,
    /// Canonical url, as `[[upstream]] url` stores it.
    pub url: String,
    /// The pinned commit.
    pub rev: String,
    /// The `[[upstream]]` entry: `import`, `rename` and the policies.
    pub entry: Upstream,
    /// The upstream's repo, already composed with its own upstreams and with its committed
    /// overrides applied (`Repo::effective`).
    pub repo: Repo,
}

/// One followed upstream, as recorded on the composed repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedUpstream {
    pub alias: String,
    pub url: String,
    pub rev: String,
    /// The package keys here that the entry's `exclude` names.
    pub exclude: Vec<String>,
    pub trust: Option<String>,
    pub scripts: Option<String>,
    pub skills: Option<String>,
    pub integrity: Option<String>,
}

/// What following added to a repo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Follows {
    pub upstreams: Vec<FollowedUpstream>,
    /// The explicitly imported items, by their key in this repo.
    pub roots: Vec<(ItemKind, String)>,
    /// One synthetic bundle per upstream with imports, `upstream:<alias>`: it includes the
    /// imported bundles and lists the imported packages. The caller adds these to the machine's
    /// selected bundles, which is what puts followed items in the resolved set (and gives
    /// `why` the path `machine → upstream:<alias> → …`).
    pub selected: Vec<String>,
    /// `<alias>:<name in the upstream>` to the key here, per kind.
    pub packages: BTreeMap<String, String>,
    pub bundles: BTreeMap<String, String>,
    /// The effective definition of each followed object by address (`pkg:<key>`,
    /// `bundle:<key>`): the base the local overrides merge onto.
    pub defs: BTreeMap<String, Value>,
    /// `[settings]` of the upstreams' `dots.toml`: the `upstream` settings scope.
    pub settings: SettingValues,
    /// Items an `[[upstream]]` lists in `ejected` whose local copy exists: the key here, per
    /// kind. They are local items now; the upstream no longer supplies them.
    pub ejected: BTreeSet<(ItemKind, String)>,
}

impl Follows {
    pub fn is_empty(&self) -> bool {
        self.upstreams.is_empty()
    }
}

impl Repo {
    /// The key of the followed package addressed `<alias>:<name>`.
    pub fn followed_package(&self, address: &str) -> Option<&str> {
        self.follows.packages.get(address).map(String::as_str)
    }

    /// The key of the followed bundle addressed `<alias>:<name>`.
    pub fn followed_bundle(&self, address: &str) -> Option<&str> {
        self.follows.bundles.get(address).map(String::as_str)
    }

    /// Compose `layers` into this repo (see the module docs).
    pub fn follow(mut self, layers: Vec<UpstreamLayer>) -> Result<Repo, Vec<Diagnostic>> {
        let mut errors: Vec<Diagnostic> = Vec::new();
        // Who owns each key in this repo: `None` is a local item.
        let mut claimed: BTreeMap<(ItemKind, String), String> = BTreeMap::new();

        for layer in layers {
            self.follow_one(layer, &mut claimed, &mut errors);
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }

    fn follow_one(
        &mut self,
        layer: UpstreamLayer,
        claimed: &mut BTreeMap<(ItemKind, String), String>,
        errors: &mut Vec<Diagnostic>,
    ) {
        let UpstreamLayer {
            alias,
            url,
            rev,
            entry,
            repo: up,
        } = layer;
        let who = format!("{alias} ({url})");

        // 1. What is imported, by name in the upstream.
        let mut explicit: Vec<(ItemKind, String)> = Vec::new();
        for imp in &entry.import {
            match parse_import(imp) {
                Some((kind, name)) => {
                    let present = match kind {
                        ItemKind::Bundle => up.bundles.contains_key(&name),
                        ItemKind::Package => up.packages.contains_key(&name),
                    };
                    if present {
                        explicit.push((kind, name));
                    } else {
                        errors.push(Diagnostic::from_code(
                            "upstream-item-missing",
                            &[
                                ("alias", &alias),
                                ("kind", kind.noun()),
                                ("name", &name),
                                ("rev", rev.get(..7).unwrap_or(&rev)),
                            ],
                        ));
                    }
                }
                None => errors.push(Diagnostic::from_code(
                    "upstream-import-invalid",
                    &[("alias", &alias), ("import", imp)],
                )),
            }
        }

        // 2. Everything they need.
        let closure = closure_of(&up, &explicit);

        // 3. Where each lands in this repo.
        let key_of = |kind: ItemKind, name: &str| -> String {
            entry
                .rename
                .get(&format!("{}:{name}", kind.word()))
                .cloned()
                .unwrap_or_else(|| name.to_string())
        };
        let mut pkg_map: BTreeMap<String, String> = BTreeMap::new();
        let mut bundle_map: BTreeMap<String, String> = BTreeMap::new();
        for (kind, name) in &closure {
            let key = key_of(*kind, name);
            match kind {
                ItemKind::Package => pkg_map.insert(name.clone(), key),
                ItemKind::Bundle => bundle_map.insert(name.clone(), key),
            };
        }

        // Taken over with `dots eject`: the local copy is the item (when there is one).
        let mut taken: BTreeSet<(ItemKind, String)> = BTreeSet::new();
        for e in &entry.ejected {
            let Some((kind, name)) = parse_import(e) else {
                errors.push(Diagnostic::from_code(
                    "upstream-import-invalid",
                    &[("alias", &alias), ("import", e)],
                ));
                continue;
            };
            if !closure.contains(&(kind, name.clone())) {
                continue;
            }
            let key = match kind {
                ItemKind::Package => pkg_map[&name].clone(),
                ItemKind::Bundle => bundle_map[&name].clone(),
            };
            let local = match kind {
                ItemKind::Package => self.packages.contains_key(&key),
                ItemKind::Bundle => self.bundles.contains_key(&key),
            };
            if local {
                taken.insert((kind, name));
            }
        }

        // 4. Collisions: with a local item, and with another upstream's item.
        for (kind, name) in &closure {
            if taken.contains(&(*kind, name.clone())) {
                continue;
            }
            let key = match kind {
                ItemKind::Package => &pkg_map[name],
                ItemKind::Bundle => &bundle_map[name],
            };
            let local = match kind {
                ItemKind::Package => self.packages.contains_key(key),
                ItemKind::Bundle => self.bundles.contains_key(key),
            };
            let other = claimed.get(&(*kind, key.clone()));
            if local || other.is_some() {
                let left = match other {
                    Some(o) => o.clone(),
                    None => match kind {
                        ItemKind::Package => self.package_file(key),
                        ItemKind::Bundle => self.bundle_file(key),
                    },
                };
                let mut d = Diagnostic::from_code(
                    "name-collision",
                    &[("name", key), ("left", &left), ("right", &who)],
                );
                d.hint = format!(
                    "Rename the followed {} with `dots add {} {alias}:{name} --as <name>`, or add `rename = {{ \"{}:{name}\" = \"<name>\" }}` to the `[[upstream]]` `{alias}` in dots.toml.",
                    kind.noun(),
                    kind.word(),
                    kind.word(),
                );
                errors.push(d);
            } else {
                claimed.insert((*kind, key.clone()), who.clone());
            }
        }
        if !errors.is_empty() {
            return;
        }

        // 5. The items.
        let renames = pkg_map.iter().any(|(a, b)| a != b) || bundle_map.iter().any(|(a, b)| a != b);
        for (kind, name) in &closure {
            let is_explicit = explicit.contains(&(*kind, name.clone()));
            if taken.contains(&(*kind, name.clone())) {
                // A local item now: selected like an import, but not supplied by the upstream.
                let key = match kind {
                    ItemKind::Package => pkg_map[name].clone(),
                    ItemKind::Bundle => bundle_map[name].clone(),
                };
                if is_explicit {
                    self.follows.roots.push((*kind, key.clone()));
                }
                self.follows.ejected.insert((*kind, key));
                continue;
            }
            let followed = |key_name: &str| Followed {
                alias: alias.clone(),
                url: url.clone(),
                rev: rev.clone(),
                name: key_name.to_string(),
                explicit: is_explicit,
            };
            match kind {
                ItemKind::Package => {
                    let key = pkg_map[name].clone();
                    let typed = &up.packages[name];
                    let json = definition_json(&up, "pkg", name);
                    let mut pkg = typed.clone();
                    let mut def = json.clone();
                    if let (Some(j), true) = (json, renames || key != *name) {
                        let mut j = j;
                        rewrite_package(&mut j, &key, &pkg_map);
                        match rebuild_package(&j, typed) {
                            Ok(p) => pkg = p,
                            Err(e) => {
                                errors.push(Diagnostic::from_code(
                                    "schema-invalid-value",
                                    &[("key", "name"), ("detail", &e)],
                                ));
                                continue;
                            }
                        }
                        def = Some(j);
                    } else {
                        pkg.name = key.clone();
                    }
                    pkg.followed = Some(followed(name));
                    if let Some(d) = def {
                        self.follows.defs.insert(format!("pkg:{key}"), d);
                    }
                    self.follows
                        .packages
                        .insert(format!("{alias}:{name}"), key.clone());
                    if is_explicit {
                        self.follows.roots.push((ItemKind::Package, key.clone()));
                    }
                    self.packages.insert(key, pkg);
                }
                ItemKind::Bundle => {
                    let key = bundle_map[name].clone();
                    let typed = &up.bundles[name];
                    let json = definition_json(&up, "bundle", name);
                    let mut b = typed.clone();
                    let mut def = json.clone();
                    if let (Some(j), true) = (json, renames) {
                        let mut j = j;
                        rewrite_bundle(&mut j, &pkg_map, &bundle_map);
                        match rebuild_bundle(&j, typed) {
                            Ok(nb) => b = nb,
                            Err(e) => {
                                errors.push(Diagnostic::from_code(
                                    "schema-invalid-value",
                                    &[("key", "packages"), ("detail", &e)],
                                ));
                                continue;
                            }
                        }
                        def = Some(j);
                    }
                    b.name = key.clone();
                    b.followed = Some(followed(name));
                    if let Some(d) = def {
                        self.follows.defs.insert(format!("bundle:{key}"), d);
                    }
                    self.follows
                        .bundles
                        .insert(format!("{alias}:{name}"), key.clone());
                    if is_explicit {
                        self.follows.roots.push((ItemKind::Bundle, key.clone()));
                    }
                    self.bundles.insert(key, b);
                }
            }
        }

        // The selection: one synthetic bundle per upstream.
        let mut sel = Bundle {
            schema: 1,
            description: Some(format!("What this repo imports from {who}")),
            ..Bundle::default()
        };
        for (kind, key) in &self.follows.roots {
            let ours = match kind {
                ItemKind::Bundle => self.bundles.get(key).and_then(|b| b.followed.as_ref()),
                ItemKind::Package => self.packages.get(key).and_then(|p| p.followed.as_ref()),
            };
            let ejected = self.follows.ejected.contains(&(*kind, key.clone()));
            if !ejected && ours.is_none_or(|f| f.alias != alias) {
                continue;
            }
            match kind {
                ItemKind::Bundle => sel.include.push(key.clone()),
                ItemKind::Package => sel
                    .packages
                    .push(crate::types::BundleMember::Name(key.clone())),
            }
        }
        if !sel.include.is_empty() || !sel.packages.is_empty() {
            let name = format!("upstream:{alias}");
            sel.name = name.clone();
            sel.followed = Some(Followed {
                alias: alias.clone(),
                url: url.clone(),
                rev: rev.clone(),
                name: alias.clone(),
                explicit: true,
            });
            self.bundles.insert(name.clone(), sel);
            self.follows.selected.push(name);
        }

        // 6. The upstream's own `dots.toml`, as the lowest layer.
        self.merge_manifest_below(&up);
        for (pkg, values) in &up.manifest.settings {
            let slot = self.follows.settings.entry(pkg.clone()).or_default();
            for (k, v) in values {
                slot.insert(k.clone(), v.clone());
            }
        }
        // `exclude` names packages of the upstream; here they are keys (after `rename`).
        let exclude: Vec<String> = entry
            .exclude
            .iter()
            .map(|e| e.strip_prefix("pkg:").unwrap_or(e))
            .filter_map(|n| pkg_map.get(n).cloned())
            .collect();
        self.follows.upstreams.push(FollowedUpstream {
            alias,
            url,
            rev,
            exclude,
            trust: entry.trust,
            scripts: entry.scripts,
            skills: entry.skills,
            integrity: entry.integrity,
        });
    }

    /// The upstream's contributions where this repo says nothing: this repo always wins.
    fn merge_manifest_below(&mut self, up: &Repo) {
        let m = &mut self.manifest;
        let u = &up.manifest;
        for (k, v) in &u.priority {
            m.priority.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &u.tags {
            m.tags.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &u.paths {
            m.paths.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &u.platforms {
            m.platforms.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &u.providers {
            m.providers.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &u.provider {
            m.provider.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
}

/// `bundle:cli` or `pkg:ghostty`.
pub fn parse_import(s: &str) -> Option<(ItemKind, String)> {
    let (kind, name) = s.split_once(':')?;
    let kind = match kind {
        "bundle" => ItemKind::Bundle,
        "pkg" => ItemKind::Package,
        _ => return None,
    };
    (!name.is_empty() && !name.contains(':')).then(|| (kind, name.to_string()))
}

/// The imported items and what they need: a bundle's `include`s and members, a package's
/// `requires`. Names the upstream does not define are left for the resolver to report.
pub fn closure_of(up: &Repo, roots: &[(ItemKind, String)]) -> BTreeSet<(ItemKind, String)> {
    let mut seen: BTreeSet<(ItemKind, String)> = BTreeSet::new();
    let mut queue: VecDeque<(ItemKind, String)> = roots.iter().cloned().collect();
    while let Some((kind, name)) = queue.pop_front() {
        let known = match kind {
            ItemKind::Bundle => up.bundles.contains_key(&name),
            ItemKind::Package => up.packages.contains_key(&name),
        };
        if !known || !seen.insert((kind, name.clone())) {
            continue;
        }
        match kind {
            ItemKind::Bundle => {
                let b = &up.bundles[&name];
                queue.extend(b.include.iter().map(|n| (ItemKind::Bundle, n.clone())));
                queue.extend(
                    b.packages
                        .iter()
                        .map(|m| (ItemKind::Package, m.name().to_string())),
                );
            }
            ItemKind::Package => {
                let p = &up.packages[&name];
                queue.extend(
                    p.requires
                        .iter()
                        .map(|r| (ItemKind::Package, r.name().to_string())),
                );
            }
        }
    }
    seen
}

/// The upstream's effective definition of `<word>:<name>`, without the `platform` tables the
/// upstream already merged for this machine's chain.
fn definition_json(up: &Repo, word: &str, name: &str) -> Option<Value> {
    let info = up.effective.as_ref()?;
    let mut v = info
        .objects
        .get(&format!("{word}:{name}"))?
        .effective
        .clone();
    if let Value::Object(m) = &mut v {
        m.remove("platform");
    }
    Some(v)
}

fn rename_in(list: &mut Value, map: &BTreeMap<String, String>) {
    let Value::Array(items) = list else { return };
    for it in items {
        match it {
            Value::String(s) => {
                if let Some(n) = map.get(s.as_str()) {
                    *s = n.clone();
                }
            }
            Value::Object(o) => {
                if let Some(Value::String(s)) = o.get_mut("name")
                    && let Some(n) = map.get(s.as_str())
                {
                    *s = n.clone();
                }
            }
            _ => {}
        }
    }
}

/// An upstream item's definition as it reads here: `name` set to `key`, and the references to
/// renamed items (`requires`, `after`, `include`, `packages`, bundle `settings`) pointing at their
/// new names. `pkgs` and `bundles` map names in the upstream to keys here. `dots eject` and
/// `uneject` use it on the upstream's own file.
pub fn rewrite_followed(
    kind: ItemKind,
    v: &mut Value,
    key: &str,
    pkgs: &BTreeMap<String, String>,
    bundles: &BTreeMap<String, String>,
) {
    match kind {
        ItemKind::Package => rewrite_package(v, key, pkgs),
        ItemKind::Bundle => rewrite_bundle(v, pkgs, bundles),
    }
}

fn rewrite_package(v: &mut Value, key: &str, pkgs: &BTreeMap<String, String>) {
    let Value::Object(m) = v else { return };
    m.insert("name".into(), Value::String(key.to_string()));
    for field in ["requires", "after", "conflicts", "replaces"] {
        if let Some(list) = m.get_mut(field) {
            rename_in(list, pkgs);
        }
    }
}

fn rewrite_bundle(
    v: &mut Value,
    pkgs: &BTreeMap<String, String>,
    bundles: &BTreeMap<String, String>,
) {
    let Value::Object(m) = v else { return };
    if let Some(list) = m.get_mut("include") {
        rename_in(list, bundles);
    }
    if let Some(list) = m.get_mut("packages") {
        rename_in(list, pkgs);
    }
    if let Some(Value::Object(settings)) = m.get_mut("settings") {
        let moved: Vec<(String, String)> = settings
            .keys()
            .filter_map(|k| {
                pkgs.get(k)
                    .filter(|n| *n != k)
                    .map(|n| (k.clone(), n.clone()))
            })
            .collect();
        for (old, new) in moved {
            if let Some(val) = settings.remove(&old) {
                settings.insert(new, val);
            }
        }
    }
}

/// A typed package from a definition value, keeping what the loader (not the value) provides.
pub(crate) fn rebuild_package(v: &Value, from: &Package) -> Result<Package, String> {
    let mut p = serde_json::from_value::<Package>(v.clone()).map_err(|e| e.to_string())?;
    p.finish()?;
    p.dir = from.dir.clone();
    p.rel = from.rel.clone();
    p.escape_hatch_paths = from.escape_hatch_paths.clone();
    p.spans = from.spans.clone();
    p.manual = from.manual.clone();
    p.followed = from.followed.clone();
    Ok(p)
}

pub(crate) fn rebuild_bundle(v: &Value, from: &Bundle) -> Result<Bundle, String> {
    let mut b = serde_json::from_value::<Bundle>(v.clone()).map_err(|e| e.to_string())?;
    b.name = from.name.clone();
    b.path = from.path.clone();
    b.spans = from.spans.clone();
    b.followed = from.followed.clone();
    Ok(b)
}
