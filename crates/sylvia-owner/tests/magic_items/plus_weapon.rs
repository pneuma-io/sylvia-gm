//! A +1, +2 or +3 weapon counts from the moment it's handed over, however its name
//! is written, on every way of attacking, once, and in a campaign saved before the rules knew it.

use super::*;

fn bram() -> (J, J) {
    ready_member("last-cart-through", 0, "bram", None)
}

fn holds_name(who: &str, name: &str, weapon: &str, copy: i64) -> J {
    let plus = &name[1..2];
    json!({"subject": "state", "path": [ENTITIES, who, "magic_items"], "equals": [
        {"item": format!("weapon_plus_{plus}"), "name": name, "weapon": weapon, "copy": copy,
         "counted": format!("+{plus} to attack and damage rolls")}]})
}

fn no_magic(who: &str) -> J {
    json!({"subject": "state", "path": [ENTITIES, who, "magic_items"], "equals": []})
}

fn count(who: &str, name: &str, many: u64) -> J {
    json!({"subject": "state", "path": [ENTITIES, who, "inventory_quantities", name], "equals": many})
}

fn received(who: &str, name: &str, many: u64) -> J {
    save_packs(0, &[(who, json!({"received": [item(name, many)]}))])
}

fn award(who: &str, name: &str, expect: Vec<J>) -> J {
    pack_turn("I take what they offer me.", vec![received(who, name, 1)], expect)
}

fn ready(who: &str, set: &str, main: &str, off: &str) -> J {
    tool(
        "prepare_srd_weapon_set",
        json!({"actor_state": who, "loadout": [{"set_name": set, "main_hand": main, "off_hand": off}]}),
    )
}

fn readies(who: &str, set: &str, main: &str, off: &str) -> J {
    step("I ready it.", vec![ready(who, set, main, off)], json!([committed(0)]))
}

fn faces_the_wolf(who: &str, wolf_x: f64) -> Vec<J> {
    vec![
        sturdy_wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": who, "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first",
                   "combat_scenes": [field(vec![body(who, [0.0, 0.0, 0.0], "humanoid"),
                                                body("wolf-1", [wolf_x, 0.0, 0.0], "beast")])]}),
        ),
    ]
}

/// The Game Master's call for a weapon attack; `extra` adds to or replaces its inputs.
fn swings(who: &str, weapon: &str, extra: J) -> J {
    let mut arguments = json!({
        "actor": who, "target": "wolf-1", "weapon": weapon, "attack_sequence": "primary",
        "use_graze_on_miss": false, "attack_mode": "melee", "attack_ability": "strength", "mounted": false,
        "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
        "target_is_charmer": false, "fear_source_in_sight": false});
    arguments.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    tool("resolve_combat_attack", arguments)
}

/// Bram's fight in one turn: `replies` follow the start, against a wolf 5 ft away with 40 Hit Points.
fn fight(message: &str, mut replies: Vec<J>, expect: J) -> J {
    let mut all = faces_the_wolf("bram", 5.0);
    all.append(&mut replies);
    step(message, all, expect)
}

/// The steps with each pack change sent at the campaign's revision by then: every call and button that goes
/// through moves it by one, and a refused call doesn't. A fight's start and a turn's end also begin the next turn.
pub(super) fn numbered(mut steps: Vec<J>) -> Vec<J> {
    let mut revision = 0;
    for step in &mut steps {
        if step["kind"] == "player_action" {
            revision += 1;
            continue;
        }
        let expect = step["expect"].clone();
        let is_refused = |index: usize| {
            expect.as_array().unwrap().iter().any(|check| check["path"] == json!([index, "result", "reason"]))
        };
        let calls =
            step["replies"].as_array_mut().unwrap().iter_mut().filter(|reply| reply["tool"].is_string());
        for (index, call) in calls.enumerate() {
            if let Some(updates) = call["arguments"].get_mut("character_updates") {
                for update in updates.as_array_mut().unwrap() {
                    update["expected_revision"] = json!(revision);
                }
            }
            let begins_a_turn =
                call["tool"] == "start_combat_encounter_entities" || call["tool"] == "end_combat_turn";
            revision += if is_refused(index) { 0 } else { 1 + u64::from(begins_a_turn) };
        }
    }
    steps
}

fn plays(id: &str, cast: (J, J), rolls: Vec<J>, steps: Vec<J>) {
    play_packs(id, "A magic weapon counts by itself.", vec![cast], J::Array(rolls), numbered(steps));
}

