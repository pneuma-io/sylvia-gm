//! The party of a No Ruleset campaign (`docs/design/no-ruleset-campaigns.md` section 4).
//!
//! A No Ruleset campaign has no Ruleset to make participants from, so its Player Character and
//! companions are Campaign State records. The Start resolves the player's choices (character
//! cards, or a typed Player Character) into party members saved in the construction basis
//! ([`resolve_party`]); the handoff turns those members into the records it seeds
//! ([`party_records`]). A card is used as it is: it has no statistics to adapt.

use crate::character_card_import::IMPORTED_SUMMARY;
use crate::character_profiles::{load_character_profile, without_kept_settings, CharacterProfile};
use crate::lorebook_library::LOREBOOKS_INPUT_KEY;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use sylvia_base::text;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::validate_authority_identity;
use sylvia_domain::error::{DomainError, DomainResult};
use sylvia_domain::package_library::canonical_json_bytes;

/// The construction basis key that holds the party members.
pub const PARTY_INPUT_KEY: &str = "no_ruleset_party";
/// The most companions a No Ruleset party may start with when its Plan sets no limit.
pub const DEFAULT_MAX_COMPANIONS: usize = 5;
const MAX_TYPED_NAME_CHARS: usize = 160;
const MAX_TYPED_DESCRIPTION_CHARS: usize = 4_000;
const MAX_SLUG_CHARS: usize = 40;

/// The player's Player Character choice at the Start.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerChoice {
    /// A saved character card, by its library identity.
    Card(String),
    /// A name and short description typed in the interview.
    Typed { name: String, description: String },
}

/// One seeded Campaign State record: its identity, its kind (`entity` or `fact`) and payload.
#[derive(Debug, Clone, PartialEq)]
pub struct PartyRecord {
    pub record_id: String,
    pub kind: &'static str,
    pub payload: JsonMap,
}

fn rejected(message: &str) -> DomainError {
    DomainError::command_rejected_with(message, "no_ruleset_party_invalid", Vec::new())
}

/// A lowercase ASCII slug of `name` for a record identity, `character` when nothing is left.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= MAX_SLUG_CHARS {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "character".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// A record identity `<prefix>-<slug>` not in `taken`, numbered from 2 when it is.
fn unique_id(prefix: &str, name: &str, taken: &mut BTreeSet<String>) -> String {
    let base = format!("{prefix}-{}", slug(name));
    let mut candidate = base.clone();
    let mut number = 2;
    while taken.contains(&candidate) {
        candidate = format!("{base}-{number}");
        number += 1;
    }
    taken.insert(candidate.clone());
    candidate
}

fn card_member(role: &str, record_id: String, card: &CharacterProfile) -> Json {
    json!({
        "role": role,
        "record_id": record_id,
        "name": card.profile["name"],
        "card": without_kept_settings(&card.snapshot()),
    })
}

/// `resolve_party`: the party members a No Ruleset Start saves in its construction basis.
///
/// `reserved_ids` are record identities already used by the Plan's own world, which the party
/// must not reuse. A card can't be both the Player Character and a companion, and a companion
/// can't be chosen twice.
pub fn resolve_party(
    storage_root: &Path,
    player: &PlayerChoice,
    companion_ids: &[String],
    max_companions: usize,
    reserved_ids: &BTreeSet<String>,
) -> DomainResult<Vec<Json>> {
    if companion_ids.len() > max_companions {
        return Err(rejected(&format!("Choose at most {max_companions} companions")));
    }
    let mut seen_cards = BTreeSet::new();
    if let PlayerChoice::Card(artifact_id) = player {
        seen_cards.insert(artifact_id.as_str());
    }
    for artifact_id in companion_ids {
        if !seen_cards.insert(artifact_id.as_str()) {
            return Err(rejected("A character card can join the party only once"));
        }
    }
    let mut taken = reserved_ids.clone();
    let mut members = Vec::new();
    match player {
        PlayerChoice::Card(artifact_id) => {
            let card = load_character_profile(storage_root, artifact_id, None)?;
            let id = unique_id("pc", card.profile["name"].as_str().unwrap_or(""), &mut taken);
            members.push(card_member("player_character", id, &card));
        }
        PlayerChoice::Typed { name, description } => {
            let name = text::strip(name);
            let description = text::strip(description);
            if name.is_empty() || text::len(name) > MAX_TYPED_NAME_CHARS {
                return Err(rejected("The Player Character needs a name of up to 160 characters"));
            }
            if text::len(description) > MAX_TYPED_DESCRIPTION_CHARS {
                return Err(rejected("The Player Character description is longer than 4000 characters"));
            }
            let id = unique_id("pc", name, &mut taken);
            members.push(json!({
                "role": "player_character",
                "record_id": id,
                "name": name,
                "description": description,
                "card": Json::Null,
            }));
        }
    }
    for artifact_id in companion_ids {
        let card = load_character_profile(storage_root, artifact_id, None)?;
        let id = unique_id("companion", card.profile["name"].as_str().unwrap_or(""), &mut taken);
        members.push(card_member("companion", id, &card));
    }
    Ok(members)
}

