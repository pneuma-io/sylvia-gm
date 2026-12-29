//! SRD Lite's controls as data. The five attack buttons of the Combat map against what the
//! character holds: a button the weapon can't be used with says why before it is pressed. And its cast
//! buttons against the spells they offer: each asks for what its spell must be told.

use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use sylvia_app::package_mechanic::materialize_player_action_checker;
use sylvia_app::package_mechanic::{ControlNames, PlayerActionChecker, Seen};
use sylvia_domain::package_library::ToolDeclaration;

const PACKAGE: &str = "sylvia.srd-lite.bg3";
const ATTACK: &str = "resolve_combat_attack";

fn shipped(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite").join(path)).unwrap()
}

/// The Combat map's attack buttons: each label with the inputs its record fixes.
fn buttons(record: &Json) -> Vec<(String, Map<String, Json>)> {
    let actions = record["ui_surfaces"].as_array().unwrap().iter().flat_map(|surface| {
        surface["actions"].as_array().into_iter().flatten().filter(|action| action["intent"] == ATTACK)
    });
    actions
        .map(|action| {
            (action["label"].as_str().unwrap().to_owned(), action["params"].as_object().unwrap().clone())
        })
        .collect()
}

struct Table {
    checker: PlayerActionChecker,
    buttons: Vec<(String, Map<String, Json>)>,
}

impl Table {
    fn new() -> Self {
        let record: Json = serde_json::from_slice(&shipped("package-record.json")).unwrap();
        let tool = record["tools"].as_array().unwrap().iter().find(|tool| tool["name"] == ATTACK).unwrap();
        let declaration = ToolDeclaration {
            name: ATTACK.into(),
            capability: tool["capability"].as_str().unwrap().into(),
            input_schema: tool["input_schema"].as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: vec!["open".into()],
            writers: vec!["dm".into()],
        };
        let runtime = shipped("runtime/ruleset.yaml");
        let checker = materialize_player_action_checker(PACKAGE, &declaration, &runtime).unwrap();
        Self { checker, buttons: buttons(&record) }
    }

    /// Each button's reason for a character of `class` with `state` on top of an open turn, `null`
    /// where it can be pressed. The target is still to pick.
    fn reasons(&self, class: &str, state: Json) -> Json {
        let mut entity = json!({
            "max_hp": 10, "hp": 10, "conditions": [], "action": 1, "bonus_action": 1, "attack": 1,
            "movement_remaining": 30, "worn_armor": null, "worn_shield": null});
        entity.as_object_mut().unwrap().extend(state.as_object().unwrap().clone());
        let combat = json!({
            "phase": "turn_active", "turn_active": true, "active_actor": "ann", "turns_running": true,
            "active_actor_kind": "character", "active_actor_can_act": true, "encounter_active": true});
        let seen = Seen {
            state: json!({(format!("{PACKAGE}.combat")): combat, (format!("{PACKAGE}.state")): {},
                          (format!("{PACKAGE}.entities")): {"ann": entity}})
            .as_object()
            .unwrap()
            .clone(),
            participants: json!({"ann": {
                "participant_id": "ann", "kind": "player_character", "validation_status": "validated",
                "data": {"name": "Ann", "level": 1, "classes": [{"id": class, "level": 1}]}}})
            .as_object()
            .unwrap()
            .clone(),
        };
        let still_open = ["target", "attack_distance", "actor_can_see_target", "target_can_see_actor"];
        let open: BTreeSet<String> = still_open.map(str::to_owned).into();
        let reason = |(label, fixed): &(String, Map<String, Json>)| {
            let mut inputs = fixed.clone();
            inputs.insert("actor".into(), json!("ann"));
            (label.clone(), json!(self.checker.decide(&inputs, &seen, &open).reason))
        };
        Json::Object(self.buttons.iter().map(reason).collect())
    }
}

fn holding(main: &str, off: Option<&str>, more: Json) -> Json {
    let mut state = json!({
        "inventory": [main], "inventory_quantities": {(main): 1},
        "weapon_sets": {"format": 1, "active_set": "melee", "melee": {"main_hand": main, "off_hand": off},
                        "ranged": {"main_hand": null, "off_hand": null}}});
    state.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    state
}

const NOT_MELEE: &str = "The weapon in your hand isn't a melee weapon.";
const NOT_RANGED: &str = "The weapon in your hand isn't a ranged weapon.";
const NOT_THROWN: &str = "The weapon in your hand can't be thrown.";
const STRENGTH: &str = "The weapon in your hand attacks with Strength.";

