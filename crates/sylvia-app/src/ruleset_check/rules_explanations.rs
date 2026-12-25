//! The rules about what a panel says a control does, a condition means or an item is for
//! (`explanations`). The panels show each text as it is written, and a thing without one by its
//! name alone, so a missing text is a finding and never a fault in play.

use super::finding::finding;
use super::rules_item_names::declared as item_names;
use super::PACKAGE_RECORD_PATH;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::{PackageManifest, Renderer};
use sylvia_engine::ruleset::state_draft::ELEMENT;
use sylvia_engine::ruleset::state_kinds::Declarations;

const MISSING: &str = "explanation_missing";
const INVALID: &str = "explanation_invalid";
/// The field of a panel's data that holds the texts.
const EXPLANATIONS: &str = "explanations";
/// The field of an entity that lists its conditions, which every panel reads.
const CONDITIONS: &str = "conditions";

/// The texts one panel declares, each under the id of what it explains.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Explanations {
    controls: BTreeMap<String, String>,
    conditions: BTreeMap<String, String>,
    items: BTreeMap<String, String>,
}

/// One thing a player meets by name: its id and where the package declares it.
struct Thing {
    id: String,
    file: &'static str,
    path: String,
}

/// The findings about every text the package's panels declare, and about everything without one.
pub(super) fn explanations(
    id: &str,
    manifest: &PackageManifest,
    record: &Json,
    declarations: Option<&Declarations>,
) -> Vec<RulesetDiagnostic> {
    let groups = [
        ("controls", "control", controls(record)),
        ("conditions", "condition", conditions(record, declarations)),
        ("items", "item", items(manifest)),
    ];
    let mut found = Vec::new();
    let mut explained: BTreeSet<(&str, String)> = BTreeSet::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let Some((at, texts)) = declared(&source) else { continue };
        let at = format!("$.ui_surfaces[{index}].source{at}");
        let invalid = |at: String, message: String, guidance: &str| {
            finding(INVALID, id, PACKAGE_RECORD_PATH, Some(at), message, guidance)
        };
        if surface.renderer_kind().is_some_and(rebuilds_its_data) {
            found.push(invalid(
                at,
                format!("panel '{}' shows only what its renderer draws, so its explanations are lost", surface.identity),
                "Write them in a panel that lists characters, a fight or what is carried. Every panel reads them \
                 there, a map included.",
            ));
            continue;
        }
        let read = match texts {
            Some(texts) => {
                serde_json::from_value::<Explanations>(texts.clone()).map_err(|error| error.to_string())
            }
            None => Err("they aren't a literal".to_owned()),
        };
        let texts = match read {
            Ok(texts) => texts,
            Err(error) => {
                found.push(invalid(
                    at,
                    format!("panel '{}': its explanations can't be read: {error}", surface.identity),
                    "Write a literal with controls, conditions and items, each a text under the id of what it \
                     explains.",
                ));
                continue;
            }
        };
        let texts = [texts.controls, texts.conditions, texts.items];
        for ((group, noun, things), texts) in groups.iter().zip(texts) {
            for (name, text) in texts {
                let at = format!("{at}.{group}.{name}");
                // Without a list of its own a ruleset may hold any condition or item, so none is unknown.
                if !things.is_empty() && !things.iter().any(|thing| thing.id == name) {
                    found.push(invalid(
                        at,
                        format!("the {noun} '{name}' is explained, and the package has no {noun} of that id"),
                        "Correct the id, or remove the text: no panel would show it.",
                    ));
                } else if text.trim().is_empty() || text.contains(['{', '}']) {
                    found.push(invalid(
                        at,
                        format!(
                            "the text of the {noun} '{name}', '{text}', can't be shown to a player as it is"
                        ),
                        "Write what it does in a sentence or two. The panels fill no placeholder in it.",
                    ));
                } else {
                    explained.insert((group, name));
                }
            }
        }
    }
    for (group, noun, things) in &groups {
        for thing in things.iter().filter(|thing| !explained.contains(&(*group, thing.id.clone()))) {
            found.push(finding(
                MISSING,
                id,
                thing.file,
                Some(thing.path.clone()),
                format!("the {noun} '{}' has no explanation, so a player sees its name alone", thing.id),
                &format!(
                    "Say what it does in a sentence or two, in the player's words, under its id in \
                     {EXPLANATIONS}.{group} of a panel's source."
                ),
            ));
        }
    }
    found
}

