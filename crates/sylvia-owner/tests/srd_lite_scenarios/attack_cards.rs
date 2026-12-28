//! What the player reads of an attack and of a Reaction to a move, by what they can see: an enemy that lets a
//! Reaction go, a creature that isn't on their map, and a character of theirs who is asked.

use super::*;

const UNSEEN_ATTACKER: &str = "An unseen attacker";
const UNSEEN_TARGET: &str = "An unseen target";

/// One row of a card's summary.
fn row(label: &str, value: J, emphasis: bool) -> J {
    json!({"label": label, "value": value, "emphasis": emphasis})
}

/// Part of the card of the `index`th tool result.
fn card(index: usize, part: &str, equals: J) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", part], "equals": equals})
}

/// The wolf's body `x` ft from Neri, on the player's map only when `seen`.
fn at(id: &str, x: f64, seen: bool) -> J {
    let mut stands = body(id, [x, 0.0, 0.0], "beast");
    if !seen {
        stands["metadata"].as_object_mut().unwrap().remove("player");
    }
    stands
}

/// Neri, changed by `neri`, meets `wolves` and acts first. `replies` may open with who is hostile to whom, which
/// is recorded before the fight starts, and they end the fight; `saved` reads the campaign.
fn meets(
    id: &str,
    neri: impl FnOnce(&mut J, &mut J),
    wolves: Vec<J>,
    mut replies: Vec<J>,
    rolls: Vec<J>,
    expect: J,
    saved: impl FnOnce(&Path),
) {
    let (mut bard, mut state) = rift_member(0, "neri", Some("player_character"));
    neri(&mut bard, &mut state);
    let mut order = vec!["neri".to_owned()];
    let mut all = Vec::new();
    for stands in &wolves {
        let mut prepared = wolf();
        prepared["arguments"]["creature_id"] = stands["id"].clone();
        all.push(prepared);
        order.push(stands["id"].as_str().unwrap().to_owned());
    }
    let initiative: Vec<i64> = (0..order.len() as i64).map(|place| 20 - 6 * place).collect();
    let bodies = [vec![body("neri", [0.0, 0.0, 0.0], "humanoid")], wolves].concat();
    let recorded = hostile("", "")["tool"].take();
    let foes = replies.iter().take_while(|reply| reply["tool"] == recorded).count();
    all.extend(replies.drain(..foes));
    all.push(if let [first, second] = order.as_slice() {
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": first, "second_actor": second, "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(bodies)]}),
        )
    } else {
        tool("start_group_combat_encounter", json!({"combatants": order, "combat_scenes": [field(bodies)]}))
    });
    all.extend(replies);
    let rolls = [rolled(20, &initiative), rolls].concat();
    let scenario = json!({
        "id": id, "description": "What the player reads of an attack.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": state}}],
        "participants": [bard], "rolls": rolls, "steps": [step("What happens?", all, expect)]
    });
    let result = play_then(scenario, saved);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri as she is.
fn herself(_: &mut J, _: &mut J) {}

/// The saved result of the one call of `tool` shows no card and names no wolf, and the page isn't sent one
/// either. The Game Master is told `words`.
fn is_private(directory: &Path, tool: &str, words: &str) {
    let mut saved = saved_results(directory, &[tool]);
    assert_eq!(saved.len(), 1, "{tool}: {saved:?}");
    let result = saved[0]["result"].take();
    assert_eq!((&result["result_card"], &result["context"]), (&J::Null, &json!({})), "{result}");
    assert!(result["narrative_directives"].to_string().contains(words), "{result}");
    names_no_wolf(directory, tool);
}

/// Nothing saved or sent of the calls of `tool` has a wolf's name or id in it, apart from what the map told
/// the rules, which no card is drawn from. No saved card has a sum, which would give the wolf's roll.
fn names_no_wolf(directory: &Path, tool: &str) {
    let mut told = the_page_is_sent(directory, tool);
    for told in &mut told {
        let mut sent: J = serde_json::from_str(told).unwrap();
        if let Some(result) = sent["result"].as_object_mut() {
            result.remove("derived_facts");
        }
        *told = sent.to_string();
    }
    for mut saved in saved_results(directory, &[tool]) {
        assert_eq!(saved["result"]["result_card"]["equation"], J::Null, "{tool}");
        for raw in ["spatial_evidence", "derived_facts"] {
            saved["result"].as_object_mut().unwrap().remove(raw);
        }
        told.push(saved["result"].to_string());
    }
    assert!(!told.is_empty(), "{tool}");
    for told in told {
        assert!(!told.to_lowercase().contains("wolf"), "{told}");
    }
}