/// Copy a nonblank text field, trimmed, into `attributes` under `key`.
fn copy_text(attributes: &mut JsonMap, key: &str, value: Option<&Json>) {
    if let Some(Json::String(text)) = value {
        let text = text::strip(text);
        if !text.is_empty() {
            attributes.insert(key.into(), Json::String(text.to_owned()));
        }
    }
}

/// The card fields a record keeps (section 4): summary, identity and biography. Dialogue
/// examples, lore and assets stay in the card.
fn card_attributes(profile: &Json) -> JsonMap {
    let mut attributes = JsonMap::new();
    // An imported card's summary is a placeholder, not a description of the character.
    if profile.get("summary").and_then(Json::as_str) != Some(IMPORTED_SUMMARY) {
        copy_text(&mut attributes, "summary", profile.get("summary"));
    }
    if let Some(identity) = profile.get("identity") {
        copy_text(&mut attributes, "pronouns", identity.get("pronouns"));
        if let Some(Json::Array(aliases)) = identity.get("aliases") {
            let aliases: Vec<Json> = aliases
                .iter()
                .filter(|alias| alias.as_str().is_some_and(|text| !text::strip(text).is_empty()))
                .cloned()
                .collect();
            if !aliases.is_empty() {
                attributes.insert("aliases".into(), Json::Array(aliases));
            }
        }
    }
    if let Some(biography) = profile.get("biography") {
        for key in ["description", "personality", "appearance", "voice", "history"] {
            copy_text(&mut attributes, key, biography.get(key));
        }
    }
    // A version 1 card keeps its prose in one field.
    copy_text(&mut attributes, "description", profile.get("authored_profile"));
    attributes
}

/// The relationship notes of a card: `<relationship name>: <relationship>. <description>`.
fn relationship_notes(record_id: &str, name: &str, profile: &Json) -> Vec<PartyRecord> {
    let Some(Json::Array(relationships)) = profile.get("relationships") else { return Vec::new() };
    let mut notes = Vec::new();
    for (index, relationship) in relationships.iter().enumerate() {
        let part = |key: &str| {
            relationship.get(key).and_then(Json::as_str).map(text::strip).filter(|text| !text.is_empty())
        };
        let body: Vec<&str> = [part("relationship"), part("description")].into_iter().flatten().collect();
        if body.is_empty() {
            continue;
        }
        let text = match part("name") {
            Some(other) => format!("{name} and {other}: {}", body.join(". ")),
            None => format!("{name}: {}", body.join(". ")),
        };
        let note_id = match relationship.get("id").and_then(Json::as_str) {
            Some(id) => format!("{record_id}-relationship-{}", slug(id)),
            None => format!("{record_id}-relationship-{}", index + 1),
        };
        let payload = json!({
            "category": "relationship",
            "text": text.chars().take(2000).collect::<String>(),
            "visibility": "player_known",
            "known_by": ["player"],
            "subjects": [record_id],
            "origin": "accepted_initial_state",
        });
        notes.push(PartyRecord {
            record_id: note_id,
            kind: "fact",
            payload: payload.as_object().cloned().expect("an object"),
        });
    }
    notes
}

