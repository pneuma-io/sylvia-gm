//! Weapon masteries played: from the attack tile, in words, and by a companion with their own
//! choice. What each mastery does on every weapon and every way to attack is
//! `sylvia-app/tests/weapon_masteries.rs`.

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
                  d20(18), {"sides": 4, "value": 1}, {"sides": 4, "value": 1}],
        "steps": [
            step("I swing my flail at the wolf.", turn, json!([
                committed(3),
                committed(5),
                says(2, "Weapon", "Flail"),
                says(3, "Weapon Mastery", "Disadvantage on Wolf's next attack (Sap)"),
                wolf_hp(33),
                holds("bram", "hp", json!(hit_points))
            ])),
            step("I hold back.", vec![ends_the_turn(), bite()], json!([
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
    let result = play(json!({
        "id": "mastery-own-choice", "description": "Two fighters choose for themselves.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": bram_state, "dara": dara_state}}],
        "participants": [dara, bram],
        "rolls": [&[d20(18), d20(14), d20(2)][..], &hit, &hit, &hit, &[d20(2)]].concat(),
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

/// Bram's greataxe hits a wolf from the attack tile, and goes on to the second wolf of the pack
/// beside it, which hasn't acted yet. The card says so. His next hit in the same turn stays where
/// it lands.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_greataxe_tile_goes_on_to_the_second_wolf_once_a_turn() {
    let (mut bram, mut state) = wields("bram", "Bram Alder", "greataxe", [true, true]);
    bram["data"]["level"] = json!(5);
    bram["data"]["classes"] = json!([{"id": "fighter", "level": 5}]);
    state["fighter_level"] = json!(5);
    let mut other = sturdy_wolf();
    other["arguments"]["creature_id"] = json!("wolf-2");
    other["arguments"]["name"] = json!("Grey Wolf");
    let hates = |wolf: &str| {
        tool(
            "record_srd_creature_relationship",
            json!({"actor_state": wolf, "toward_state": "bram", "attitude": "hostile"}),
        )
    };
    let start = tool(
        "start_group_combat_encounter",
        json!({"combatants": ["bram", "wolf-1", "wolf-2"],
               "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                            body("wolf-1", [5.0, 0.0, 0.0], "beast"),
                                            body("wolf-2", [5.0, 5.0, 0.0], "beast")])]}),
    );
    let axe = |value: i64| json!({"sides": 12, "value": value});
    let other_hp = |hp: i64| holds("wolf-2", "hp", json!(hp));
    let card = |index: usize, label: &str, value: &str| {
        json!({"subject": "receipt", "path": ["result", "result_card", "summary", index],
               "equals": row(label, json!(value), false)})
    };
    let result = play(json!({
        "id": "mastery-cleave-tile", "description": "One swing, two wolves.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram],
        "rolls": [d20(18), d20(5), d20(2), d20(15), axe(6), d20(14), axe(4), d20(15), axe(2)],
        "steps": [
            step("Two wolves block the path.",
                 vec![sturdy_wolf(), other, hates("wolf-1"), hates("wolf-2"), start],
                 json!([committed(4), wolf_hp(40), other_hp(40)])),
            shoots("attack-melee-strength", json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                card(7, "Extra attack", "Cleave hits Grey Wolf, 4 damage"),
                wolf_hp(31),
                other_hp(36)
            ])),
            shoots("attack-melee-strength", json!([wolf_hp(26), other_hp(36)]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}
