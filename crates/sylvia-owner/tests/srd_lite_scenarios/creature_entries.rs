//! What a creature's stat block does beyond plain damage, by the rules themselves: a bite that
//! knocks its target down, a breath over a cone, a claw that paralyzes, a trap. Each is one card.

use super::*;

/// A creature like the wolf, called `name`, with `extra` in place of the wolf's own values.
fn creature(id: &str, name: &str, extra: J) -> J {
    let mut prepared = sturdy_wolf();
    prepared["arguments"]["creature_id"] = json!(id);
    prepared["arguments"]["name"] = json!(name);
    prepared["arguments"].as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    prepared
}

/// The bard with `hp` of 40 Hit Points.
fn sturdy_bard(hp: i64) -> (J, J) {
    let (bard, mut state) = rift_member(0, "neri", None);
    state["max_hp"] = json!(40);
    state["hp"] = json!(hp);
    (bard, state)
}

/// A fight on the open field in which the first of `prepared` goes first and `second` second; the
/// others stand where `bodies` puts them. `turn` is what the Game Master calls then, `rolls` the
/// dice after the two for Initiative.
struct Fight {
    id: &'static str,
    prepared: Vec<J>,
    second: &'static str,
    bodies: Vec<J>,
    turn: Vec<J>,
    rolls: Vec<J>,
}

impl Fight {
    /// The first call of the turn, as `tool_results` counts them.
    fn first_call(&self) -> usize {
        self.prepared.len() + 1
    }

    fn play(self, expect: J, saved: impl FnOnce(&Path)) {
        self.play_with(40, vec![], expect, saved);
    }

