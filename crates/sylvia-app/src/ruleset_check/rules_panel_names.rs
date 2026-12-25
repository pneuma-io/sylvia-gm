//! The names the panels show for a Ruleset's own ids: a spell, a condition, a resource. A panel's
//! data declares them by kind in `names`, each kind as a list or as the path of one in the
//! Ruleset's definitions, so the panel says what the rules say. Without a name a panel has only
//! the id's words ("Hunters Mark"), which is why every id a panel can show is looked for here.
//!
//! [`SHOWN`] is the one list of what the panels name and where a character holds it. The schemas
//! that list their ids are checked as they are; ids no schema lists are checked on the characters
//! the app ships.

use super::finding::finding;
use super::PACKAGE_RECORD_PATH;
use crate::package_runtime::{load_authored_runtime_yaml, PACKAGE_RUNTIME_PATH};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;

const INVALID: &str = "panel_names_invalid";
const MISSING: &str = "panel_name_missing";
/// The field of a panel's data that declares the names, and then holds them by kind and id.
pub const PANEL_NAMES: &str = "names";
/// The field of a panel's data that gives each spell its school.
const SCHOOLS: &str = "spell_categories";
/// Where a path to a list of names starts.
const DEFINITIONS: &str = "definitions.";
/// How many ids one finding writes out.
const WRITTEN_OUT: usize = 12;
const ADVICE: &str =
    "Give each kind under names a map from id to name, the path of one (definitions.<table>), or \
                      a list of these.";

/// What a name is the name of. Two kinds may hold the same id: a spell and an item called shield.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameKind {
    Abilities,
    Backgrounds,
    Classes,
    Conditions,
    Feats,
    Proficiencies,
    Resources,
    Schools,
    Skills,
    Species,
    Spells,
}

impl NameKind {
    fn key(self) -> String {
        serde_json::to_value(self).ok().and_then(|key| key.as_str().map(str::to_owned)).unwrap_or_default()
    }
}

/// Where a kind's names come from.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum NameSource {
    Listed(BTreeMap<String, String>),
    At(String),
    Several(Vec<NameSource>),
}

pub type DeclaredNames = BTreeMap<NameKind, NameSource>;
pub type NamesByKind = BTreeMap<NameKind, BTreeMap<String, String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// The character's participant record.
    Record,
    /// Its entity in the campaign's state.
    Entity,
}

/// How a field holds its ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ids {
    Value,
    Items,
    ItemIds,
    Keys,
}

/// Every field of a character whose ids a panel shows by name.
const SHOWN: [(NameKind, Holder, &str, Ids); 21] = [
    (NameKind::Abilities, Holder::Record, "abilities", Ids::Keys),
    (NameKind::Backgrounds, Holder::Record, "background", Ids::Value),
    (NameKind::Classes, Holder::Record, "classes", Ids::ItemIds),
    (NameKind::Classes, Holder::Record, "class_id", Ids::Value),
    (NameKind::Classes, Holder::Record, "class", Ids::Value),
    (NameKind::Classes, Holder::Entity, "class_id", Ids::Value),
    (NameKind::Conditions, Holder::Entity, "conditions", Ids::Items),
    (NameKind::Feats, Holder::Record, "origin_feats", Ids::Items),
    (NameKind::Feats, Holder::Record, "feats", Ids::Items),
    (NameKind::Proficiencies, Holder::Record, "tool_proficiencies", Ids::Items),
    (NameKind::Proficiencies, Holder::Record, "weapon_proficiencies", Ids::Items),
    (NameKind::Proficiencies, Holder::Record, "armor_proficiencies", Ids::Items),
    (NameKind::Resources, Holder::Entity, "resources", Ids::Keys),
    (NameKind::Skills, Holder::Record, "skill_proficiencies", Ids::Items),
    (NameKind::Skills, Holder::Entity, "expertise_skills", Ids::Items),
    (NameKind::Skills, Holder::Record, "skills", Ids::Keys),
    (NameKind::Skills, Holder::Entity, "skills", Ids::Keys),
    (NameKind::Skills, Holder::Record, "aptitudes", Ids::Keys),
    (NameKind::Skills, Holder::Entity, "aptitudes", Ids::Keys),
    (NameKind::Species, Holder::Record, "species", Ids::Value),
    (NameKind::Spells, Holder::Entity, "prepared_spells", Ids::Items),
];

/// What a panel's source declares under `names`, when it declares any.
pub fn declared_names(source: &Json) -> Option<&Json> {
    let field = source.get("fields")?.get(PANEL_NAMES)?;
    (field["kind"] == "literal").then(|| &field["value"])
}