fn starts(mut rolls: Vec<J>) -> Vec<J> {
    let mut all = vec![d20(15), d20(5)];
    all.append(&mut rolls);
    all
}

fn d8(value: i64) -> J {
    json!({"sides": 8, "value": value})
}

fn refused(index: usize, reason: &str) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "reason"], "equals": reason})
}

fn equation(index: usize, roll: i64, modifier: i64) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", "equation"],
           "equals": {"die_sides": 20, "roll": roll, "modifier": modifier, "total": roll + modifier}})
}

/// Awarded, readied and swung by the Game Master's call. A roll of 6 misses AC 12 with a plain
/// longsword (+5) and hits with a +1 one; the hit deals 5 + 3 + 1.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plus_one_longsword_counts_in_either_spelling() {
    for (id, name) in [
        ("magic-plus-first", "+1 longsword"),
        ("magic-plus-last", "Longsword +1"),
        ("magic-capitals", "+1 LONGSWORD"),
        ("magic-two-words", "+1 Long Sword"),
    ] {
        plays(
            id,
            bram(),
            starts(vec![d20(6), d8(5)]),
            vec![
                award(
                    "bram",
                    name,
                    vec![holds_name("bram", "+1 Longsword", "longsword", 1), count("bram", "longsword", 1)],
                ),
                readies("bram", "melee", name, ""),
                fight(
                    "I cut at the wolf.",
                    vec![swings("bram", "longsword", json!({}))],
                    json!([
                        committed(2),
                        wolf_hp(31),
                        equation(2, 6, 6),
                        card_summary(
                            2,
                            json!([
                            {"label": "Outcome", "value": "Hit", "emphasis": true},
                            {"label": "Actor", "value": "Bram Alder", "emphasis": false},
                            {"label": "Target", "value": "Wolf", "emphasis": false},
                            {"label": "Target AC", "value": 12, "emphasis": false},
                            {"label": "Weapon", "value": "Longsword", "emphasis": false},
                            {"label": "Magic weapon", "value": "+1 Longsword", "emphasis": false},
                            {"label": "Attack", "value": "Melee", "emphasis": false},
                            {"label": "Damage", "value": 9, "emphasis": true}])
                        )
                    ]),
                ),
            ],
        );
    }
}

/// The same roll with a plain longsword misses, and its card names no magic.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plain_longsword_is_unchanged() {
    plays(
        "magic-plain",
        bram(),
        starts(vec![d20(6)]),
        vec![
            award("bram", "longsword", vec![count("bram", "longsword", 1)]),
            readies("bram", "melee", "longsword", ""),
            fight(
                "I cut at the wolf.",
                vec![swings("bram", "longsword", json!({}))],
                json!([
                    committed(2),
                    wolf_hp(40),
                    equation(2, 6, 5),
                    {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary", 5],
                     "equals": {"label": "Attack", "value": "Melee", "emphasis": false}}
                ]),
            ),
        ],
    );
}