/// Where a panel's source declares its texts, and the texts when they are a literal: a field of an
/// object source, or part of one literal.
fn declared(source: &Json) -> Option<(String, Option<&Json>)> {
    if source["kind"] == "literal" {
        return source["value"]
            .get(EXPLANATIONS)
            .map(|texts| (format!(".value.{EXPLANATIONS}"), Some(texts)));
    }
    let field = source.get("fields")?.get(EXPLANATIONS)?;
    let texts = (field["kind"] == "literal").then(|| &field["value"]);
    Some((format!(".fields.{EXPLANATIONS}{}", if texts.is_some() { ".value" } else { "" }), texts))
}

/// Whether the host gives this renderer's page a picture of the data in place of the data.
fn rebuilds_its_data(renderer: Renderer) -> bool {
    renderer.is_map() || matches!(renderer, Renderer::PieceTable | Renderer::NetworkGraph)
}

/// Every control of every panel, once each.
fn controls(record: &Json) -> Vec<Thing> {
    let mut things = Things::default();
    for (index, surface) in record["ui_surfaces"].as_array().into_iter().flatten().enumerate() {
        for (place, action) in surface["actions"].as_array().into_iter().flatten().enumerate() {
            things.add(&action["id"], PACKAGE_RECORD_PATH, || {
                format!("$.ui_surfaces[{index}].actions[{place}]")
            });
        }
    }
    things.found
}

/// Every condition a creature can have: the values the `conditions` list of a participant's entity
/// or of a declared kind allows. A ruleset that doesn't list them has none here.
fn conditions(record: &Json, declarations: Option<&Declarations>) -> Vec<Thing> {
    let mut things = Things::default();
    for (index, artifact) in record["participant_artifacts"].as_array().into_iter().flatten().enumerate() {
        let list = &artifact["entity_state_schema"]["properties"][CONDITIONS]["items"]["enum"];
        for (place, value) in list.as_array().into_iter().flatten().enumerate() {
            things.add(value, PACKAGE_RECORD_PATH, || {
                format!(
                    "$.participant_artifacts[{index}].entity_state_schema.properties.{CONDITIONS}.items.enum[{place}]"
                )
            });
        }
    }
    let field = [CONDITIONS.to_owned(), ELEMENT.to_owned()];
    for kind in declarations.into_iter().flat_map(|declarations| declarations.kinds.keys()) {
        let Some(shape) = declarations.and_then(|declarations| declarations.field(kind, &field)) else {
            continue;
        };
        for (place, value) in shape.limits["enum"].as_array().into_iter().flatten().enumerate() {
            things.add(value, PACKAGE_RUNTIME_PATH, || {
                format!("$.state_kinds.{kind}.properties.{CONDITIONS}.items.enum[{place}]")
            });
        }
    }
    things.found
}

/// Every item a panel has a name for.
fn items(manifest: &PackageManifest) -> Vec<Thing> {
    let mut names = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        if let Some(source) = &surface.source {
            item_names(&Json::from(source.clone()), &format!("$.ui_surfaces[{index}].source"), &mut names);
        }
    }
    let mut things = Things::default();
    for (path, item, _) in names {
        things.add(&Json::from(item), PACKAGE_RECORD_PATH, || path);
    }
    things.found
}

/// Things in the order the package declares them, the first place of each.
#[derive(Default)]
struct Things {
    seen: BTreeSet<String>,
    found: Vec<Thing>,
}

impl Things {
    fn add(&mut self, id: &Json, file: &'static str, path: impl FnOnce() -> String) {
        let Some(id) = id.as_str() else { return };
        if self.seen.insert(id.to_owned()) {
            self.found.push(Thing { id: id.to_owned(), file, path: path() });
        }
    }
}