/// Neri walks 10 ft from the wolf, which strikes or lets her go. She walks on unless she was `bitten`: its bite
/// knocks her down, so the rest of her walk is off.
fn neri_walks_off(strikes: bool, bitten: bool) -> Vec<J> {
    let prepare = json!({
        "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
        "take_reaction": strikes, "attack_modifier": 4, "damage_dice_count": 2, "damage_die_size": "4",
        "damage_modifier": 2, "damage_type": "piercing"});
    let mut replies = vec![
        hostile("wolf-1", "neri"),
        tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-10, 0, 0]})),
        tool("prepare_srd_coordinate_opportunity", prepare),
    ];
    if strikes {
        replies.push(the_opportunity_attack_resolves());
    }
    replies.extend([the_waiting_move(!bitten), ends_the_fight()]);
    replies
}

/// The rest of Neri's walk has the card any walk has, and she is where she was going.
fn walks_on(index: usize) -> Vec<J> {
    let summary = |rest: J| {
        let mut path =
            json!([index, "result", "result", "result_card", "summary"]).as_array().unwrap().clone();
        path.extend(rest.as_array().unwrap().iter().cloned());
        path
    };
    vec![
        card(index, "title", json!("Scene movement")),
        json!({"subject": "tool_results", "path": summary(json!([0])),
               "equals": row("Creature", json!("Neri Vale"), false)}),
        json!({"subject": "tool_results", "path": summary(json!([1, "label"])), "equals": "Distance (feet)"}),
        json!({"subject": "tool_results", "path": summary(json!([2, "label"])),
               "equals": "Movement spent (feet)"}),
        json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"],
               "equals": [-10.0, 0.0, 0.0]}),
    ]
}

/// The wolf may strike as Neri walks off. Nobody asks her player, so no card says that it could, whether it
/// strikes or not. The rest of her walk has the card any walk has.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_enemys_reaction_is_no_card_of_its_own() {
    let prepare = "prepare_srd_coordinate_opportunity";
    meets(
        "reaction-taken",
        herself,
        vec![at("wolf-1", 5.0, true)],
        neri_walks_off(true, false),
        vec![d20(1)],
        json!([vec![no_card(4), card(5, "title", json!("Opportunity Attack"))], walks_on(6)].concat()),
        |directory| is_private(directory, prepare, "Roll it with resolve_opportunity_attack"),
    );
    meets(
        "reaction-let-go",
        herself,
        vec![at("wolf-1", 5.0, true)],
        neri_walks_off(false, false),
        vec![],
        json!([vec![no_card(4)], walks_on(5)].concat()),
        |directory| is_private(directory, prepare, "Do not tell the player that this creature could have"),
    );
}

/// The wolf that strikes as Neri walks off isn't on her player's map. The card of the attack has the outcome
/// and the damage. No name, roll or modifier of the wolf's is on it, or in what is saved.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unseen_creatures_opportunity_attack_has_only_its_outcome_and_damage() {
    let rows = json!([
        row("Outcome", json!("Hit"), true),
        row("Actor", json!(UNSEEN_ATTACKER), false),
        row("Target", json!("Neri Vale"), false),
        row("Damage", json!(3), true)
    ]);
    meets(
        "reaction-unseen",
        herself,
        vec![at("wolf-1", 5.0, false)],
        neri_walks_off(true, true),
        vec![d20(15), json!({"sides": 6, "value": 1})],
        json!([no_card(4), card_summary(5, rows), card(5, "details", json!([]))]),
        |directory| {
            is_private(directory, "prepare_srd_coordinate_opportunity", "the player is shown nothing of it");
            names_no_wolf(directory, "resolve_opportunity_attack");
        },
    );
}

/// The wolf walks off and Neri's player is asked: the card says so, in the words it always had. It is the same
/// card whichever way the Game Master prepares the Reaction.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_character_is_offered_the_reaction() {
    meets(
        "reaction-asked",
        herself,
        vec![at("wolf-1", 5.0, true)],
        vec![
            hostile("neri", "wolf-1"),
            ends_the_turn(),
            wolf_moves_to(45.0),
            reactor_strikes("neri", "dagger"),
            the_opportunity_attack_resolves(),
            the_waiting_move(false),
            ends_the_fight(),
        ],
        vec![d20(1)],
        json!([
            card(5, "title", json!("Opportunity Attack available")),
            card_summary(
                5,
                json!([
                    row("Actor", json!("Neri Vale"), false),
                    row("Target", json!("Wolf"), false),
                    row("Outcome", json!("Reaction offered"), true)
                ])
            )
        ]),
        passes_startup_check,
    );
}