/// The player's own button on the Combat map, with a +2 longsword: 5 + 3 + 2.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_players_button_counts_a_plus_two_longsword() {
    plays(
        "magic-button",
        bram(),
        starts(vec![d20(5), d8(5)]),
        vec![
            award("bram", "+2 longsword", vec![holds_name("bram", "+2 Longsword", "longsword", 1)]),
            json!({"kind": "player_action", "confirm": true,
                   "source": {"kind": "panel", "surface_id": "dnd-inventory", "action_id": "prepare-melee"},
                   "selection": {"actor": "bram", "declared_action": [
                       {"set_name": "melee", "main_hand": "longsword", "main_copy": 1, "off_hand": ""}]},
                   "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]}),
            fight("Come on, then.", vec![], json!([committed(1)])),
            json!({"kind": "player_action", "confirm": true,
                   "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "attack-melee-strength"},
                   "selection": {"map_revision": 1, "actor": "bram", "target": "wolf-1"},
                   "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}, wolf_hp(30)]}),
        ],
    );
}

/// An Opportunity Attack with it: 5 + 3 + 1, and its card names the weapon.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_opportunity_attack_counts_it() {
    let [strikes, goes_on] = strikes_and_the_wolf_goes_on();
    plays(
        "magic-opportunity",
        bram(),
        starts(vec![d20(6), d8(5)]),
        vec![
            award("bram", "+1 longsword", vec![]),
            readies("bram", "melee", "+1 longsword", ""),
            fight("I hold my ground.", vec![], json!([committed(1)])),
            step(
                "I keep my guard up.",
                vec![
                    hostile("bram", "wolf-1"),
                    ends_the_turn(),
                    wolf_moves_to(30.0),
                    answers_the_leaving_wolf(
                        "bram",
                        true,
                        json!({"weapon": "longsword", "attack_ability": "strength"}),
                    ),
                    strikes,
                    goes_on,
                    ends_the_fight(),
                ],
                json!([
                    wolf_hp(31),
                    equation(4, 6, 6),
                    {"subject": "tool_results", "path": [4, "result", "result", "result_card", "summary", 5],
                     "equals": {"label": "Magic weapon", "value": "+1 Longsword", "emphasis": false}}
                ]),
            ),
        ],
    );
}

/// A thrown +1 javelin counts on its throw and leaves the pack with its magic: the eight plain ones
/// stay, and what lies on the field is named, so it can come back as what it is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_thrown_magic_weapon_leaves_with_its_plus() {
    let mut throws = faces_the_wolf("bram", 20.0);
    throws.push(swings("bram", "javelin", json!({"attack_mode": "thrown"})));
    plays(
        "magic-thrown",
        bram(),
        starts(vec![d20(6), d6(5)]),
        vec![
            award(
                "bram",
                "+1 javelin",
                vec![holds_name("bram", "+1 Javelin", "javelin", 9), count("bram", "javelin", 9)],
            ),
            readies("bram", "melee", "+1 javelin", ""),
            step(
                "I throw it.",
                throws,
                json!([
                    committed(2),
                    wolf_hp(31),
                    no_magic("bram"),
                    count("bram", "javelin", 8),
                    {"subject": "state", "path": [ENTITIES, "bram", "dropped_magic_items"], "equals": ["+1 Javelin"]}
                ]),
            ),
            pack_turn(
                "I pick it up again.",
                vec![ends_the_fight(), received("bram", "+1 Javelin", 1)],
                vec![holds_name("bram", "+1 Javelin", "javelin", 10), count("bram", "javelin", 9)],
            ),
        ],
    );
}

/// A +1 dart beside plain ones: bought together, two plain ones sold, the magic one thrown, and one more
/// sold. The darts left to throw and the pack's count stay one number. 7 + 2 + 2 + 1 to hit, 3 + 2 + 1 damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_magic_dart_is_traded_and_thrown_beside_plain_ones() {
    let darts_left = |many: u64| json!({"subject": "state", "path": [ENTITIES, "bram", "resources", "darts"], "equals": many});
    let gives = |many: u64| save_packs(0, &[("bram", json!({"gave": [item("dart", many)]}))]);
    let mut throws = faces_the_wolf("bram", 15.0);
    throws.push(swings("bram", "dart", json!({"attack_mode": "thrown", "attack_ability": "dexterity"})));
    plays(
        "magic-dart",
        bram(),
        starts(vec![d20(7), json!({"sides": 4, "value": 3})]),
        vec![
            pack_turn(
                "I buy the darts.",
                vec![save_packs(0, &[("bram", json!({"received": [item("dart", 5), item("+1 dart", 1)]}))])],
                vec![holds_name("bram", "+1 Dart", "dart", 6), count("bram", "dart", 6)],
            ),
            pack_turn(
                "I sell two plain ones.",
                vec![gives(2)],
                vec![holds_name("bram", "+1 Dart", "dart", 6), count("bram", "dart", 4)],
            ),
            step(
                "I draw the bright one.",
                vec![
                    ready("bram", "ranged", "+1 dart", ""),
                    tool("activate_srd_weapon_set", json!({"actor_state": "bram", "set_name": "ranged"})),
                ],
                json!([committed(0), committed(1)]),
            ),
            step(
                "I throw it.",
                throws,
                json!([
                    committed(2),
                    equation(2, 7, 5),
                    wolf_hp(34),
                    no_magic("bram"),
                    count("bram", "dart", 3),
                    darts_left(3),
                    {"subject": "state", "path": [ENTITIES, "bram", "dropped_magic_items"], "equals": ["+1 Dart"]}
                ]),
            ),
            pack_turn(
                "I sell another.",
                vec![ends_the_fight(), gives(1)],
                vec![count("bram", "dart", 2), darts_left(2)],
            ),
            award(
                "bram",
                "+1 dart",
                vec![holds_name("bram", "+1 Dart", "dart", 7), count("bram", "dart", 3), darts_left(3)],
            ),
        ],
    );
}