#[test]
fn an_attack_button_fits_the_weapon_in_hand() {
    let table = Table::new();
    let cases = [
        (
            "a bow with arrows",
            "ranger",
            holding("shortbow", Some("shortbow"), json!({"ammunition": {"arrow": 2}})),
            json!({"Melee (Str)": NOT_MELEE, "Melee (Dex)": NOT_MELEE, "Ranged": null,
                "Throw (Str)": NOT_THROWN, "Throw (Dex)": NOT_THROWN}),
        ),
        (
            "a bow with no arrows",
            "ranger",
            holding("shortbow", Some("shortbow"), json!({"ammunition": {"arrow": 0}})),
            json!({"Melee (Str)": NOT_MELEE, "Melee (Dex)": NOT_MELEE,
                "Ranged": "No ammunition left for the weapon in your hand.",
                "Throw (Str)": NOT_THROWN, "Throw (Dex)": NOT_THROWN}),
        ),
        (
            "a spear",
            "barbarian",
            holding("spear", None, json!({})),
            json!({"Melee (Str)": null, "Melee (Dex)": STRENGTH, "Ranged": NOT_RANGED,
                "Throw (Str)": null, "Throw (Dex)": STRENGTH}),
        ),
        (
            "a dagger",
            "rogue",
            holding("dagger", None, json!({})),
            json!({"Melee (Str)": null, "Melee (Dex)": null, "Ranged": NOT_RANGED,
                "Throw (Str)": null, "Throw (Dex)": null}),
        ),
        (
            "a quarterstaff, for a wizard",
            "wizard",
            holding("quarterstaff", None, json!({})),
            json!({"Melee (Str)": null, "Melee (Dex)": STRENGTH, "Ranged": NOT_RANGED,
                "Throw (Str)": NOT_THROWN, "Throw (Dex)": NOT_THROWN}),
        ),
        (
            "a quarterstaff, for a monk",
            "monk",
            holding("quarterstaff", None, json!({})),
            json!({"Melee (Str)": null, "Melee (Dex)": null, "Ranged": NOT_RANGED,
                "Throw (Str)": NOT_THROWN, "Throw (Dex)": NOT_THROWN}),
        ),
        (
            "a quarterstaff, for a monk in armor",
            "monk",
            holding("quarterstaff", None, json!({"worn_armor": {"armor_type": "light"}})),
            json!({"Melee (Str)": null, "Melee (Dex)": STRENGTH, "Ranged": NOT_RANGED,
                "Throw (Str)": NOT_THROWN, "Throw (Dex)": NOT_THROWN}),
        ),
    ];
    for (held, class, state, expected) in cases {
        assert_eq!(table.reasons(class, state), expected, "{held}");
    }
    let empty = json!({"inventory": [], "weapon_sets": {"format": 1, "active_set": "melee",
        "melee": {"main_hand": null, "off_hand": null}, "ranged": {"main_hand": null, "off_hand": null}}});
    let reasons = table.reasons("fighter", empty);
    for (label, reason) in reasons.as_object().unwrap() {
        assert_eq!(reason, "There is no weapon in your main hand.", "{label}");
    }
}

/// Whatever weapon a fighter holds, with something to shoot, one of the buttons uses it.
#[test]
fn every_weapon_leaves_at_least_one_attack_button() {
    let table = Table::new();
    let record: Json = serde_json::from_slice(&shipped("package-record.json")).unwrap();
    let tool = record["tools"].as_array().unwrap().iter().find(|tool| tool["name"] == ATTACK).unwrap();
    let weapons = tool["input_schema"]["properties"]["weapon"]["enum"].as_array().unwrap();
    assert!(weapons.len() > 30);
    for weapon in weapons {
        let weapon = weapon.as_str().unwrap();
        let ammunition = json!({"arrow": 1, "bolt": 1, "bullet": 1, "sling_bullet": 1, "needle": 1});
        let state = holding(weapon, None, json!({"ammunition": ammunition, "resources": {"darts": 1}}));
        let reasons = table.reasons("fighter", state);
        assert!(reasons.as_object().unwrap().values().any(Json::is_null), "{weapon}: {reasons:#}");
    }
}

