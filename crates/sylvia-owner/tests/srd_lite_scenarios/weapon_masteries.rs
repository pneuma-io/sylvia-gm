//! Weapon masteries played: from the attack tile, in words, and by a companion with their own
//! choice. `sylvia-app/tests/weapon_masteries.rs` has what each mastery does on every weapon and
//! every way to attack.

use super::*;

/// One row of a card's summary.
fn row(label: &str, value: J, emphasis: bool) -> J {
    json!({"label": label, "value": value, "emphasis": emphasis})
}

/// The starter fighter as `id`, called `name`, with `weapon` in the hands named by `hands` and
/// its mastery known.
fn wields(id: &str, name: &str, weapon: &str, hands: [bool; 2]) -> (J, J) {
    let [main, off] = hands.map(|held| held.then_some(weapon));
    starter_with("fighter", id, |data, state| {
        data["name"] = json!(name);
        data["weapon_masteries"] = json!([weapon]);
        if state["inventory_quantities"].get(weapon).is_none() {
            state["inventory"].as_array_mut().unwrap().push(json!(weapon));
            state["inventory_quantities"][weapon] = json!(1);
        }
        state["weapon_sets"]["active_set"] = json!("melee");
        state["weapon_sets"]["melee"] = json!({"main_hand": main, "off_hand": off});
    })
}