/// A magic weapon's saved name can hold a full stop, brackets, a quote mark, a colon and letters outside
/// English. It's thrown and picked up under exactly that name, and an ordinary item's name keeps as well.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_name_with_any_punctuation_is_thrown_and_recovered_whole() {
    let name = "St. Orla\u{2019}s \"L\u{f6}we\": Spear (+1 javelin)";
    let plain = "Orla\u{2019}s \"L\u{f6}we\": a map (torn)";
    let (fighter, mut state) = bram();
    state["inventory_quantities"]["javelin"] = json!(9);
    state["inventory_weapon_copies"] = json!({"javelin": {"minimum": 1, "maximum": 9, "removed": []}});
    state["magic_items"] = json!([{"item": "weapon_plus_1", "name": name, "weapon": "javelin", "copy": 9,
                                   "counted": "+1 to attack and damage rolls"}]);
    let mut pack = state["inventory"].as_array().unwrap().clone();
    pack.extend([json!(name), json!(plain)]);
    let mut throws = vec![tool(
        "prepare_srd_weapon_set",
        json!({"actor_state": "bram",
               "loadout": [{"set_name": "melee", "main_hand": "javelin", "main_copy": 9, "off_hand": ""}]}),
    )];
    throws.extend(faces_the_wolf("bram", 20.0));
    throws.push(swings("bram", "javelin", json!({"attack_mode": "thrown"})));
    plays(
        "magic-any-name",
        (fighter, state),
        starts(vec![d20(6), d6(5)]),
        vec![
            step(
                "I throw it.",
                throws,
                json!([
                    committed(3),
                    wolf_hp(31),
                    no_magic("bram"),
                    count("bram", "javelin", 8),
                    {"subject": "state", "path": [ENTITIES, "bram", "dropped_magic_items"], "equals": [name]},
                    {"subject": "tool_results", "path": [3, "result", "result", "result_card", "summary", 5],
                     "equals": {"label": "Magic weapon", "value": name, "emphasis": false}}
                ]),
            ),
            pack_turn(
                "I pick it up again.",
                vec![
                    ends_the_fight(),
                    save_packs(0, &[("bram", json!({"received": [item(name, 1), item(plain, 1)]}))]),
                ],
                vec![
                    json!({"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": pack}),
                    count("bram", plain, 1),
                ],
            ),
        ],
    );
}

/// The same with a +1 dagger beside plain ones: 6 + 5 + 1 to hit, 3 + 3 + 1 damage, and the four plain
/// daggers stay.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_thrown_magic_dagger_leaves_the_plain_ones() {
    let mut throws = faces_the_wolf("pip", 20.0);
    throws.push(pip_attacks(
        json!({"weapon": "dagger", "weapon_hand": "main", "attack_mode": "thrown", "wielding_two_handed": false}),
    ));
    plays(
        "magic-thrown-dagger",
        pip(),
        starts(vec![d20(6), json!({"sides": 4, "value": 3})]),
        vec![
            award(
                "pip",
                "+1 dagger",
                vec![holds_name("pip", "+1 Dagger", "dagger", 5), count("pip", "dagger", 5)],
            ),
            step(
                "I draw the bright one.",
                vec![
                    ready("pip", "melee", "+1 dagger", ""),
                    tool("activate_srd_weapon_set", json!({"actor_state": "pip", "set_name": "melee"})),
                ],
                json!([committed(0), committed(1)]),
            ),
            step(
                "I throw it.",
                throws,
                json!([
                    committed(2),
                    equation(2, 6, 6),
                    wolf_hp(33),
                    no_magic("pip"),
                    count("pip", "dagger", 4),
                    {"subject": "state", "path": [ENTITIES, "pip", "dropped_magic_items"], "equals": ["+1 Dagger"]}
                ]),
            ),
        ],
    );
}