/// Every declared kind's names, `at` finding what a path leads to. A path that leads to no map of
/// names gives none.
pub fn worked_out(declared: &DeclaredNames, at: &dyn Fn(&str) -> Option<Json>) -> NamesByKind {
    fn add(source: &NameSource, at: &dyn Fn(&str) -> Option<Json>, names: &mut BTreeMap<String, String>) {
        match source {
            NameSource::Listed(listed) => {
                names.extend(listed.iter().map(|(id, name)| (id.clone(), name.clone())));
            }
            NameSource::At(path) => {
                if let Some(found) = at(path).and_then(|found| serde_json::from_value(found).ok()) {
                    add(&NameSource::Listed(found), at, names);
                }
            }
            NameSource::Several(sources) => sources.iter().for_each(|source| add(source, at, names)),
        }
    }
    let mut by_kind = NamesByKind::new();
    for (kind, source) in declared {
        add(source, at, by_kind.entry(*kind).or_default());
    }
    by_kind
}

/// What `path` ("definitions.<table>") leads to in a runtime.
fn defined(runtime: &Data, path: &str) -> Option<Json> {
    path.starts_with(DEFINITIONS).then(|| json_at(runtime, path)).flatten()
}

/// The part of a runtime at a dotted path, as JSON.
fn json_at(runtime: &Data, path: &str) -> Option<Json> {
    path.split('.').try_fold(runtime, |value, key| value.get_str(key))?.to_loaded().to_json().ok()
}

/// Every name the package's panels declare, with what is wrong with a declaration.
fn read(manifest: &PackageManifest, runtime: &Data) -> (NamesByKind, Vec<RulesetDiagnostic>) {
    let mut names = NamesByKind::new();
    let mut found = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let Some(declared) = declared_names(&source) else { continue };
        let mut report = |message: String| {
            found.push(finding(
                INVALID,
                manifest.package_id.as_str(),
                PACKAGE_RECORD_PATH,
                Some(format!("$.ui_surfaces[{index}].source.fields.{PANEL_NAMES}.value")),
                format!("panel '{}': its names {message}", surface.identity),
                ADVICE,
            ));
        };
        let declared: DeclaredNames = match serde_json::from_value(declared.clone()) {
            Ok(declared) => declared,
            Err(error) => {
                report(format!("can't be read: {error}"));
                continue;
            }
        };
        for source in declared.values() {
            for path in paths(source) {
                let table = defined(runtime, path);
                if table
                    .and_then(|table| serde_json::from_value::<BTreeMap<String, String>>(table).ok())
                    .is_none()
                {
                    report(format!("take '{path}', which isn't a map from id to name"));
                }
            }
        }
        for (kind, more) in worked_out(&declared, &|path| defined(runtime, path)) {
            names.entry(kind).or_default().extend(more);
        }
    }
    (names, found)
}

fn paths(source: &NameSource) -> Vec<&str> {
    match source {
        NameSource::Listed(_) => Vec::new(),
        NameSource::At(path) => vec![path],
        NameSource::Several(sources) => sources.iter().flat_map(paths).collect(),
    }
}

/// Whether a panel would have to make words of this: free text ("High Elf") is its own name.
fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte))
}

/// The ids a schema lists for a field, where it lists them.
fn listed(field: &Json, ids: Ids) -> Vec<String> {
    let choices = match ids {
        Ids::Keys => {
            return field["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key.clone())
                .collect()
        }
        Ids::Value => &field["enum"],
        Ids::Items => &field["items"]["enum"],
        Ids::ItemIds => &field["items"]["properties"]["id"]["enum"],
    };
    texts(choices.as_array().into_iter().flatten())
}

/// The ids a character holds in a field.
fn held(field: &Json, ids: Ids) -> Vec<String> {
    let items = field.as_array().into_iter().flatten();
    match ids {
        Ids::Keys => field.as_object().into_iter().flatten().map(|(key, _)| key.clone()).collect(),
        Ids::Value => texts(std::iter::once(field)),
        Ids::Items => texts(items),
        Ids::ItemIds => texts(items.map(|item| &item["id"])),
    }
}

fn texts<'a>(values: impl Iterator<Item = &'a Json>) -> Vec<String> {
    values.filter_map(Json::as_str).map(str::to_owned).collect()
}

