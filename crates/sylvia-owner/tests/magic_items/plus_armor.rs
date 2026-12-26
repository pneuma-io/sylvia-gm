//! Armor and a Shield with a plus, by name: the plus counts from the name, and it stays when
//! the item is taken off and put on again, by the panel's buttons or by the Game Master.

use super::magic_items_plus_weapon::numbered;
use super::*;

const AWKWARD: &str = "St. Orla\u{2019}s \"L\u{f6}we\": shield (old)";

fn bram() -> (J, J) {
    ready_member("last-cart-through", 0, "bram", None)
}

/// Bram with a flail in one hand, so a Shield fits in the other.
fn one_handed() -> (J, J) {
    let (who, mut state) = bram();
    state["weapon_sets"]["melee"] = json!({"main_hand": "flail", "off_hand": null});
    (who, state)
}

/// The same, saved with a Shield on that the Game Master gave a plus, as 0.4.2 saves it.
fn with_shield_on(name: &str) -> (J, J) {
    let (who, mut state) = one_handed();
    state["inventory"].as_array_mut().unwrap().push(json!(name));
    state["worn_shield"] = json!({"inventory_item": name, "armor_type": "shield", "magic_bonus": 1});
    state["weapon_sets"]["melee"]["off_hand"] = json!(name);
    state["armor_class"] = json!(20);
    (who, state)
}

fn saved(path: &str, equals: J) -> J {
    json!({"subject": "state", "path": [ENTITIES, "bram", path], "equals": equals})
}

fn count(name: &str, many: u64) -> J {
    json!({"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", name], "equals": many})
}

fn shield(name: &str, plus: i64) -> J {
    saved("worn_shield", json!({"inventory_item": name, "armor_type": "shield", "magic_bonus": plus}))
}

fn button(action: &str, mut expect: Vec<J>) -> J {
    expect.push(json!({"subject": "receipt", "path": ["status"], "equals": "committed"}));
    json!({"kind": "player_action", "confirm": true,
           "source": {"kind": "panel", "surface_id": "dnd-inventory", "action_id": action},
           "selection": {"actor": "bram"}, "expect": expect})
}

fn named(name: &str) -> J {
    json!({"subject": "receipt", "path": ["result", "context", "_shield_magic"], "equals": name})
}

fn wears(slot: &str, items: J) -> J {
    tool("change_srd_equipment", json!({"actor": "bram", "slot": slot, "item": items}))
}

fn a_shield(name: &str, plus: i64) -> J {
    json!([{"inventory_item": name, "armor_type": "shield", "magic_bonus": plus}])
}

fn changes(fields: J) -> J {
    save_packs(0, &[("bram", fields)])
}

fn gets(names: &[&str]) -> J {
    let received: Vec<J> = names.iter().map(|name| item(name, 1)).collect();
    changes(json!({"received": received}))
}

fn plays(id: &str, cast: (J, J), steps: Vec<J>) {
    play_packs(id, "Armor and a Shield keep their plus.", vec![cast], json!([]), numbered(steps));
}

/// Handed over as "+1 shield" and put on with the panel's button: 17 + 2 + 1. Off and on again, it's the same.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_shield_buttons_keep_the_plus() {
    for (id, name) in [("magic-shield", "+1 shield"), ("magic-shield-last", "Shield +1")] {
        plays(
            id,
            one_handed(),
            vec![
                pack_turn("I take the shield.", vec![gets(&[name])], vec![count("+1 Shield", 1)]),
                button(
                    "wear-shield",
                    vec![shield("+1 Shield", 1), saved("armor_class", json!(20)), named("+1 Shield")],
                ),
                button(
                    "remove-shield",
                    vec![saved("worn_shield", J::Null), saved("armor_class", json!(17)), named("+1 Shield")],
                ),
                button("wear-shield", vec![shield("+1 Shield", 1), saved("armor_class", json!(20))]),
            ],
        );
    }
}

/// Carried as "shield" and put on by the Game Master with a plus: the pack then names it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plain_shield_worn_with_a_plus_is_named_for_it() {
    plays(
        "magic-shield-by-hand",
        one_handed(),
        vec![
            pack_turn(
                "I take both.",
                vec![changes(json!({"received": [item("shield", 2)]}))],
                vec![count("shield", 2)],
            ),
            step(
                "I strap the bright one on.",
                vec![wears("shield", a_shield("shield", 1))],
                J::Array(vec![shield("+1 Shield", 1), count("shield", 1), count("+1 Shield", 1)]),
            ),
            button("remove-shield", vec![saved("worn_shield", J::Null)]),
            button("wear-shield", vec![shield("+1 Shield", 1), saved("armor_class", json!(20))]),
        ],
    );
}

/// A 0.4.2 campaign saved with it on: taken off, it keeps its plus.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_shield_saved_with_its_plus_keeps_it_when_taken_off() {
    plays(
        "magic-shield-saved",
        with_shield_on("shield"),
        vec![
            button(
                "remove-shield",
                vec![saved("armor_class", json!(17)), count("shield", 0), count("+1 Shield", 1)],
            ),
            button("wear-shield", vec![shield("+1 Shield", 1), saved("armor_class", json!(20))]),
        ],
    );
}