/// Pip's Light extra attack with a +1 dagger in the off hand adds the plus, and still no ability
/// modifier: shortsword 4 + 3, dagger 3 + 1. The shortsword's Vex gives the dagger Advantage,
/// and with it Sneak Attack: 2 more.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_off_hand_attack_counts_it() {
    let melee = |weapon: &str, hand: &str, sequence: &str| {
        json!({"weapon": weapon, "weapon_hand": hand, "attack_sequence": sequence, "attack_mode": "melee",
               "wielding_two_handed": false})
    };
    let mut light = pip_attacks(melee("dagger", "off", "light_bonus"));
    light["tool"] = json!("resolve_combat_attack_followup");
    let mut fights = faces_the_wolf("pip", 5.0);
    fights.extend([pip_attacks(melee("shortsword", "main", "primary")), light]);
    plays(
        "magic-off-hand",
        pip(),
        starts(vec![d20(14), d6(4), d20(6), d20(2), d6(2), json!({"sides": 4, "value": 3})]),
        vec![
            award("pip", "+1 dagger", vec![holds_name("pip", "+1 Dagger", "dagger", 5)]),
            step(
                "Both blades out.",
                vec![
                    ready("pip", "melee", "shortsword", "+1 dagger"),
                    tool("activate_srd_weapon_set", json!({"actor_state": "pip", "set_name": "melee"})),
                ],
                json!([committed(0), committed(1)]),
            ),
            step(
                "I strike with both.",
                fights,
                json!([committed(2), committed(3), wolf_hp(27), equation(3, 6, 6)]),
            ),
        ],
    );
}

/// A companion's attack, which the Game Master plays, counts it the same way.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companions_attack_counts_it() {
    let mut fights = faces_the_wolf("oren", 5.0);
    fights.extend([swings("oren", "mace", json!({})), ends_the_fight()]);
    plays(
        "magic-companion",
        ready_member("last-cart-through", 1, "oren", Some("companion")),
        starts(vec![d20(9), d6(4)]),
        vec![
            award(
                "oren",
                "+3 mace",
                vec![holds_name("oren", "+3 Mace", "mace", 2), count("oren", "mace", 2)],
            ),
            readies("oren", "melee", "+3 mace", "shield"),
            step("Oren, help me!", fights, json!([committed(2), equation(2, 9, 6), wolf_hp(32)])),
        ],
    );
}

/// Bram hands a +1 mace to a companion, who attacks with it: its plus goes with it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_magic_weapon_given_to_a_companion_counts_for_them() {
    let mut fights = faces_the_wolf("oren", 5.0);
    fights.extend([swings("oren", "mace", json!({})), ends_the_fight()]);
    play_packs(
        "magic-handed-over",
        "A magic weapon counts by itself.",
        vec![bram(), ready_member("last-cart-through", 1, "oren", Some("companion"))],
        J::Array(starts(vec![d20(9), d6(4)])),
        numbered(vec![
            award("bram", "+1 mace", vec![holds_name("bram", "+1 Mace", "mace", 1)]),
            pack_turn(
                "Oren, this is for you.",
                vec![save_packs(
                    0,
                    &[
                        ("bram", json!({"gave": [item("+1 Mace", 1)]})),
                        ("oren", json!({"received": [item("+1 Mace", 1)]})),
                    ],
                )],
                vec![no_magic("bram"), holds_name("oren", "+1 Mace", "mace", 2), count("oren", "mace", 2)],
            ),
            readies("oren", "melee", "+1 mace", "shield"),
            step("Oren, help me!", fights, json!([committed(2), equation(2, 9, 4), wolf_hp(34)])),
        ]),
    );
}

/// A bonus the Game Master sends for something else counts beside the weapon's own plus, also when the two
/// are equal: 5 + 1 to hit without it, 5 + 1 + 1 and 5 + 1 + 2 with it. Damage has the weapon's plus alone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_from_something_else_counts_beside_the_plus() {
    let swing = |sent: i64| swings("bram", "longsword", json!({"circumstantial_modifier": sent}));
    let again = |sent: i64, wolf: i64| {
        step(
            "I strike again.",
            vec![ends_the_turn(), ends_the_turn(), swing(sent)],
            json!([committed(2), equation(2, 6, 6 + sent), wolf_hp(wolf)]),
        )
    };
    plays(
        "magic-another-bonus",
        bram(),
        starts((0..3).flat_map(|_| [d20(6), d8(5)]).collect()),
        vec![
            award("bram", "+1 longsword", vec![]),
            readies("bram", "melee", "+1 longsword", ""),
            fight(
                "I cut at the wolf.",
                vec![swing(1)],
                json!([committed(2), equation(2, 6, 7), wolf_hp(31)]),
            ),
            again(2, 22),
            again(0, 13),
        ],
    );
}