/// `party_records`: the entities and relationship notes the handoff seeds for saved members.
pub fn party_records(members: &Json) -> DomainResult<Vec<PartyRecord>> {
    let Json::Array(members) = members else { return Err(rejected("The saved party is malformed")) };
    let mut records = Vec::new();
    let mut ids = BTreeSet::new();
    for member in members {
        let text = |key: &str| member.get(key).and_then(Json::as_str);
        let (Some(role), Some(record_id), Some(name)) = (text("role"), text("record_id"), text("name"))
        else {
            return Err(rejected("The saved party is malformed"));
        };
        if !matches!(role, "player_character" | "companion") || !ids.insert(record_id.to_owned()) {
            return Err(rejected("The saved party is malformed"));
        }
        validate_authority_identity(record_id, "Party record identity", false)?;
        let mut attributes = JsonMap::new();
        let card = member.get("card").filter(|card| !card.is_null());
        if let Some(card) = card {
            let profile = &card["profile"];
            attributes = card_attributes(profile);
            attributes.insert(
                "source_card".into(),
                json!({"artifact_id": card["artifact_id"], "content_sha256": card["content_sha256"]}),
            );
        } else {
            copy_text(&mut attributes, "description", member.get("description"));
        }
        attributes.insert("carrying".into(), Json::Array(Vec::new()));
        let payload = json!({
            "entity_kind": role,
            "name": name,
            "attributes": attributes,
            "visibility": "player_known",
            "known_by": ["player"],
            "source_ref": record_id,
            "origin": "accepted_initial_state",
        });
        records.push(PartyRecord {
            record_id: record_id.to_owned(),
            kind: "entity",
            payload: payload.as_object().cloned().expect("an object"),
        });
        if let Some(card) = card {
            records.extend(relationship_notes(record_id, name, &card["profile"]));
        }
    }
    Ok(records)
}

/// The record identities a Campaign Plan seeds as Campaign State at the handoff: its
/// `initial_state` entity ids, and its fact ids (a fact without one is `initial-fact-<index>`,
/// as `seed_initial_state` names it).
pub fn plan_record_ids(plan: &JsonMap) -> (BTreeSet<String>, BTreeSet<String>) {
    let state = plan.get("initial_state");
    let list = |key: &str| {
        state.and_then(|state| state.get(key)).and_then(Json::as_array).cloned().unwrap_or_default()
    };
    let entities =
        list("entities").iter().filter_map(|entity| entity.get("id")?.as_str().map(str::to_owned)).collect();
    let facts = list("facts")
        .iter()
        .enumerate()
        .filter(|(_, fact)| fact.is_string() || fact.get("fact").is_some_and(Json::is_string))
        .map(|(index, fact)| match fact.get("id").and_then(Json::as_str) {
            Some(id) => id.to_owned(),
            None => format!("initial-fact-{index}"),
        })
        .collect();
    (entities, facts)
}

/// Refuse party records whose identity a record of the same kind from the accepted Plan already
/// uses, since both are seeded in one handoff. The Start avoids the Plan's ids, so this catches
/// only a Plan changed after the Start.
pub fn check_party_against_plan(records: &[PartyRecord], plan: &JsonMap) -> DomainResult<()> {
    let (entities, facts) = plan_record_ids(plan);
    for record in records {
        let taken = if record.kind == "entity" { &entities } else { &facts };
        if taken.contains(&record.record_id) {
            return Err(rejected(&format!(
                "The Campaign Plan's world already has a record called {}; choose the party again",
                record.record_id
            )));
        }
    }
    Ok(())
}