/// The attack tile on the Combat map misses with a mastered greatsword: the wolf still loses the
/// Strength modifier, and the card names the weapon and says where the damage came from.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_missed_greatsword_tile_grazes_and_the_card_says_so() {
    let (bram, state) = wields("bram", "Bram Alder", "greatsword", [true, true]);
    let mut opening = bram_meets_the_wolf();
    opening.extend([tool("take_dodge_action", json!({"actor": "bram"})), ends_the_turn(), ends_the_turn()]);
    let card = json!([
        row("Outcome", json!("Miss"), true),
        row("Actor", json!("Bram Alder"), false),
        row("Target", json!("Wolf"), false),
        row("Target AC", json!(12), false),
        row("Weapon", json!("Greatsword"), false),
        row("Attack", json!("Melee"), false),
        row("Damage", json!(3), true),
        row("Weapon Mastery", json!("3 damage on a miss (Graze)"), false)
    ]);
    let result = play(json!({
        "id": "mastery-graze-tile", "description": "A missed swing still hurts.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": [d20(15), d20(5), d20(2)],
        "steps": [
            step("I watch the wolf.", opening, json!([committed(1), wolf_hp(40)])),
            shoots("attack-melee-strength", json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "receipt", "path": ["result", "result_card", "summary"], "equals": card},
                wolf_hp(37)
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram hits with his flail in words, in two steps. The wolf's next Bite rolls two d20s and keeps
/// the lower, which misses; the one after rolls a single d20, and hits.
/// Asking for Graze with a weapon that hasn't got it changes nothing and refuses nothing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_flail_in_words_spoils_the_wolfs_next_bite_only() {
    let (bram, state) = wields("bram", "Bram Alder", "flail", [true, false]);
    let hit_points = state["hp"].as_i64().unwrap();
    let mut flail = bram_swings_at_wolf();
    flail["tool"] = json!("begin_srd_character_attack");
    flail["arguments"]["use_graze_on_miss"] = json!(true);
    let bite = || wolf_attacks(json!({"target": "bram"}));
    let mut turn = bram_meets_the_wolf();
    turn.extend([
        flail,
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        ends_the_turn(),
        bite(),
        ends_the_turn(),
    ]);
    let says = |index: usize, label: &str, value: &str| {
        json!({"subject": "tool_results",
               "path": [3, "result", "result", "result_card", "summary", index],
               "equals": {"label": label, "value": value, "emphasis": false}})
    };
    let result = play(json!({
        "id": "mastery-sap-words", "description": "A flail spoils one bite.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram],
        "rolls": [d20(15), d20(5), d20(15), {"sides": 8, "value": 4}, d20(18), d20(2),
                  d20(18), {"sides": 6, "value": 2}],
        "steps": [
            step("I swing my flail at the wolf.", turn, json!([
                committed(3),
                committed(5),
                says(2, "Weapon", "Flail"),
                says(3, "Weapon Mastery", "Disadvantage on Wolf's next attack (Sap)"),
                wolf_hp(33),
                holds("bram", "hp", json!(hit_points))
            ])),
            step("I hold back.", vec![ends_the_turn(), bite(), ends_the_turn()], json!([
                committed(1),
                holds("bram", "hp", json!(hit_points - 4))
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram, a companion, and Dara, the player's character, both swing mauls. The Game Master turns
/// Bram's Topple off with one attack: neither that hit nor his next one, which says nothing of it,
/// makes the wolf save. Dara's hit still does, and the wolf falls.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companion_and_the_player_each_have_their_own_mastery_choice() {
    let (mut bram, bram_state) = wields("bram", "Bram Alder", "maul", [true, true]);
    bram["data"]["party_role"] = json!("companion");
    let (dara, dara_state) = wields("dara", "Dara Venn", "maul", [true, true]);
    let swings = |actor: &str, choice: Option<&str>| {
        let mut swing = bram_swings_at_wolf();
        swing["arguments"]["actor"] = json!(actor);
        if let Some(choice) = choice {
            swing["arguments"]["weapon_mastery_choice"] = json!(choice);
        }
        swing
    };
    let start = tool(
        "start_group_combat_encounter",
        json!({"combatants": ["bram", "dara", "wolf-1"],
               "combat_scenes": [field(vec![body("bram", [0.0, 5.0, 0.0], "humanoid"),
                                            body("dara", [0.0, 0.0, 0.0], "humanoid"),
                                            body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
    );
    let hit = [d20(15), d6(1), d6(1)];
    let rolls = [&[d20(18), d20(14), d20(2)][..], &hit, &hit, &hit, &[d20(2)]].concat();
    let result = play(json!({
        "id": "mastery-own-choice", "description": "Two fighters choose for themselves.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": bram_state, "dara": dara_state}}],
        "participants": [dara, bram],
        "rolls": rolls,
        "steps": [
            step("Bram, hit it, but keep it standing.",
                vec![sturdy_wolf(), start, swings("bram", Some("off")), ends_the_turn()],
                json!([
                    committed(2),
                    wolf_hp(35),
                    holds("wolf-1", "conditions", json!([])),
                    holds("bram", "weapon_mastery_choices", json!({"topple": "off"}))
                ])),
            step("I wait for an opening.",
                vec![ends_the_turn(), ends_the_turn(), swings("bram", None), ends_the_turn()],
                json!([
                    committed(2),
                    wolf_hp(30),
                    holds("wolf-1", "conditions", json!([])),
                    holds("bram", "weapon_mastery_choices", json!({"topple": "off"}))
                ])),
            step("Now I bring it down.", vec![swings("dara", None)], json!([
                committed(0),
                {"subject": "tool_results",
                 "path": [0, "result", "result", "result_card", "summary", 7],
                 "equals": row("Weapon Mastery",
                               json!("Wolf falls Prone (Topple, Constitution save 3 against 13)"), false)},
                wolf_hp(25),
                holds("wolf-1", "conditions", json!(["prone"]))
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram Alder, a level 5 fighter with a greataxe in both hands and its mastery.
fn axe_fighter() -> (J, J) {
    let (mut bram, mut state) = wields("bram", "Bram Alder", "greataxe", [true, true]);
    bram["data"]["level"] = json!(5);
    bram["data"]["classes"] = json!([{"id": "fighter", "level": 5}]);
    state["fighter_level"] = json!(5);
    (bram, state)
}

/// A die of the greataxe.
fn axe(value: i64) -> J {
    json!({"sides": 12, "value": value})
}

/// The one of a pack who isn't on the player's map.
const UNSEEN: &str = "Lurking Wolf";

/// One the map marks as the characters' friend, and nothing else does.
const FRIEND: &str = "Shepherd Dog";

/// Bram, first in the order, against a wolf and the others of its pack, `names`, who stand beside
/// it and in his reach. Nobody has recorded them as his enemies: they are in the fight.
fn meets_a_pack(id: &str, (bram, state): (J, J), names: &[&str], rolls: Vec<J>, turns: Vec<J>) -> JsonMap {
    let mut wolves = vec![sturdy_wolf()];
    let mut combatants = vec!["bram".to_owned(), "wolf-1".to_owned()];
    let mut bodies =
        vec![body("bram", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [5.0, 0.0, 0.0], "beast")];
    for (index, (name, at)) in
        names.iter().zip([[5.0, 5.0, 0.0], [0.0, 5.0, 0.0], [5.0, -5.0, 0.0]]).enumerate()
    {
        let wolf = format!("wolf-{}", index + 2);
        let mut other = sturdy_wolf();
        other["arguments"]["creature_id"] = json!(wolf);
        other["arguments"]["name"] = json!(name);
        wolves.push(other);
        let mut stands = body(&wolf, at, "beast");
        if *name == UNSEEN {
            stands["metadata"].as_object_mut().unwrap().remove("player");
        }
        if *name == FRIEND {
            stands["metadata"]["player"]["side"] = json!("ally");
        }
        bodies.push(stands);
        combatants.push(wolf);
    }
    let mut opening = wolves;
    let starts = opening.len();
    opening.push(tool(
        "start_group_combat_encounter",
        json!({"combatants": combatants, "combat_scenes": [field(bodies)]}),
    ));
    let mut order: Vec<J> = [18, 5, 3, 2, 1].into_iter().take(combatants.len()).map(d20).collect();
    order.extend(rolls);
    let mut steps = vec![step("Wolves block the path.", opening, json!([committed(starts), wolf_hp(40)]))];
    steps.extend(turns);
    play(json!({
        "id": id, "description": "One swing, and more than one wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": order, "steps": steps
    }))
}

/// `wolf` has `hp` Hit Points left.
fn left_with(wolf: &str, hp: i64) -> J {
    holds(wolf, "hp", json!(hp))
}

/// The attack card's row for what followed the attack.
fn followed_by(value: &str) -> J {
    json!({"subject": "receipt", "path": ["result", "result_card", "summary", 7],
           "equals": row("Extra attack", json!(value), false)})
}

/// Bram's greataxe hits a wolf from the attack tile, and goes on to the second wolf of the pack
/// beside it, which hasn't acted yet. The card says so. His next hit in the same turn stays where
/// it lands.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_greataxe_tile_goes_on_to_the_second_wolf_once_a_turn() {
    let result = meets_a_pack(
        "mastery-cleave-tile",
        axe_fighter(),
        &["Grey Wolf"],
        vec![d20(15), axe(6), d20(14), axe(4), d20(15), axe(2)],
        vec![
            shoots(
                "attack-melee-strength",
                json!([
                    {"subject": "receipt", "path": ["status"], "equals": "committed"},
                    followed_by("Cleave hits Grey Wolf, 4 damage"),
                    wolf_hp(31),
                    left_with("wolf-2", 36)
                ]),
            ),
            shoots("attack-melee-strength", json!([wolf_hp(26), left_with("wolf-2", 36)])),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same swing with a +1 Greataxe: the plus counts on the second attack as on the first, on its
/// roll and on its damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plus_one_greataxe_goes_on_with_its_plus() {
    let (bram, mut state) = axe_fighter();
    state["magic_items"] = json!([{"item": "weapon_plus_1", "name": "+1 Greataxe", "weapon": "greataxe",
                                   "copy": 1, "counted": "+1 to attack and damage rolls"}]);
    let result = meets_a_pack(
        "mastery-cleave-magic",
        (bram, state),
        &["Grey Wolf"],
        vec![d20(15), axe(6), d20(14), axe(4)],
        vec![shoots(
            "attack-melee-strength",
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "receipt", "path": ["result", "result_card", "summary", 8],
                 "equals": row("Extra attack", json!("Cleave hits Grey Wolf, 5 damage"), false)},
                {"subject": "receipt", "path": ["result", "result_card", "details", 0, "value"],
                 "equals": "Cleave: 14 + (7) = 21 against Armor Class 12"},
                wolf_hp(30),
                left_with("wolf-2", 35)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The second attack has its own roll, which can miss. The card says so, with the roll under
/// Calculation.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_greataxe_tile_shows_a_second_attack_that_misses() {
    let result = meets_a_pack(
        "mastery-cleave-miss",
        axe_fighter(),
        &["Grey Wolf"],
        vec![d20(15), axe(6), d20(2)],
        vec![shoots(
            "attack-melee-strength",
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                followed_by("Cleave misses Grey Wolf"),
                {"subject": "receipt", "path": ["result", "result_card", "details", 0, "value"],
                 "equals": "Cleave: 2 + (6) = 8 against Armor Class 12"},
                wolf_hp(31),
                left_with("wolf-2", 40)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With two wolves beside the first, the attack tile still attacks: it has nowhere to say which of
/// them comes next, so neither is attacked, and the card says why.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_greataxe_tile_with_two_more_wolves_hits_the_first_and_says_why() {
    let result = meets_a_pack(
        "mastery-cleave-tile-two",
        axe_fighter(),
        &["Grey Wolf", "Old Wolf"],
        vec![d20(15), axe(6)],
        vec![shoots(
            "attack-melee-strength",
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                followed_by("No Cleave: it can go on to only one of Grey Wolf, Old Wolf, and none was chosen"),
                wolf_hp(31),
                left_with("wolf-2", 40),
                left_with("wolf-3", 40)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Three wolves stand beside the first, and one of them isn't on the player's map. The Game Master's
/// attack names none, so it stops at the first: the card names the two the player sees and doesn't
/// say there is a third. The Game Master is told Cleave works and how to name one. The next hit does,
/// and goes on to that wolf.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_game_master_is_told_how_to_name_the_second_wolf() {
    const TOLD: &str =
        "Cleave works with this weapon. This hit could go on to only one creature and the attack \
                        named none, so it stopped at the first. To go on with a later hit, give that attack \
                        weapon_mastery_choice 'wolf-2' or 'wolf-3'.";
    let says = |index: usize, value: &str| {
        json!({"subject": "tool_results",
               "path": [index, "result", "result", "result_card", "summary", 7],
               "equals": row("Extra attack", json!(value), false)})
    };
    let mut names_one = bram_swings_at_wolf();
    names_one["arguments"]["weapon_mastery_choice"] = json!("wolf-3");
    names_one["expect_request"] = json!({"contains": [TOLD]});
    let result = meets_a_pack(
        "mastery-cleave-in-words",
        axe_fighter(),
        &["Grey Wolf", "Old Wolf", UNSEEN],
        vec![d20(15), axe(6), d20(15), axe(2), d20(14), axe(4)],
        vec![step(
            "I swing at the wolf, and again.",
            vec![bram_swings_at_wolf(), names_one],
            json!([
                committed(0),
                says(0, "No Cleave: it can go on to only one of Grey Wolf, Old Wolf, and none was chosen"),
                committed(1),
                says(1, "Cleave hits Old Wolf, 4 damage"),
                wolf_hp(26),
                left_with("wolf-2", 40),
                left_with("wolf-3", 36),
                left_with("wolf-4", 40)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The map marks the dog as a friend. The hit doesn't go on to it, though it stands in reach.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_greataxe_tile_passes_over_a_friend_on_the_map() {
    let result = meets_a_pack(
        "mastery-cleave-friend",
        axe_fighter(),
        &[FRIEND],
        vec![d20(15), axe(6)],
        vec![shoots(
            "attack-melee-strength",
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                wolf_hp(31),
                left_with("wolf-2", 40)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Game Master names the wolf that isn't on the player's map. The hit goes on to it, and the
/// card says what Bram rolled and dealt, but not its name or its Armor Class.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_second_attack_says_nothing_of_a_wolf_the_player_cannot_see() {
    let card = |path: J, value: J| {
        let mut full = json!([0, "result", "result", "result_card"]).as_array().unwrap().clone();
        full.extend(path.as_array().unwrap().iter().cloned());
        json!({"subject": "tool_results", "path": full, "equals": value})
    };
    let mut names_it = bram_swings_at_wolf();
    names_it["arguments"]["weapon_mastery_choice"] = json!("wolf-2");
    let result = meets_a_pack(
        "mastery-cleave-unseen",
        axe_fighter(),
        &[UNSEEN],
        vec![d20(15), axe(6), d20(14), axe(4)],
        vec![step(
            "I swing at the wolf, and at whatever growls beside it.",
            vec![names_it],
            json!([
                committed(0),
                card(
                    json!(["summary", 7]),
                    row("Extra attack", json!("Cleave hits an unseen creature, 4 damage"), false)
                ),
                card(json!(["details", 0, "value"]), json!("Cleave: 14 + (6) = 20")),
                wolf_hp(31),
                left_with("wolf-2", 36)
            ]),
        )],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram knocks down a wolf that isn't on the player's map. The card says it falls, and not its name,
/// its Armor Class or its saving throw.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mastery_says_nothing_of_a_wolf_the_player_cannot_see() {
    let (bram, state) = wields("bram", "Bram Alder", "maul", [true, true]);
    let mut turn = bram_meets_the_wolf();
    let bodies = &mut turn[1]["arguments"]["combat_scenes"][0]["entities"];
    bodies[1]["metadata"].as_object_mut().unwrap().remove("player");
    turn.push(bram_swings_at_wolf());
    let result = play(json!({
        "id": "mastery-topple-unseen", "description": "Something falls in the dark.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram],
        "rolls": [d20(18), d20(2), d20(15), d6(1), d6(1), d20(2)],
        "steps": [step("I swing at the noise.", turn, json!([
            committed(2),
            {"subject": "tool_results",
             "path": [2, "result", "result", "result_card", "summary", 6],
             "equals": row("Weapon Mastery", json!("An unseen creature falls Prone (Topple)"), false)},
            wolf_hp(35),
            holds("wolf-1", "conditions", json!(["prone"]))
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram, who has also learned True Strike as a sorcerer, casts it on the wolf from the map.
fn strikes_true(id: &str, names: &[&str], rolls: Vec<J>, expect: J) -> JsonMap {
    let (mut bram, mut state) = axe_fighter();
    bram["data"]["classes"] = json!([{"id": "fighter", "level": 4}, {"id": "sorcerer", "level": 1}]);
    bram["data"]["spellcasting_grants"] =
        json!([{"ability": "charisma", "source": "sorcerer", "spells": ["true_strike"]}]);
    state["fighter_level"] = json!(4);
    state["prepared_spells"] = json!(["true_strike"]);
    let mut cast = shoots("cast-spell", expect);
    cast["selection"]["spell"] = json!("true_strike");
    cast["selection"]["slot"] = json!("cantrip");
    cast["selection"]["choices"] = json!({"true_strike_damage_choice": "weapon"});
    meets_a_pack(id, (bram, state), names, rolls, vec![cast])
}

/// True Strike's attack is one with the weapon, so its hit goes on to the second wolf. That attack
/// is Bram's own: his Strength, not his Charisma, and none of the spell's extra damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn true_strike_goes_on_as_a_plain_weapon_attack() {
    // 15 - 1 Charisma + 3 hits for 6 - 1 and 1d6 of the spell's own; 6 + 3 Strength + 3 hits for 4.
    let result = strikes_true(
        "mastery-cleave-true-strike",
        &["Grey Wolf"],
        vec![d20(15), axe(6), d6(3), d20(6), axe(4)],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            wolf_hp(32),
            left_with("wolf-2", 36),
            card_row(4, "Extra attack", json!("Cleave hits Grey Wolf, 4 damage"))
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The spell has nowhere to say which of two wolves comes next, so neither is attacked, and the
/// card says why.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn true_strike_goes_on_to_neither_of_two() {
    let result = strikes_true(
        "mastery-cleave-true-strike-two",
        &["Grey Wolf", "Old Wolf"],
        vec![d20(15), axe(6), d6(3)],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            wolf_hp(32),
            left_with("wolf-2", 40),
            left_with("wolf-3", 40),
            card_row(4, "Extra attack",
                json!("No Cleave: it can go on to only one of Grey Wolf, Old Wolf, and none was chosen"))
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Tess, the starter Paladin, with a mastered greataxe in both hands and Divine Smite prepared, hits a wolf
/// while a second stands beside it, and says they may add a Smite. `smite` is what comes of it: the calls,
/// and the dice. While they decide, the card shows the roll only and nothing more is attacked. Then one card has the
/// first hit's result and the attack that followed, which is made once: 14 + 3 + 2 hits for 4.
fn smites_and_goes_on(id: &str, smite: Vec<J>, dice: &[J], damage: &str, wolf_left: i64) {
    let (tess, state) = starter_with("paladin", "tess", |data, state| {
        data["weapon_masteries"] = json!(["greataxe", "javelin"]);
        data["spellcasting_grants"][0]["spells"] = json!(["bless", "divine_smite"]);
        state["prepared_spells"] = json!(["bless", "divine_smite"]);
        state["inventory"].as_array_mut().unwrap().push(json!("greataxe"));
        state["inventory_quantities"]["greataxe"] = json!(1);
        state.insert("worn_shield".into(), J::Null);
        state["weapon_sets"]["melee"] = json!({"main_hand": "greataxe", "off_hand": "greataxe"});
    });
    let mut second = sturdy_wolf();
    second["arguments"]["creature_id"] = json!("wolf-2");
    second["arguments"]["name"] = json!("Grey Wolf");
    let start = tool(
        "start_group_combat_encounter",
        json!({"combatants": ["tess", "wolf-1", "wolf-2"],
               "combat_scenes": [field(vec![body("tess", [0.0, 0.0, 0.0], "humanoid"),
                                            body("wolf-1", [5.0, 0.0, 0.0], "beast"),
                                            body("wolf-2", [5.0, 5.0, 0.0], "beast")])]}),
    );
    let mut swing = tool(
        "begin_srd_character_attack",
        json!({"actor": "tess", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
               "attack_mode": "melee", "attack_ability": "strength", "mounted": false,
               "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
               "target_is_charmer": false, "fear_source_in_sight": false}),
    );
    swing["arguments"]["request_after_hit_smite"] = json!(true);
    let completes = |action: &str| tool("complete_srd_pending_action", json!({"pending_action_id": action}));
    // The two wolves, the start, the swing, the hit that waits; then the Smite, if any, and the settled hit.
    let settled = 5 + smite.len();
    let path = |index: usize, rest: &[J]| {
        [vec![json!(index), json!("result"), json!("result"), json!("result_card")], rest.to_vec()].concat()
    };
    let shows = |index: usize, rest: &[J], equals: J| json!({"subject": "tool_results", "path": path(index, rest), "equals": equals});
    let calls = [
        vec![sturdy_wolf(), second, start, swing, completes("action-1")],
        smite,
        vec![completes("action-1")],
    ];
    let rolls = [&[d20(18), d20(5), d20(3), d20(15)][..], dice, &[d20(14), axe(4)]].concat();
    let result = play(json!({
        "id": id, "description": "A hit waits for a Smite, then goes on to a second wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"tess": state}}],
        "participants": [tess], "rolls": rolls,
        "steps": [
            step("I bring the axe down on the wolf.", calls.concat(), json!([
                committed(settled),
                shows(4, &[json!("title")], json!("Smite choice")),
                shows(4, &[json!("summary")], json!([
                    row("Damage", json!("Settled after the Smite choice"), false),
                    {"label": "Attack roll", "value": "hit", "emphasis": false,
                     "equation": {"die_sides": 20, "roll": 15, "modifier": 5, "total": 20}},
                    row("Target AC", json!(12), false)
                ])),
                shows(settled, &[json!("summary"), json!(0)], row("Outcome", json!("Hit"), false)),
                shows(settled, &[json!("summary"), json!(1)], row("Damage", json!(damage), false)),
                shows(settled, &[json!("summary"), json!(2)], row("Weapon", json!("Greataxe"), false)),
                shows(settled, &[json!("summary"), json!(3)],
                      row("Extra attack", json!("Cleave hits Grey Wolf, 4 damage"), false)),
                wolf_hp(wolf_left),
                left_with("wolf-2", 36)
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Tess lets the Smite go: 6 + 3 on the first wolf, and Cleave goes on to the second.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hit_settled_without_its_smite_still_cleaves() {
    smites_and_goes_on("mastery-cleave-no-smite", vec![], &[axe(6)], "Damage 9.", 31);
}

/// Tess adds Divine Smite, 5 + 4 more on the first wolf only, and Cleave goes on to the second once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hit_settled_with_a_smite_still_cleaves_once() {
    let adds = vec![
        tool(
            "begin_srd_after_hit_smite",
            json!({"spell": "divine_smite", "caster": "tess", "caster_state": "tess", "slot_resource": "spell_slot_1",
                   "rider_pending_action_id": "action-1", "verbal_component_available": true}),
        ),
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-2"})),
    ];
    let d8 = |value: i64| json!({"sides": 8, "value": value});
    smites_and_goes_on("mastery-cleave-smite", adds, &[d8(5), d8(4), axe(6)], "Damage 18.", 22);
}