/// A plus and a long weapon name with one letter wrong is refused with the name it should be, to the
/// Game Master only. Every other name stays an ordinary item, one with a plus in it included.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_slip_is_refused_and_any_other_name_is_ordinary() {
    let slip = |name: &str, right: &str| {
        format!(
            "Correct received: \"{name}\" is not a magic item these rules know. Closest: {right}. Use that name, or a \
             name without a plus for an item the rules do nothing with."
        )
    };
    let made_up = [
        "Wyrmtooth, a +1 longsword",
        "+1 longsword of the moon",
        "+4 longsword",
        "+10 longsword",
        "+1 shield of oak",
        "+1 Bike",
        "+2 Daggerfall map",
        "Longsword oil +1",
        "Swordbreaker +3",
        "C++1 manual",
    ];
    let slips = [
        ("+1 longsord", "+1 Longsword"),
        ("+2 Longswrod", "+2 Longsword"),
        ("Greatswoord +3", "+3 Greatsword"),
        ("+1 Quarterstaf", "+1 Quarterstaff"),
    ];
    let mut steps: Vec<J> = slips
        .chunks(2)
        .map(|two| {
            let sent = two.iter().map(|(name, _)| received("bram", name, 1)).collect();
            let told =
                two.iter().enumerate().map(|(index, (name, right))| refused(index, &slip(name, right)));
            step("What did we find?", sent, J::Array(told.collect()))
        })
        .collect();
    let all: Vec<J> = made_up.iter().map(|name| item(name, 1)).collect();
    let mut expect = vec![refused(
        0,
        "The +1 Longsword isn't carried. Choose a weapon that is: Greatsword, Flail, Javelin, Spear, Shortbow.",
    )];
    expect.extend(made_up.iter().map(|name| count("bram", name, 1)));
    let found = vec![
        ready("bram", "melee", "+1 longsword", ""),
        save_packs(0, &[("bram", json!({"received": all}))]),
    ];
    steps.push(pack_turn("And in the other chest?", found, expect));
    plays("magic-slips", bram(), vec![], steps);
}

/// One plain and one +1 longsword: each is attacked with as itself, and each leaves by its own name.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plain_and_a_magic_copy_are_told_apart() {
    let gives = |name: &str| save_packs(0, &[("bram", json!({"gave": [item(name, 1)]}))]);
    plays(
        "magic-two-copies",
        bram(),
        starts(vec![d20(6)]),
        vec![
            award("bram", "longsword", vec![]),
            award(
                "bram",
                "+1 longsword",
                vec![holds_name("bram", "+1 Longsword", "longsword", 2), count("bram", "longsword", 2)],
            ),
            step(
                "I ready the better one.",
                vec![ready("bram", "melee", "+2 longsword", "")],
                json!([refused(
                    0,
                    "The +2 Longsword isn't carried. Choose a weapon that is: Greatsword, Flail, Javelin, Spear, \
                     Shortbow, +1 Longsword, Longsword."
                )]),
            ),
            readies("bram", "melee", "longsword", ""),
            fight(
                "I use the plain one.",
                vec![swings("bram", "longsword", json!({})), ends_the_fight()],
                json!([equation(2, 6, 5), wolf_hp(40)]),
            ),
            pack_turn(
                "I hand the plain one over.",
                vec![gives("longsword")],
                vec![holds_name("bram", "+1 Longsword", "longsword", 2), count("bram", "longsword", 1)],
            ),
            pack_turn(
                "And the other.",
                vec![gives("longsword"), gives("Longsword +1")],
                vec![
                    refused(
                        0,
                        "Correct gave: Bram Alder carries +1 Longsword. Give a magic weapon by that name.",
                    ),
                    no_magic("bram"),
                    json!({"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": bram().1["inventory"]}),
                ],
            ),
            // The next plain longsword doesn't take the magic on.
            award("bram", "longsword", vec![no_magic("bram"), count("bram", "longsword", 1)]),
        ],
    );
}

/// A plain longsword handed over for a +1 one in the same trade.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plain_weapon_is_traded_for_a_magic_one() {
    plays(
        "magic-trade",
        bram(),
        vec![],
        vec![
            award("bram", "longsword", vec![]),
            pack_turn(
                "I trade it in.",
                vec![save_packs(
                    0,
                    &[(
                        "bram",
                        json!({"gave": [item("longsword", 1), item("gp", 5)],
                                                    "received": [item("+1 longsword", 1)]}),
                    )],
                )],
                vec![
                    holds_name("bram", "+1 Longsword", "longsword", 2),
                    count("bram", "longsword", 1),
                    count("bram", "gp", 13),
                ],
            ),
        ],
    );
}