/// A numbered resource ("spell_slot_2") is also shown under the name its row shares.
fn with_families(kind: NameKind, ids: Vec<String>) -> BTreeSet<String> {
    let family = |id: &String| {
        let (family, number) = id.rsplit_once('_')?;
        (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then(|| family.to_owned())
    };
    let families: Vec<String> =
        if kind == NameKind::Resources { ids.iter().filter_map(family).collect() } else { Vec::new() };
    ids.into_iter().chain(families).filter(|id| is_id(id)).collect()
}

/// Of `ids`, those with no name of this kind.
fn unnamed(names: &NamesByKind, kind: NameKind, ids: Vec<String>) -> Vec<String> {
    let named =
        |id: &String| names.get(&kind).and_then(|names| names.get(id)).is_some_and(|name| !name.is_empty());
    with_families(kind, ids).into_iter().filter(|id| !named(id)).collect()
}

fn missing(package: &str, file: &str, path: String, kind: NameKind, ids: &[String]) -> RulesetDiagnostic {
    let kind = kind.key();
    let more = ids.len().saturating_sub(WRITTEN_OUT);
    let mut list = ids.iter().take(WRITTEN_OUT).map(String::as_str).collect::<Vec<_>>().join(", ");
    if more > 0 {
        list.push_str(&format!(" and {more} more"));
    }
    finding(
        MISSING,
        package,
        file,
        Some(path),
        format!("a panel can show these {kind} and has no name for them: {list}"),
        &format!("Add each to names.{kind} in a panel's data, with the name the player reads."),
    )
}

/// The findings about the names the package's panels declare, and about every id its schemas and
/// panels list that has none. `raw` is the runtime as it was written.
pub(super) fn panel_names(manifest: &PackageManifest, record: &Json, raw: &Data) -> Vec<RulesetDiagnostic> {
    let id = manifest.package_id.as_str();
    let (names, mut found) = read(manifest, raw);
    let mut report = |file: &str, path: String, kind: NameKind, ids: Vec<String>| {
        let ids = unnamed(&names, kind, ids);
        if !ids.is_empty() {
            found.push(missing(id, file, path, kind, &ids));
        }
    };
    let mut kinds = BTreeSet::new();
    for (index, artifact) in record["participant_artifacts"].as_array().into_iter().flatten().enumerate() {
        kinds.extend(artifact["entity_kind"].as_str());
        for (kind, holder, field, ids) in SHOWN {
            let schema = if holder == Holder::Record { "schema" } else { "entity_state_schema" };
            let path = format!("$.participant_artifacts[{index}].{schema}.properties.{field}");
            let listed = listed(&artifact[schema]["properties"][field], ids);
            report(PACKAGE_RECORD_PATH, path, kind, listed);
        }
    }
    for entity in kinds {
        for (kind, _, field, ids) in SHOWN.iter().filter(|(_, holder, _, _)| *holder == Holder::Entity) {
            let path = format!("$.state_kinds.{entity}.properties.{field}");
            let Some(schema) = json_at(raw, &path[2..]) else { continue };
            let listed = listed(&schema, *ids);
            report(PACKAGE_RUNTIME_PATH, path, *kind, listed);
        }
    }
    let mut schools = BTreeSet::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let of_panel = source["fields"][SCHOOLS]["value"].as_object().into_iter().flatten().map(|(_, id)| id);
        let new: Vec<String> = texts(of_panel).into_iter().filter(|id| schools.insert(id.clone())).collect();
        let path = format!("$.ui_surfaces[{index}].source.fields.{SCHOOLS}.value");
        report(PACKAGE_RECORD_PATH, path, NameKind::Schools, new);
    }
    found
}

/// Every name the panels of `ruleset` show, whose runtime file holds `runtime`.
pub(super) fn shown_names(ruleset: &PackageManifest, runtime: &[u8]) -> NamesByKind {
    load_authored_runtime_yaml(runtime).map(|runtime| read(ruleset, &runtime).0).unwrap_or_default()
}

/// The findings about the ids of a character shipped in `file` at `path` that `names` (from
/// [`super::names_by_package`]) leaves out. It covers what a schema leaves open.
pub fn check_shipped_names(
    ruleset: &PackageManifest,
    names: &NamesByKind,
    file: &str,
    path: &str,
    character: &Json,
) -> Vec<RulesetDiagnostic> {
    let shown = SHOWN.iter().filter_map(|(kind, holder, field, ids)| {
        let part = if *holder == Holder::Record { "participant" } else { "entity_state" };
        let ids = unnamed(names, *kind, held(&character[part][field], *ids));
        let path = format!("{path}.{part}.{field}");
        (!ids.is_empty()).then(|| missing(ruleset.package_id.as_str(), file, path, *kind, &ids))
    });
    shown.collect()
}