/// `saved_card`: the character card profile the Start saved for party member `record_id` in a
/// construction basis's `canonical_input`, or `None` (no such member, or a typed one). Which file and
/// picture the character came with stay out of the answer: only the player's screens show them. So do
/// the card's kept settings, which a campaign started by 0.4.2 also saved, and the
/// lorebook inside the card when the Start says which lorebooks the player chose, none included:
/// the campaign then has its own copy of what they chose. A campaign started before there was a
/// choice has the lorebook here and nowhere else.
pub fn saved_card(canonical_input: &JsonMap, record_id: &str) -> Option<Json> {
    canonical_input
        .get(PARTY_INPUT_KEY)?
        .as_array()?
        .iter()
        .find(|member| member.get("record_id").and_then(Json::as_str) == Some(record_id))?
        .get("card")
        .filter(|card| card.is_object())
        .map(|card| {
            let mut profile = without_kept_settings(&card["profile"]);
            if let Some(profile) = profile.as_object_mut() {
                profile.shift_remove("import_source");
                profile.shift_remove("assets");
                if canonical_input.contains_key(LOREBOOKS_INPUT_KEY) {
                    profile.shift_remove("lore");
                }
            }
            profile
        })
}

/// Keep the entries of the lorebook inside `reply`'s card that fit a reply of `maximum` bytes, in
/// their order, and say how many don't, so a large lorebook never leaves the character unreadable.
pub fn fit_card_lore(reply: &mut Json, maximum: i64) {
    let size = |value: &Json| canonical_json_bytes(value).len() as i64;
    if size(reply) <= maximum {
        return;
    }
    let Some(entries) = reply.pointer_mut("/card/lore/entries").and_then(Json::as_array_mut) else { return };
    let entries = std::mem::take(entries);
    let total = entries.len();
    let left_out = |count: usize| {
        Json::from(format!(
            "{count} of the {total} entries in this card's lorebook don't fit in this answer."
        ))
    };
    reply["lore_left_out"] = left_out(total);
    let mut room = maximum - size(reply);
    if room < 0 {
        // The lorebook's own description is what doesn't fit.
        if let Some(card) = reply["card"].as_object_mut() {
            card.shift_remove("lore");
        }
        return;
    }
    let fits = |entry: &Json| {
        let with_comma = size(entry) + 1;
        let fits = with_comma <= room;
        room -= if fits { with_comma } else { 0 };
        fits
    };
    let kept: Vec<Json> = entries.into_iter().filter(fits).collect();
    reply["lore_left_out"] = left_out(total - kept.len());
    reply["card"]["lore"]["entries"] = Json::Array(kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_with_world() -> JsonMap {
        json!({"initial_state": {
            "entities": [{"id": "pc-mara"}, {"id": "harbour"}],
            "facts": ["The light went out.", {"id": "companion-steve-relationship-carmine", "fact": "Old news."}],
        }})
        .as_object()
        .cloned()
        .unwrap()
    }

    #[test]
    fn a_plans_record_ids_are_its_entities_and_facts() {
        let (entities, facts) = plan_record_ids(&plan_with_world());
        assert_eq!(entities, ["harbour".to_owned(), "pc-mara".to_owned()].into());
        assert_eq!(
            facts,
            ["companion-steve-relationship-carmine".to_owned(), "initial-fact-0".to_owned()].into()
        );
    }

    /// The Start reserves the Plan's ids, so a party member named like a Plan entity gets another.
    #[test]
    fn the_start_avoids_a_plans_ids() {
        let (entities, facts) = plan_record_ids(&plan_with_world());
        let reserved: BTreeSet<String> = entities.union(&facts).cloned().collect();
        let members = resolve_party(
            Path::new("unused"),
            &PlayerChoice::Typed { name: "Mara".into(), description: String::new() },
            &[],
            DEFAULT_MAX_COMPANIONS,
            &reserved,
        )
        .unwrap();
        assert_eq!(members[0]["record_id"], json!("pc-mara-2"));
    }

    /// A Plan changed after the Start is refused at the handoff when an id clashes, for entities
    /// and for notes, and accepted when nothing does.
    #[test]
    fn the_handoff_refuses_a_clash_with_the_plans_world() {
        let entity = PartyRecord { record_id: "pc-mara".into(), kind: "entity", payload: JsonMap::new() };
        let error = check_party_against_plan(&[entity], &plan_with_world()).unwrap_err();
        assert!(error.message().contains("already has a record called pc-mara"), "{}", error.message());
        let note = PartyRecord {
            record_id: "companion-steve-relationship-carmine".into(),
            kind: "fact",
            payload: JsonMap::new(),
        };
        assert!(check_party_against_plan(&[note], &plan_with_world()).is_err());
        let fine = PartyRecord { record_id: "harbour".into(), kind: "fact", payload: JsonMap::new() };
        assert!(check_party_against_plan(&[fine], &plan_with_world()).is_ok(), "kinds are separate");
    }

    #[test]
    fn slugs_are_ascii_and_bounded() {
        assert_eq!(slug("Ada  Lovelace!"), "ada-lovelace");
        assert_eq!(slug("Ærwyn"), "rwyn");
        assert_eq!(slug("火"), "character");
        assert!(slug(&"x".repeat(100)).len() <= MAX_SLUG_CHARS);
    }

    #[test]
    fn a_typed_player_character_becomes_one_record() {
        let members = resolve_party(
            Path::new("unused"),
            &PlayerChoice::Typed { name: " Mara ".into(), description: "A tired courier.".into() },
            &[],
            DEFAULT_MAX_COMPANIONS,
            &BTreeSet::new(),
        )
        .unwrap();
        let records = party_records(&Json::Array(members)).unwrap();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!((record.record_id.as_str(), record.kind), ("pc-mara", "entity"));
        assert_eq!(
            Json::Object(record.payload.clone()),
            json!({
                "entity_kind": "player_character",
                "name": "Mara",
                "attributes": {"description": "A tired courier.", "carrying": []},
                "visibility": "player_known",
                "known_by": ["player"],
                "source_ref": "pc-mara",
                "origin": "accepted_initial_state",
            })
        );
    }

    #[test]
    fn a_card_keeps_its_story_fields_and_relationships() {
        let members = json!([{
            "role": "companion",
            "record_id": "companion-steve",
            "name": "Steve",
            "card": {
                "artifact_id": "character-profile-aaa",
                "content_sha256": "bbb",
                "profile": {
                    "format_id": "sylvia-gm-character-profile",
                    "format_version": 2,
                    "name": "Steve",
                    "summary": "A grumpy smith.",
                    "identity": {"pronouns": "he/him", "aliases": ["", "Old Steve"]},
                    "biography": {"personality": "Blunt", "history": " "},
                    "relationships": [{"id": "carmine", "name": "Carmine", "relationship": "Rival"}],
                    "dialogue_examples": [{"id": "a", "text": "Hm."}],
                },
            },
        }]);
        let records = party_records(&members).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(
            Json::Object(records[0].payload["attributes"].as_object().unwrap().clone()),
            json!({
                "summary": "A grumpy smith.",
                "pronouns": "he/him",
                "aliases": ["Old Steve"],
                "personality": "Blunt",
                "source_card": {"artifact_id": "character-profile-aaa", "content_sha256": "bbb"},
                "carrying": [],
            })
        );
        assert_eq!(records[1].record_id, "companion-steve-relationship-carmine");
        assert_eq!(records[1].kind, "fact");
        assert_eq!(records[1].payload["text"], json!("Steve and Carmine: Rival"));
        assert_eq!(records[1].payload["subjects"], json!(["companion-steve"]));
    }

    #[test]
    fn an_imported_cards_placeholder_summary_is_left_out() {
        let profile = json!({"name": "Vela", "summary": IMPORTED_SUMMARY, "biography": {"description": "  A traveller.\n"}});
        assert_eq!(Json::Object(card_attributes(&profile)), json!({"description": "A traveller."}));
    }

    #[test]
    fn too_many_companions_or_a_repeated_card_is_refused() {
        let typed = PlayerChoice::Typed { name: "Mara".into(), description: String::new() };
        let six: Vec<String> = (0..6).map(|n| format!("character-profile-{n}")).collect();
        assert!(resolve_party(Path::new("unused"), &typed, &six, 5, &BTreeSet::new()).is_err());
        let card = PlayerChoice::Card("character-profile-x".into());
        let error =
            resolve_party(Path::new("unused"), &card, &["character-profile-x".into()], 5, &BTreeSet::new())
                .unwrap_err();
        assert_eq!(error.message(), "A character card can join the party only once");
    }

    #[test]
    fn a_saved_card_is_found_by_its_member() {
        let input = json!({"no_ruleset_party": [
            {"role": "player_character", "record_id": "pc-mara", "name": "Mara", "card": null},
            {"role": "companion", "record_id": "companion-vela", "name": "Vela",
             "card": {"artifact_id": "a", "content_sha256": "b", "profile": {"name": "Vela"}}},
        ]});
        let input = input.as_object().unwrap();
        assert_eq!(saved_card(input, "companion-vela"), Some(json!({"name": "Vela"})));
        assert_eq!(saved_card(input, "pc-mara"), None);
        assert_eq!(saved_card(input, "nobody"), None);
        assert_eq!(saved_card(&JsonMap::new(), "companion-vela"), None);
    }

    /// A campaign started before there was a choice has the card's lorebook here and nowhere else.
    #[test]
    fn a_saved_cards_lorebook_is_left_out_once_the_start_has_a_choice() {
        let profile = json!({"name": "Vela", "lore": {"entries": [{"id": "bell", "content": "It rings."}]}});
        let member = json!({"record_id": "companion-vela", "card": {"profile": profile}});
        let mut input = JsonMap::from_iter([(PARTY_INPUT_KEY.to_owned(), json!([member]))]);
        assert_eq!(saved_card(&input, "companion-vela"), Some(profile));
        for chosen in [json!([]), json!([{"character_id": "vela", "content_sha256": "b"}])] {
            input.insert(LOREBOOKS_INPUT_KEY.into(), chosen);
            assert_eq!(saved_card(&input, "companion-vela"), Some(json!({"name": "Vela"})));
        }
    }

    #[test]
    fn a_large_lorebook_leaves_the_character_readable() {
        let entry =
            |id: usize, size: usize| json!({"id": format!("entry-{id}"), "content": "é".repeat(size)});
        let reply =
            |lore: Json| json!({"record_id": "companion-vela", "card": {"name": "Vela", "lore": lore}});
        let ids = |reply: &Json| -> Vec<Json> {
            let entries = reply["card"]["lore"]["entries"].as_array().unwrap();
            entries.iter().map(|entry| entry["id"].clone()).collect()
        };
        let size = |reply: &Json| canonical_json_bytes(reply).len() as i64;

        let whole = reply(json!({"entries": [entry(0, 100), entry(1, 100)]}));
        let mut same = whole.clone();
        fit_card_lore(&mut same, size(&whole));
        assert_eq!(same, whole);

        let mut most = reply(json!({"entries": [entry(0, 100), entry(1, 9_000), entry(2, 100)]}));
        fit_card_lore(&mut most, 2_000);
        assert_eq!(ids(&most), ["entry-0", "entry-2"]);
        assert_eq!(
            most["lore_left_out"],
            "1 of the 3 entries in this card's lorebook don't fit in this answer."
        );
        assert!(size(&most) <= 2_000);

        // With no room for the lorebook's own description, none of it is there.
        let mut none = reply(json!({"description": "x".repeat(5_000), "entries": [entry(0, 10)]}));
        fit_card_lore(&mut none, 2_000);
        assert_eq!(none["card"], json!({"name": "Vela"}));
        assert_eq!(
            none["lore_left_out"],
            "1 of the 1 entries in this card's lorebook don't fit in this answer."
        );
    }

    #[test]
    fn a_malformed_saved_party_is_refused() {
        assert!(party_records(&json!({})).is_err());
        assert!(party_records(&json!([{"role": "villain", "record_id": "x", "name": "X"}])).is_err());
        let twice = json!([
            {"role": "companion", "record_id": "c", "name": "A", "card": null},
            {"role": "companion", "record_id": "c", "name": "B", "card": null},
        ]);
        assert!(party_records(&twice).is_err());
    }
}