/// A creature that isn't on the map bites Neri, in one step and in two. Each card has the outcome and the
/// damage and nothing else of it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unseen_creatures_bite_has_only_its_outcome_and_damage() {
    let completes = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let bite = vec![d20(15), json!({"sides": 6, "value": 1})];
    let bites = "resolve_adjudicated_creature_attack";
    meets(
        "bite-unseen",
        herself,
        vec![at("wolf-1", 5.0, false)],
        vec![ends_the_turn(), wolf_attacks(json!({})), told(ends_the_fight(), &["against Armor Class 13"])],
        bite.clone(),
        json!([
            card_summary(
                3,
                json!([
                    row("Outcome", json!("Hit"), true),
                    row("Actor", json!(UNSEEN_ATTACKER), false),
                    row("Target", json!("Neri Vale"), false),
                    row("Damage", json!(3), true)
                ])
            ),
            card(3, "details", json!([]))
        ]),
        |directory| names_no_wolf(directory, bites),
    );
    meets(
        "bite-unseen-two-steps",
        herself,
        vec![at("wolf-1", 5.0, false)],
        vec![
            ends_the_turn(),
            wolf_bites(json!({})),
            completes,
            told(ends_the_fight(), &["against Armor Class 13"]),
        ],
        bite,
        json!([
            committed(3),
            card_summary(
                4,
                json!([
                    row("Outcome", json!("Hit"), false),
                    row("Actor", json!(UNSEEN_ATTACKER), false),
                    row("Damage", json!(3), false)
                ])
            ),
            card(4, "details", json!([]))
        ]),
        |directory| names_no_wolf(directory, "complete_srd_pending_action"),
    );
}

/// A creature that isn't on the map bites one that is. Neither is the player's, so there is no card, and the
/// Game Master is told how it went.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_half_seen_between_others_has_no_card() {
    meets(
        "bite-between-wolves",
        herself,
        vec![at("wolf-1", 10.0, false), at("wolf-2", 15.0, true)],
        vec![ends_the_turn(), wolf_attacks(json!({"target": "wolf-2"})), ends_the_fight()],
        vec![d20(15), json!({"sides": 6, "value": 1})],
        json!([no_card(4), holds("wolf-2", "hp", json!(8))]),
        |directory| {
            is_private(directory, "resolve_adjudicated_creature_attack", "The outcome is hit, with 3 damage");
        },
    );
}

/// Neri attacks something she can't place: with her dagger, with her fist, and with a shove, where the other
/// one rolls. Her card keeps her own roll, and has no name, Armor Class or Hit Points of the target, nor its
/// saving throw.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_on_an_unseen_target_says_nothing_of_it() {
    let mut shoves = bard_strikes_unarmed();
    shoves["arguments"]["effect"] = json!("shove_prone");
    shoves["arguments"]["target_save_ability"] = json!("strength");
    let d4 = |value: i64| json!({"sides": 4, "value": value});
    let cases = [
        ("dagger", bard_dagger_attack("resolve_combat_attack", "melee", false), vec![d20(15), d4(3)], true),
        ("fist", bard_strikes_unarmed(), vec![d20(15)], true),
        ("shove", shoves, vec![d20(2)], false),
    ];
    for (name, attack, rolls, rolls_herself) in cases {
        let called = attack["tool"].as_str().unwrap().to_owned();
        meets(
            &format!("unseen-target-{name}"),
            herself,
            vec![at("wolf-1", 5.0, false)],
            vec![attack, told(ends_the_fight(), &["the card says \\\"An unseen target\\\""])],
            rolls,
            json!([committed(2)]),
            |directory| {
                let saved = saved_results(directory, &[&called]);
                let card = &saved[0]["result"]["result_card"];
                let text = card.to_string();
                assert!(text.contains(UNSEEN_TARGET), "{name}: {text}");
                for gone in ["Wolf", "Target AC", "HP lost", "Constitution save"] {
                    assert!(!text.contains(gone), "{name}: {gone} in {text}");
                }
                assert_eq!(card["equation"].is_null(), !rolls_herself, "{name}: {text}");
                assert_eq!(text.contains("D20 results"), rolls_herself, "{name}: {text}");
            },
        );
    }
}