/// A Shield with a name of its own keeps the name, whatever is in it. The button puts it on again as it was, and
/// so does the Game Master.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_shield_with_any_name_keeps_it() {
    let (who, state) = with_shield_on(AWKWARD);
    let pack = state["inventory"].clone();
    plays(
        "magic-shield-any-name",
        (who, state),
        vec![
            button(
                "remove-shield",
                vec![
                    saved("worn_shield", J::Null),
                    saved("inventory", pack.clone()),
                    saved("armor_class", json!(17)),
                ],
            ),
            button(
                "wear-shield",
                vec![
                    shield(AWKWARD, 1),
                    saved("inventory", pack.clone()),
                    saved("armor_class", json!(20)),
                    named("+1 Shield"),
                ],
            ),
            button("remove-shield", vec![]),
            step(
                "I take it up again.",
                vec![wears("shield", a_shield(AWKWARD, 1))],
                J::Array(vec![shield(AWKWARD, 1), saved("inventory", pack), saved("armor_class", json!(20))]),
            ),
        ],
    );
}

/// The last Shield taken off goes back on before a plain one, and after a better one. Once it's sold, the button
/// puts on the plain one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_button_puts_back_a_shield_with_its_own_name() {
    let own = "Sentinel Shield";
    plays(
        "magic-shield-own-name",
        one_handed(),
        vec![
            pack_turn("I take both.", vec![gets(&[own, "shield"])], vec![count(own, 1)]),
            step(
                "I strap the Sentinel Shield on.",
                vec![wears("shield", a_shield(own, 1))],
                J::Array(vec![shield(own, 1), saved("armor_class", json!(20))]),
            ),
            button("remove-shield", vec![saved("armor_class", json!(17))]),
            button("wear-shield", vec![shield(own, 1), saved("armor_class", json!(20))]),
            button("remove-shield", vec![]),
            pack_turn("I find a better one.", vec![gets(&["+2 shield"])], vec![count("+2 Shield", 1)]),
            button("wear-shield", vec![shield("+2 Shield", 2), saved("armor_class", json!(21))]),
            button("remove-shield", vec![]),
            pack_turn(
                "I sell the two good ones.",
                vec![changes(json!({"gave": [item(own, 1), item("+2 Shield", 1)]}))],
                vec![],
            ),
            button("wear-shield", vec![shield("shield", 0), saved("armor_class", json!(19))]),
        ],
    );
}

/// Of a plain, a +1 and a +2 Shield the button puts on the +2 one; asked for the plain one, the Game Master
/// puts on the plain one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_button_takes_the_best_shield() {
    plays(
        "magic-shield-best",
        one_handed(),
        vec![
            pack_turn("I take them all.", vec![gets(&["shield", "+1 shield", "+2 shield"])], vec![]),
            button("wear-shield", vec![shield("+2 Shield", 2), saved("armor_class", json!(21))]),
            button("remove-shield", vec![]),
            step(
                "The plain one will do.",
                vec![wears("shield", a_shield("shield", 0))],
                J::Array(vec![shield("shield", 0), saved("armor_class", json!(19))]),
            ),
        ],
    );
}

/// Armor by name: the plus in the name counts, whatever plus the Game Master sends. 16 + 2, and his style's 1.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn armor_counts_the_plus_in_its_name() {
    plays(
        "magic-armor",
        one_handed(),
        vec![
            pack_turn("I take the mail.", vec![gets(&["Chain Mail +2"])], vec![count("+2 Chain Mail", 1)]),
            step(
                "I change into it.",
                vec![
                    wears("armor", json!([])),
                    wears(
                        "armor",
                        json!([{"inventory_item": "+2 chain-mail", "armor_type": "chain_mail", "magic_bonus": 0}]),
                    ),
                ],
                J::Array(vec![
                    saved(
                        "worn_armor",
                        json!({"inventory_item": "+2 Chain Mail", "armor_type": "chain_mail", "magic_bonus": 2}),
                    ),
                    saved("armor_class", json!(19)),
                    count("chain_mail", 1),
                ]),
            ),
        ],
    );
}

/// Counted and handed over in any spelling; every other name with a plus in it stays as it's written.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_magic_shield_changes_hands_in_any_spelling() {
    let others = ["+4 shield", "+1 shield of the moon", "Shield polish +1", "+1 mail"];
    let mut kept: Vec<J> = others.iter().map(|name| count(name, 1)).collect();
    kept.push(count("+1 Shield", 1));
    let mut found = others.to_vec();
    found.push("+1 SHIELD");
    plays(
        "magic-shield-trade",
        one_handed(),
        vec![
            pack_turn("What did we find?", vec![gets(&found)], kept),
            pack_turn(
                "There are two, in fact.",
                vec![changes(json!({"inventory_quantities": [item("shield +1", 2)]}))],
                vec![count("+1 Shield", 2)],
            ),
            pack_turn(
                "I hand one over.",
                vec![changes(json!({"gave": [item("Shield, +1", 1)]}))],
                vec![count("+1 Shield", 1)],
            ),
        ],
    );
}