    /// With the bard at `hp` when the fight starts, and `after` it is over.
    fn play_with(self, hp: i64, after: Vec<J>, expect: J, saved: impl FnOnce(&Path)) {
        let (bard, state) = sturdy_bard(hp);
        let first = self.prepared[0]["arguments"]["creature_id"].clone();
        let mut replies = self.prepared;
        replies.push(tool(
            "start_combat_encounter_entities",
            json!({"first_actor": first, "second_actor": self.second, "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(self.bodies)]}),
        ));
        replies.extend(self.turn);
        replies.push(ends_the_fight());
        replies.extend(after);
        let mut rolls = vec![d20(15), d20(5)];
        rolls.extend(self.rolls);
        let result = play_then(
            json!({
                "id": self.id, "description": "A creature uses what its stat block gives it.", "covers": [],
                "initial_state": [{"key": "entities", "value": {"neri": state}}],
                "participants": [bard], "rolls": rolls, "steps": [step("I stand my ground.", replies, expect)]
            }),
            |directory| {
                passes_startup_check(directory);
                saved(directory);
            },
        );
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Every result card the story shows the player, in order.
fn cards(directory: &Path) -> Vec<J> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut messages = connection
        .prepare(
            "SELECT content_json FROM agent_session_messages WHERE kind = 'canonical_reference' \
             ORDER BY session_id, sequence",
        )
        .unwrap();
    let mut cards = Vec::new();
    for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
        let content: J = serde_json::from_str(&content.unwrap()).unwrap();
        cards.extend(
            content.pointer("/safe_payload/result/result_card").filter(|card| card.is_object()).cloned(),
        );
    }
    cards
}

/// What `card` says beside `label`, in its summary or its details.
fn beside(card: &J, label: &str) -> Option<J> {
    let rows =
        ["summary", "details"].into_iter().flat_map(|part| card[part].as_array().into_iter().flatten());
    rows.filter(|row| row["label"] == label).map(|row| row["value"].clone()).next()
}

/// The values the story's cards have beside `label`.
fn all_beside(directory: &Path, label: &str) -> Vec<J> {
    cards(directory).iter().filter_map(|card| beside(card, label)).collect()
}

const WHAT_IT_DOES: &str = "What the hit does";

fn wolf_and_bard() -> Vec<J> {
    vec![body("wolf-1", [5.0, 0.0, 0.0], "beast"), body("neri", [0.0, 0.0, 0.0], "humanoid")]
}

fn d4(value: i64) -> J {
    json!({"sides": 4, "value": value})
}

fn d8(value: i64) -> J {
    json!({"sides": 8, "value": value})
}

/// The entry `name` of `actor`, on `extra`'s targets.
fn uses(actor: &str, name: &str, extra: J) -> J {
    let mut arguments = json!({"actor_state": actor, "entry": name});
    arguments.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    tool("resolve_srd_creature_effect", arguments)
}

/// A wolf's Bite hits: the target takes the damage and is Prone, on the one card of the attack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_bite_knocks_its_target_down() {
    let fight = Fight {
        id: "wolf-bite-prone",
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({}))],
        rolls: vec![d20(15), d4(1), d4(1)],
    };
    fight.play(
        json!([committed(2), holds("neri", "hp", json!(36)), holds("neri", "conditions", json!(["prone"]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Prone"])]),
    );
}

/// The same bite rolled in two steps, as a fight with Reactions plays it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_bite_in_two_steps_knocks_its_target_down() {
    let fight = Fight {
        id: "wolf-bite-prone-two-steps",
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        ],
        rolls: vec![d20(15), d4(1), d4(1)],
    };
    fight.play(
        json!([
            committed(2),
            committed(3),
            holds("neri", "hp", json!(36)),
            holds("neri", "conditions", json!(["prone"]))
        ]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Prone"])]),
    );
}

/// The Bite takes the legs from a Medium or smaller creature only, and a miss from none.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_bite_leaves_a_large_or_missed_target_standing() {
    let large = Fight {
        id: "wolf-bite-large",
        prepared: vec![wolf(), creature("ox-1", "Old Ox", json!({"size_rank": 3}))],
        second: "ox-1",
        bodies: vec![body("wolf-1", [5.0, 0.0, 0.0], "beast"), body("ox-1", [0.0, 0.0, 0.0], "beast")],
        turn: vec![wolf_attacks(json!({"target": "ox-1"}))],
        rolls: vec![d20(15), d4(1), d4(1)],
    };
    large.play(
        json!([committed(3), holds("ox-1", "hp", json!(36)), holds("ox-1", "conditions", json!([]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]),
    );
    let missed = Fight {
        id: "wolf-bite-missed",
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({}))],
        rolls: vec![d20(2)],
    };
    missed.play(
        json!([committed(2), holds("neri", "hp", json!(40)), holds("neri", "conditions", json!([]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]),
    );
}

/// A creature of the Game Master's own has no stat block to add to its hit.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_without_a_stat_block_adds_nothing_to_its_hit() {
    let fight = Fight {
        id: "own-creature-bite",
        prepared: vec![creature("wolf-1", "Old Grey", json!({}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({}))],
        rolls: vec![d20(15), d4(1), d4(1)],
    };
    fight.play(
        json!([committed(2), holds("neri", "hp", json!(36)), holds("neri", "conditions", json!([]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]),
    );
}

/// A wolf with another beside its target has Advantage; the Game Master asks for none. A stunned
/// one beside it is no help.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_pack_attacks_with_advantage() {
    for (id, conditions, rolls) in [
        ("pack-advantage", json!([]), vec![d20(2), d20(15), d4(1), d4(1)]),
        ("pack-stunned", json!(["stunned", "incapacitated"]), vec![d20(2)]),
    ] {
        let hit = rolls.len() > 1;
        let (bard, state) = sturdy_bard(40);
        let mut scene = wolf_and_bard();
        scene.push(body("wolf-2", [-5.0, 0.0, 0.0], "beast"));
        let mut start = vec![d20(18), d20(10), d20(2)];
        start.extend(rolls);
        let mut replies = vec![
            wolf(),
            creature("wolf-2", "Gray Wolf", json!({"stat_block": "Wolf"})),
            tool(
                "start_group_combat_encounter",
                json!({"combatants": ["wolf-1", "neri", "wolf-2"], "combat_scenes": [field(scene)]}),
            ),
        ];
        for condition in conditions.as_array().unwrap() {
            replies.push(tool(
                "apply_srd_condition",
                json!({"target": "wolf-2", "condition": condition, "source_state_id": "neri",
                       "source_is_magical": false}),
            ));
        }
        let call = replies.len();
        replies.push(wolf_attacks(json!({})));
        replies.push(ends_the_fight());
        let result = play(json!({
            "id": id, "description": "Two wolves of a pack are at the bard.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": start,
            "steps": [step("I stand my ground.", replies, json!([
                committed(call), holds("neri", "hp", json!(if hit { 36 } else { 40 }))]))]
        }));
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// A Ghoul's Bite deals its second type with the first; its Claw paralyzes until the end of the
/// target's next turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_ghoul_bites_with_two_kinds_of_damage_and_its_claw_paralyzes() {
    let ghoul =
        || creature("wolf-1", "Hungry One", json!({"stat_block": "Ghoul", "creature_type": "undead"}));
    let bite = json!({"attack_name": "Bite", "damage_expression": "d6"});
    Fight {
        id: "ghoul-bite",
        prepared: vec![ghoul()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(bite)],
        rolls: vec![d20(15), d6(3), d6(4)],
    }
    .play(json!([committed(2), holds("neri", "hp", json!(31))]), |directory| {
        assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Includes 4 Necrotic"])]);
    });
    let claw = json!({"attack_name": "Claw", "damage_expression": "d4", "damage_type": "slashing"});
    Fight {
        id: "ghoul-claw",
        prepared: vec![ghoul()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(claw.clone()), tool("end_combat_turn", json!({}))],
        rolls: vec![d20(15), d4(1), d20(2)],
    }
    .play(
        json!([
            committed(2),
            committed(3),
            holds("neri", "hp", json!(37)),
            holds("neri", "conditions", json!(["paralyzed", "incapacitated"]))
        ]),
        |directory| {
            let told = &all_beside(directory, WHAT_IT_DOES)[0];
            assert_eq!(told[0], "Failed the save", "{told}");
            assert!(told[1].as_str().unwrap().starts_with("Paralyzed"), "{told}");
        },
    );
    Fight {
        id: "ghoul-claw-ends",
        prepared: vec![ghoul()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            wolf_attacks(claw),
            tool("end_combat_turn", json!({})),
            tool("end_combat_turn", json!({})),
        ],
        rolls: vec![d20(15), d4(1), d20(2)],
    }
    .play(json!([committed(4), holds("neri", "conditions", json!([]))]), |_| {});
}

fn hound() -> J {
    creature("hound-1", "Cinder", json!({"stat_block": "Hell Hound", "creature_type": "fiend"}))
}

fn breathes() -> J {
    uses("hound-1", "Fire Breath", json!({"direction": [-1, 0]}))
}

/// A hidden creature stands in the Hell Hound's cone beside the bard. The breath burns both, and
/// nothing the page is sent names the hidden one or counts it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_breath_burns_a_cone_and_never_tells_of_a_hidden_creature_in_it() {
    let mut lurker = body("lurker-1", [-5.0, 5.0, 0.0], "beast");
    lurker["metadata"].as_object_mut().unwrap().remove("player");
    let fight = Fight {
        id: "hound-breath",
        prepared: vec![hound(), creature("lurker-1", "Velvet Lurker", json!({}))],
        second: "neri",
        bodies: vec![
            body("hound-1", [5.0, 0.0, 0.0], "fiend"),
            body("neri", [0.0, 0.0, 0.0], "humanoid"),
            lurker,
        ],
        turn: vec![breathes()],
        rolls: vec![d6(1), d6(2), d6(3), d6(4), d6(5), d20(2), d20(17)],
    };
    let call = fight.first_call();
    fight.play(
        json!([committed(call), holds("neri", "hp", json!(25)), holds("lurker-1", "hp", json!(33))]),
        |directory| {
            let breath = cards(directory).into_iter().find(|card| card["title"] == "Fire Breath").unwrap();
            assert_eq!(beside(&breath, "Neri Vale"), Some(json!(["Failed the save", "15 Fire damage"])));
            assert_eq!(breath["summary"].as_array().unwrap().len(), 1, "{breath}");
            let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
            let mut messages = connection
                .prepare("SELECT content_json FROM agent_session_messages WHERE kind = 'canonical_reference'")
                .unwrap();
            for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
                let content: J = serde_json::from_str(&content.unwrap()).unwrap();
                let page = content["safe_payload"].to_string();
                assert!(!page.to_lowercase().contains("lurker"), "{page}");
            }
        },
    );
}

/// The breath is spent until a 5 or 6 brings it back at the start of the hound's turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spent_breath_waits_for_its_recharge() {
    let round = [tool("end_combat_turn", json!({})), tool("end_combat_turn", json!({}))];
    let mut turn = vec![breathes()];
    turn.extend(round.clone());
    turn.push(breathes());
    turn.extend(round);
    turn.push(breathes());
    let burned = |die: i64| [d6(1), d6(1), d6(1), d6(1), d6(1), d20(die)];
    let mut rolls = Vec::from(burned(2));
    rolls.push(d6(4));
    rolls.push(d6(5));
    rolls.extend(burned(2));
    let fight = Fight {
        id: "hound-recharge",
        prepared: vec![hound()],
        second: "neri",
        bodies: vec![body("hound-1", [5.0, 0.0, 0.0], "fiend"), body("neri", [0.0, 0.0, 0.0], "humanoid")],
        turn,
        rolls,
    };
    fight.play(
        json!([
            committed(2),
            refused(5, "This entry hasn't recharged yet. Choose another of the creature's actions."),
            committed(8),
            holds("neri", "hp", json!(30))
        ]),
        |_| {},
    );
}

/// An entry the rules can't carry out is refused, and so is one the stat block doesn't have.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_entry_that_is_not_built_is_refused() {
    let fight = Fight {
        id: "spider-web",
        prepared: vec![creature("wolf-1", "Spinner", json!({"stat_block": "Giant Spider"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            uses("wolf-1", "Web", json!({"targets": ["neri"]})),
            uses("wolf-1", "Howl", json!({"targets": ["neri"]})),
        ],
        rolls: vec![],
    };
    fight.play(
        json!([
            refused(
                2,
                "The rules can't carry this out yet. Choose another of its actions and don't narrate this one's effect."
            ),
            refused(
                3,
                "This creature's stat block has no entry of that name. Give 'entry' as the book prints it, or give 'effect' for a creature of your own."
            ),
            holds("neri", "conditions", json!([]))
        ]),
        |_| {},
    );
}

/// A lion's Roar frightens until the start of the lion's next turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_roar_frightens_until_the_lions_next_turn() {
    for (id, turns, conditions) in [("lion-roar", 1, json!(["frightened"])), ("lion-roar-ends", 2, json!([]))]
    {
        let mut turn = vec![uses("wolf-1", "Roar", json!({"targets": ["neri"]}))];
        turn.extend((0..turns).map(|_| tool("end_combat_turn", json!({}))));
        let fight = Fight {
            id,
            prepared: vec![creature("wolf-1", "Mane", json!({"stat_block": "Lion", "size_rank": 3}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn,
            rolls: vec![d20(2)],
        };
        fight.play(json!([committed(2), holds("neri", "conditions", conditions)]), |_| {});
    }
}

/// A trap needs no creature: the Game Master gives what it does. The bard fails, takes both kinds
/// of damage and is Poisoned; a skeleton can't be.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_trap_hurts_and_poisons_and_a_skeleton_is_immune() {
    let (bard, state) = sturdy_bard(40);
    let darts = tool(
        "resolve_srd_creature_effect",
        json!({"entry": "Poison Darts", "targets": ["neri", "bones-1"], "effect": [{
            "cost": "none", "save_ability": "constitution", "save_dc": 12, "half_on_success": true,
            "damage": [{"dice": "d4", "damage_type": "piercing"}, {"dice": "2d6", "damage_type": "poison"}],
            "condition": "poisoned", "condition_ends": "one_hour"}]}),
    );
    let bones = creature("bones-1", "Bones", json!({"stat_block": "Skeleton", "creature_type": "undead"}));
    let result = play_then(
        json!({
            "id": "trap-darts", "description": "A trap goes off outside a fight.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": [d4(2), d6(3), d6(4), d20(3), d20(3)],
            "steps": [step("I open the chest.", vec![bones, darts], json!([
                committed(1),
                holds("neri", "hp", json!(31)),
                holds("neri", "conditions", json!(["poisoned"])),
                holds("bones-1", "conditions", json!([]))]))]
        }),
        |directory| {
            passes_startup_check(directory);
            let trap = cards(directory).into_iter().find(|card| card["title"] == "Poison Darts").unwrap();
            let neri = beside(&trap, "Neri Vale").unwrap();
            assert_eq!(neri[0], "Failed the save", "{neri}");
            assert_eq!(neri[1], "2 Piercing damage", "{neri}");
            assert_eq!(neri[2], "7 Poison damage", "{neri}");
            assert!(neri[3].as_str().unwrap().starts_with("Poisoned"), "{neri}");
            assert!(beside(&trap, "Bones").unwrap().to_string().contains("Immune to Poisoned"), "{trap}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Wight's Life Drain lowers the Hit Point maximum by the damage it deals.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn life_drain_lowers_the_hit_point_maximum() {
    let fight = Fight {
        id: "wight-life-drain",
        prepared: vec![creature(
            "wolf-1",
            "Barrow Lord",
            json!({"stat_block": "Wight", "creature_type": "undead"}),
        )],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![uses("wolf-1", "Life Drain", json!({"targets": ["neri"]}))],
        rolls: vec![d8(4), d20(2)],
    };
    fight.play(
        json!([committed(2), holds("neri", "hp", json!(34)), holds("neri", "max_hp", json!(34))]),
        |_| {},
    );
}

/// The Game Master's own words for a trap are text on its card, and its numbers stay in bounds.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_traps_name_is_text_and_its_numbers_are_bounded() {
    let (bard, state) = sturdy_bard(40);
    let trap = |name: &str, dc: i64, dice: &str| {
        tool(
            "resolve_srd_creature_effect",
            json!({"entry": name, "targets": ["neri"], "effect": [{
                "cost": "none", "save_ability": "dexterity", "save_dc": dc,
                "damage": [{"dice": dice, "damage_type": "fire"}]}]}),
        )
    };
    let named = "<b>Flame</b> _jet_";
    let result = play_then(
        json!({
            "id": "trap-words", "description": "A trap's own words and numbers.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": [d6(3), d20(2)],
            "steps": [step("I open the chest.", vec![
                trap("Flame", 99, "d6"), trap("Flame", 12, "99d99"), trap(named, 12, "d6")], json!([
                {"subject": "tool_results", "path": [0, "ok"], "equals": false},
                {"subject": "tool_results", "path": [1, "ok"], "equals": false},
                committed(2),
                holds("neri", "hp", json!(37))]))]
        }),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(cards(directory)[0]["title"], named);
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Blood Hawk's Beak bites deeper into a target that is Bloodied, not when the hawk is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_blood_hawk_hurts_a_bloodied_target_more() {
    for (id, hp, roll, left) in [("hawk-bloodied", 20, d8(5), 13), ("hawk-hurt", 21, d4(1), 18)] {
        let fight = Fight {
            id,
            prepared: vec![creature("wolf-1", "Red Wing", json!({"stat_block": "Blood Hawk"}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn: vec![wolf_attacks(json!({"attack_name": "Beak", "damage_expression": "d4"}))],
            rolls: vec![d20(15), roll],
        };
        fight.play_with(hp, vec![], json!([committed(2), holds("neri", "hp", json!(left))]), |_| {});
    }
}

/// A Death Dog's poison outlasts the fight; each Long Rest ends with a save against it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_long_rest_brings_a_save_against_a_death_dogs_poison() {
    for (id, save, conditions, told) in [
        ("dog-poison-stays", 2, json!(["poisoned"]), "Still Poisoned"),
        ("dog-poison-ends", 20, json!([]), "No longer Poisoned"),
    ] {
        let fight = Fight {
            id,
            prepared: vec![creature("wolf-1", "Two-Heads", json!({"stat_block": "Death Dog"}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn: vec![wolf_attacks(json!({"attack_name": "Bite", "damage_expression": "d4"}))],
            rolls: vec![d20(15), d4(1), d20(2), d20(save)],
        };
        let rest = tool("take_srd_party_rest", json!({"kind": "long", "members": ["neri"]}));
        fight.play_with(
            40,
            vec![rest],
            json!([committed(2), committed(4), holds("neri", "conditions", conditions)]),
            |directory| {
                let cards = serde_json::to_string(&cards(directory)).unwrap();
                assert!(cards.contains(told), "{cards}");
            },
        );
    }
}

/// A Chuul's tentacles paralyze only while their poison lasts: the save that ends it frees the target.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_chuuls_target_can_move_once_the_poison_ends() {
    let pincer = json!({"attack_name": "Pincer", "damage_expression": "d10", "damage_type": "bludgeoning"});
    let fight = |id, save| Fight {
        id,
        prepared: vec![creature(
            "wolf-1",
            "Mud Claw",
            json!({"stat_block": "Chuul", "creature_type": "aberration"}),
        )],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            wolf_attacks(pincer.clone()),
            ends_the_turn(),
            ends_the_turn(),
            uses("wolf-1", "Paralyzing Tentacles", json!({"targets": ["neri"]})),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolls: vec![d20(15), json!({"sides": 10, "value": 1}), d20(2), d20(save)],
    };
    let told = |conditions: J| json!([committed(5), committed(7), holds("neri", "conditions", conditions)]);
    fight("chuul-poison-ends", 20).play(told(json!(["grappled"])), |_| {});
    fight("chuul-poison-stays", 2)
        .play(told(json!(["grappled", "poisoned", "paralyzed", "incapacitated"])), |_| {});
}

/// The fear a Nalfeshnee spreads ends when its target is hurt.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn damage_ends_the_fear_of_a_nalfeshnee() {
    let d10 = || json!({"sides": 10, "value": 1});
    let rend = json!({"attack_name": "Rend", "damage_expression": "2d10", "damage_type": "slashing"});
    let fight = |id, turn, more: Vec<J>| Fight {
        id,
        prepared: vec![creature(
            "wolf-1",
            "Old Dread",
            json!({"stat_block": "Nalfeshnee", "creature_type": "fiend"}),
        )],
        second: "neri",
        bodies: wolf_and_bard(),
        turn,
        rolls: std::iter::repeat_with(|| d6(1)).take(8).chain([d20(2)]).chain(more).collect(),
    };
    let nimbus = || uses("wolf-1", "Horror Nimbus", json!({}));
    fight("nimbus-frightens", vec![nimbus()], vec![])
        .play(json!([committed(2), holds("neri", "conditions", json!(["frightened"]))]), |_| {});
    fight("nimbus-hurt", vec![nimbus(), wolf_attacks(rend)], vec![d20(15), d10(), d10(), d10(), d10()]).play(
        json!([
            committed(2),
            committed(3),
            holds("neri", "hp", json!(26)),
            holds("neri", "conditions", json!([]))
        ]),
        |_| {},
    );
}