/// Neri strikes as the wolf walks off, and the Game Master doesn't say with which ability. A dagger is a
/// Finesse weapon, so it uses her better one; a quarterstaff uses Strength. An ability the player chose stays.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_finesse_weapon_strikes_back_with_the_better_ability() {
    let cases = [
        ("nimble", "dagger", 8, 18, None, 4),
        ("strong", "dagger", 18, 8, None, 4),
        ("staff", "quarterstaff", 8, 18, None, -1),
        ("chosen", "dagger", 8, 18, Some("strength"), -1),
    ];
    for (name, weapon, strength, dexterity, chosen, ability) in cases {
        let mut strikes = reactor_strikes("neri", weapon);
        if let Some(chosen) = chosen {
            strikes["arguments"]["attack_ability"] = json!(chosen);
        }
        let die = if weapon == "dagger" { 4 } else { 6 };
        meets(
            &format!("finesse-reaction-{name}"),
            |bard, state| {
                bard["data"]["abilities"]["strength"] = json!(strength);
                bard["data"]["abilities"]["dexterity"] = json!(dexterity);
                if weapon == "quarterstaff" {
                    holds_a_quarterstaff(state);
                }
            },
            vec![at("wolf-1", 5.0, true)],
            vec![
                hostile("neri", "wolf-1"),
                ends_the_turn(),
                wolf_moves_to(45.0),
                strikes,
                the_opportunity_attack_resolves(),
                the_waiting_move(false),
                ends_the_fight(),
            ],
            vec![d20(12), json!({"sides": die, "value": 4})],
            json!([
                {"subject": "tool_results", "path": [6, "result", "result", "result_card", "equation", "modifier"],
                 "equals": ability + 2},
                {"subject": "tool_results", "path": [6, "result", "result", "context", "_damage_modifier"],
                 "equals": ability}
            ]),
            |_| (),
        );
    }
}

/// The value of the row `label` on the card of the one move the Game Master finished.
pub(super) fn on_the_finished_moves_card(directory: &Path, label: &str) -> J {
    let mut finished = saved_results(directory, &["complete_srd_coordinate_movement"]);
    assert_eq!(finished.len(), 1, "{finished:?}");
    let mut summary = finished[0]["result"]["result_card"]["summary"].take();
    let row = summary.as_array_mut().unwrap().iter_mut().find(|row| row["label"] == label);
    row.map_or(J::Null, |row| row["value"].take())
}

/// The wolf snaps as Bram jumps out of its reach, and he lands in mud where he was going. The card of the rest
/// of his jump has the row a jump that nobody interrupts has: his Acrobatics check, and whether he falls.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_jump_an_enemy_interrupts_lands_in_mud_with_its_check() {
    let leaps = || [vec![bram_goes(8.0, "long_jump")], the_wolf_snaps(true)].concat();
    let lands = |conditions: J| {
        [
            bram_is_at([8.0, 0.0, 0.0]),
            holds("bram", "conditions", conditions),
            holds("bram", "movement_remaining", json!(22.0)),
        ]
    };
    let falls = vec![
        json!({"kind": "gm_turn", "message": "I leap away.", "replies": leaps(),
               "expect": [asked_for_a_second_chance()]}),
        the_check_stands(lands(json!(["prone"]))),
        json!({"kind": "player_action_response", "automatic": true, "expect": [],
               "replies": [{"kind": "narration", "text": "The mud takes the leap."}]}),
    ];
    let on_his_feet = [(0..4).map(committed).collect(), lands(json!([])).to_vec()].concat();
    let stands = vec![step("I leap away.", leaps(), J::Array(on_his_feet))];
    for (id, steps, rolls, end) in [
        ("falls", falls, vec![d20(1), d20(2), d20(2)], "falls Prone"),
        ("stands", stands, vec![d20(1), d20(19)], "keeps its feet"),
    ] {
        let result = bram_leaps(
            &format!("interrupted-jump-into-mud-{id}"),
            |scene| {
                scene["entities"][1]["position"] = json!([-5, 0, 0]);
                scene["zones"] = mud(1);
            },
            steps,
            rolls,
            |directory| {
                let landing = on_the_finished_moves_card(directory, "Landing");
                let landing = landing.as_str().unwrap_or_default();
                assert!(landing.starts_with("Acrobatics "), "{landing}");
                assert!(landing.ends_with(&format!(" against DC 10: {end}")), "{landing}");
            },
        );
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}