/// A 0.4.2 pack holds the names alone. The player equips one from the panel: every name that means a
/// magic weapon becomes one, the card says so once, and the rest of the pack stays as it was.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_older_pack_is_read_once_and_the_player_is_told() {
    let (fighter, mut state) = bram();
    for name in ["+1 longsword", "Dagger +2", "+1 Battle-axe", "+1 shield"] {
        state["inventory"].as_array_mut().unwrap().push(json!(name));
        state["inventory_quantities"][name] = json!(1);
    }
    let equip = |main: &str, told: J| {
        json!({"kind": "player_action", "confirm": true,
               "source": {"kind": "panel", "surface_id": "dnd-inventory", "action_id": "prepare-melee"},
               "selection": {"actor": "bram", "declared_action": [
                   {"set_name": "melee", "main_hand": main, "off_hand": ""}]},
               "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"},
                          {"subject": "receipt", "path": ["result", "context", "_magic_told"], "equals": told}]})
    };
    let mut kept: Vec<J> = state["inventory"].as_array().unwrap().clone();
    kept.retain(|name| name != "+1 longsword" && name != "Dagger +2" && name != "+1 Battle-axe");
    kept.extend([json!("longsword"), json!("dagger"), json!("battleaxe")]);
    let mut first = equip(
        "+1 Battle-axe",
        json!("+1 Longsword, +2 Dagger, +1 Battleaxe. The plus now counts on attack and damage rolls."),
    );
    first["expect"].as_array_mut().unwrap().extend([
        json!({"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": kept}),
        json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items", 0, "name"], "equals": "+1 Longsword"}),
        json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items", 1, "name"], "equals": "+2 Dagger"}),
        json!({"subject": "state", "path": [ENTITIES, "bram", "weapon_sets", "melee"],
               "equals": {"main_hand": "battleaxe", "off_hand": null}}),
        json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items_to_tell"], "equals": []}),
        count("bram", "+1 shield", 1),
        json!({"subject": "receipt", "path": ["result", "result_card", "summary"], "equals": [
            {"label": "Creature", "value": "Bram Alder", "emphasis": false},
            {"label": "Melee set", "value": "+1 Battleaxe", "emphasis": false},
            {"label": "Active set", "value": "Melee", "emphasis": false},
            {"label": "Magic weapon", "emphasis": false,
             "value": "+1 Longsword, +2 Dagger, +1 Battleaxe. The plus now counts on attack and damage rolls."}]}),
    ]);
    plays(
        "magic-older-pack",
        (fighter, state),
        starts(vec![d20(6), d8(5)]),
        vec![
            first,
            equip("spear", J::Null),
            equip("longsword", J::Null),
            fight(
                "I cut at the wolf.",
                vec![swings("bram", "longsword", json!({}))],
                json!([equation(2, 6, 6), wolf_hp(31)]),
            ),
        ],
    );
}

/// Every name the Inventory panel offers from an older pack is one the rules read, and Equip takes it; the names
/// the panel leaves out stay as they're written. The page test
/// `Equip offers exactly the spellings the Ruleset reads` reads the same list.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_older_pack_equips_every_name_the_page_offers() {
    let names: J =
        serde_json::from_str(include_str!("../../../../tests/fixtures/magic-weapon-names.json")).unwrap();
    let (read, ordinary) = (names["read"].as_array().unwrap(), names["ordinary"].as_array().unwrap());
    let (fighter, mut state) = bram();
    for name in read.iter().map(|row| &row["name"]).chain(ordinary) {
        state["inventory"].as_array_mut().unwrap().push(name.clone());
        state["inventory_quantities"][name.as_str().unwrap()] = json!(1);
    }
    // A name the rules don't read keeps its place in the pack.
    let mut pack = bram().1["inventory"].as_array().unwrap().clone();
    pack.extend(ordinary.iter().cloned());
    pack.extend(["longsword", "battleaxe", "war_pick", "light_crossbow"].map(J::from));
    let equip = |set: &str, name: &J, expect: Vec<J>| {
        json!({"kind": "player_action", "confirm": true,
               "source": {"kind": "panel", "surface_id": "dnd-inventory", "action_id": format!("prepare-{set}")},
               "selection": {"actor": "bram", "declared_action": [
                   {"set_name": set, "main_hand": name, "off_hand": ""}]},
               "expect": expect})
    };
    let mut steps = vec![];
    for (index, row) in read.iter().enumerate() {
        let (set, plain) =
            if row["weapon"] == "light_crossbow" { ("ranged", "shortbow") } else { ("melee", "spear") };
        let mut expect = vec![
            json!({"subject": "receipt", "path": ["status"], "equals": "committed"}),
            json!({"subject": "state", "path": [ENTITIES, "bram", "weapon_sets", set, "main_hand"],
                   "equals": row["weapon"]}),
            json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items", index, "name"],
                   "equals": row["shown"]}),
        ];
        if index == 0 {
            expect.push(json!({"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": pack}));
        } else {
            // Two names can mean the same copy, and a set that already holds it isn't equipped again.
            steps.push(equip(set, &json!(plain), vec![]));
        }
        steps.push(equip(set, &row["name"], expect));
    }
    plays("magic-older-names", (fighter, state), vec![], steps);
}

