//! What a character shipped with the app carries, held to what its ruleset's Inventory panel can
//! show: every item has a name there and a count, and the pack lists all the ammunition they can
//! shoot. The character schema checks each field alone, so it takes a pack with none of these.
//!
//! Only shipped characters are held to this. A character a player saved or brings along may carry
//! anything the character schema takes: the panel shows an unnamed item by its id, and one
//! without a count as one.

use super::finding::finding;
use super::rules_item_names::{declared, COUNT};
use std::collections::BTreeMap;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::{PackageManifest, Renderer, SurfaceDeclaration};
use sylvia_domain::schema_admission::validate_parameters;

const UNNAMED: &str = "shipped_item_unnamed";
const UNCOUNTED: &str = "shipped_item_uncounted";
const AMOUNT: &str = "shipped_item_amount";
const SHOTS: &str = "shipped_shots_unlisted";

/// The field that holds how many of each item a character carries.
const COUNTS: &str = "inventory_quantities";

/// The field that holds how many shots of each kind a character has.
const AMMUNITION: &str = "ammunition";

/// The part a character plays in the party. The app fills it in when it opens a shipped character.
const PARTY_ROLE: &str = "party_role";

/// Whether `participant` has the form this ruleset gives one of its characters.
pub fn is_character_of(ruleset: &PackageManifest, participant: &Json) -> bool {
    let Some(participant) = participant.as_object() else { return false };
    ruleset.participant_artifacts.iter().any(|artifact| {
        let mut participant = participant.clone();
        let has_role = |schema: &Json| schema.get(PARTY_ROLE).is_some();
        if artifact.schema.get("properties").is_some_and(has_role) {
            participant.entry(PARTY_ROLE).or_insert_with(|| "player_character".into());
        }
        validate_parameters(&participant, &artifact.schema).is_ok()
    })
}

/// The findings about the pack in `state`, the starting state at `path` in the shipped `file`. A
/// ruleset whose Inventory panels name no items has nothing to hold a pack to.
pub fn check_shipped_pack(
    ruleset: &PackageManifest,
    file: &str,
    path: &str,
    state: &Json,
) -> Vec<RulesetDiagnostic> {
    let names = named_items(ruleset);
    if names.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, item) in state["inventory"].as_array().into_iter().flatten().enumerate() {
        // An item written as an object holds its own name and quantity.
        let Some(item) = item.as_str() else { continue };
        let mut report = |code: &str, message: String, guidance: &str| {
            let path = format!("{path}.inventory[{index}]");
            found.push(finding(code, ruleset.package_id.as_str(), file, Some(path), message, guidance));
        };
        match names.get(item) {
            None => report(
                UNNAMED,
                format!("the ruleset's Inventory panel has no name for the item '{item}'"),
                "Use the id of an item the panel's item_names lists, or add the item there with its name.",
            ),
            Some(name) => {
                if let Some((counted, number)) = amount_of(name, &names) {
                    report(
                        AMOUNT,
                        format!("the item '{item}' is an amount, {name}, written as an item"),
                        &format!("Carry '{counted}' and write {number} as its count in {COUNTS}."),
                    );
                }
            }
        }
        if !state[COUNTS][item].is_number() {
            report(
                UNCOUNTED,
                format!("the character carries '{item}' without a count"),
                &format!("Write how many are carried in {COUNTS}, also when it is one."),
            );
        }
    }
    let pack = state["inventory"].as_array();
    for (kind, shots) in state[AMMUNITION].as_object().into_iter().flatten() {
        let listed = pack.is_some_and(|pack| pack.iter().any(|item| item == kind.as_str()));
        let carried = if listed { &state[COUNTS][kind] } else { &Json::Null };
        if shots.as_i64() != Some(carried.as_i64().unwrap_or(0)) {
            let path = format!("{path}.{AMMUNITION}.{kind}");
            let message =
                format!("the character can shoot {shots} of '{kind}', and their pack says otherwise");
            let guidance = format!("List '{kind}' in inventory, with the same number in {COUNTS}.");
            found.push(finding(SHOTS, ruleset.package_id.as_str(), file, Some(path), message, &guidance));
        }
    }
    found
}

fn is_inventory(surface: &SurfaceDeclaration) -> bool {
    surface.renderer.as_deref() == Some(Renderer::Inventory.as_str())
}

/// Every item the ruleset's Inventory panels name, by id.
fn named_items(ruleset: &PackageManifest) -> BTreeMap<String, String> {
    let mut names = Vec::new();
    for surface in ruleset.ui_surfaces.iter().filter(|surface| is_inventory(surface)) {
        if let Some(source) = &surface.source {
            declared(&Json::from(source.clone()), "$", &mut names);
        }
    }
    names.into_iter().map(|(_, item, name)| (item, name)).collect()
}

/// The item that is counted and the number, when `name` is another item's `{count}` name with the
/// number filled in: "18 gp" beside "{count} gp".
fn amount_of<'a>(name: &'a str, names: &'a BTreeMap<String, String>) -> Option<(&'a str, &'a str)> {
    names.iter().find_map(|(item, counted)| {
        let (before, after) = counted.split_once(COUNT)?;
        let number = name.strip_prefix(before)?.strip_suffix(after)?;
        let whole = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        whole.then_some((item.as_str(), number))
    })
}