/// What the player can pick for `spell`, by the input of the cast button `action` it fills.
fn asked(checker: &PlayerActionChecker, action: &Json, spell: &str) -> BTreeMap<String, Vec<String>> {
    let offered = |choice: &Json| {
        assert_eq!(choice["per"], "spell");
        let mut names = ControlNames::from([("spell", json!(spell))]);
        let values = checker.evaluate(choice["from"].as_str().unwrap(), &names).unwrap();
        let mut offered = Vec::new();
        for value in values.as_array().unwrap() {
            names.insert("value", value);
            // A value whose `where` can't be worked out would stay on the list.
            let belongs = choice["where"]
                .as_str()
                .map_or(Some(json!(true)), |belongs| checker.evaluate(belongs, &names));
            if belongs.unwrap_or_else(|| panic!("{spell}: {value} can't be worked out")) == json!(true) {
                let label = checker.evaluate(choice["label"].as_str().unwrap(), &names);
                assert!(label.is_some_and(|label| label.is_string()), "{spell}: {value} has no name");
                offered.push(value.as_str().unwrap().to_owned());
            }
        }
        offered
    };
    let choices = action["choices"].as_object().into_iter().flatten();
    choices
        .map(|(input, choice)| (input.clone(), offered(choice)))
        .filter(|(_, offered)| !offered.is_empty())
        .collect()
}

/// Every spell the Combat map offers is cast by a button that asks for what the spell's own definition leaves
/// to the caster, with exactly the values it allows, and asks nothing of a spell that leaves nothing open.
#[test]
fn a_cast_button_asks_for_what_its_spell_leaves_open() {
    let table = Table::new();
    let definitions =
        |name: &str| table.checker.evaluate(&format!("definitions.{name}"), &ControlNames::from([]));
    let (spells, aims) = (definitions("spells").unwrap(), definitions("srd_map_cast_choices").unwrap());
    let recipients = definitions("srd_lite_recipient_contracts").unwrap();
    let mut offered: BTreeSet<&str> = aims.as_object().unwrap().keys().map(String::as_str).collect();
    for group in ["r6", "r7", "r8", "r9"] {
        offered.extend(
            recipients[group]["spells"].as_array().unwrap().iter().map(|spell| spell.as_str().unwrap()),
        );
    }
    let record: Json = serde_json::from_slice(&shipped("package-record.json")).unwrap();
    let surfaces = record["ui_surfaces"].as_array().unwrap();
    let actions: Vec<&Json> =
        surfaces.iter().flat_map(|surface| surface["actions"].as_array().into_iter().flatten()).collect();

    let mut asking = Vec::new();
    for spell in offered.into_iter().filter(|spell| spells.get(*spell).is_some()) {
        let action = aims[spell]["action"].as_str().unwrap_or("cast-spell");
        let action = actions.iter().find(|item| item["id"] == action).unwrap();
        let asked = asked(&table.checker, action, spell);
        let definition = &spells[spell];
        let allowed = |prefix: &str| -> Vec<String> {
            let fields =
                definition.as_object().unwrap().iter().filter(|(_, allowed)| **allowed == json!(true));
            fields.filter_map(|(name, _)| Some(name.strip_prefix(prefix)?.to_owned())).collect()
        };
        let mut open = BTreeMap::new();
        if definition["damage_type_mode"] == "selected" {
            open.insert("selected_damage_type", allowed("allows_"));
        }
        if definition["condition_removal_mode"] == "selected_one" {
            open.insert("selected_restoration_condition", allowed("ends_"));
        }
        match definition["selection"].as_str() {
            None | Some("none") => {}
            Some("damage_type") => {
                open.insert("selected_damage_type", allowed("resists_"));
            }
            Some("skill") => {
                let skills = definitions("srd_advancement_skill_names").unwrap();
                open.insert("selected_skill", skills.as_object().unwrap().keys().cloned().collect());
            }
            Some(other) => panic!("{spell} leaves its {other} to the caster, and no button asks for it"),
        }
        for (input, mut values) in open {
            let mut found = asked.get(input).cloned().unwrap_or_default();
            values.sort();
            found.sort();
            assert_eq!(found, values, "{spell}: {input}");
        }
        if !asked.is_empty() {
            asking.push(spell);
        }
    }
    let expected =
        ["chromatic_orb", "guidance", "hex", "lesser_restoration", "protection_from_energy", "true_strike"];
    assert_eq!(asking, expected);
}