/// A count sent under the magic name corrects the magic copies alone, in any spelling. The plain count
/// is the total. A name that isn't carried is refused, and so is one name twice.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_count_under_the_magic_name_is_taken() {
    let counts = |entries: Vec<J>| save_packs(0, &[("bram", json!({"inventory_quantities": entries}))]);
    let copy = |serial: i64| {
        json!({"item": "weapon_plus_1", "name": "+1 Longsword", "weapon": "longsword", "copy": serial,
               "counted": "+1 to attack and damage rolls"})
    };
    let magic = |copies: Vec<J>| json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items"], "equals": copies});
    plays(
        "magic-counts",
        bram(),
        vec![],
        vec![
            award("bram", "longsword", vec![]),
            award("bram", "+1 longsword", vec![count("bram", "longsword", 2)]),
            pack_turn(
                "I count them again.",
                vec![counts(vec![item("+1 longsword", 1)])],
                vec![magic(vec![copy(2)]), count("bram", "longsword", 2)],
            ),
            pack_turn(
                "No, there are three of the bright ones.",
                vec![counts(vec![item("Longsword +1", 3), item("gp", 7)])],
                vec![
                    magic(vec![copy(2), copy(4), copy(3)]),
                    count("bram", "longsword", 4),
                    count("bram", "gp", 7),
                ],
            ),
            pack_turn(
                "What do we have?",
                vec![
                    counts(vec![item("+2 longsword", 1)]),
                    counts(vec![item("+1 longsword", 1), item("+1 Longsword", 2)]),
                    json!({"kind": "narration", "text": "Count them once more."}),
                ],
                vec![
                    refused(0, "Correct inventory_quantities: +2 Longsword is not in the pack."),
                    refused(1, "Declare each carried quantity once."),
                    count("bram", "longsword", 4),
                ],
            ),
            pack_turn(
                "The bright ones are gone.",
                vec![counts(vec![item("+1 Longsword", 0)])],
                vec![no_magic("bram"), count("bram", "longsword", 1)],
            ),
        ],
    );
}

/// The call 0.4.2 took: a pack that holds "+1 longsword" as a name alone, and a new count under it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_count_under_an_older_packs_name_is_taken() {
    let (fighter, mut state) = bram();
    state["inventory"].as_array_mut().unwrap().push(json!("+1 longsword"));
    state["inventory_quantities"]["+1 longsword"] = json!(1);
    let two = json!({"inventory_quantities": [item("+1 longsword", 2)]});
    plays(
        "magic-counts-older",
        (fighter, state),
        vec![],
        vec![pack_turn(
            "There were two in the chest.",
            vec![save_packs(0, &[("bram", two)])],
            vec![
                count("bram", "longsword", 2),
                json!({"subject": "state", "path": [ENTITIES, "bram", "magic_items", 1, "name"], "equals": "+1 Longsword"}),
            ],
        )],
    );
}

/// True Strike attacks with the weapon in hand, so its plus counts there too, and the spell's card names
/// it: 6 + 3 + 2 + 1 to hit, 3 + 3 + 1 damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn true_strike_counts_it_and_names_it() {
    NeriCast::new("true_strike", "cast-spell", "cantrip", json!({"target": "wolf-1"}))
        .wolf_at(5.0)
        .edit(|neri| {
            neri["inventory_quantities"]["dagger"] = json!(1);
            neri["inventory_weapon_copies"] = json!({"dagger": {"minimum": 1, "maximum": 1, "removed": []}});
            neri["magic_items"] = json!([{"item": "weapon_plus_1", "name": "+1 Dagger", "weapon": "dagger",
                                          "copy": 1, "counted": "+1 to attack and damage rolls"}]);
        })
        .dice([rolled(20, &[6]), rolled(4, &[3])].concat())
        .passes("magic-true-strike", json!([wolf_hp_is(4), card_row(3, "Magic weapon", json!("+1 Dagger"))]));
}
