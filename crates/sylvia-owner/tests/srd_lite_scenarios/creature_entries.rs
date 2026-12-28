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

/// The bard with 40 Hit Points, and `start` in place of its own values.
fn sturdy_bard(start: &J) -> (J, J) {
    let (bard, mut state) = rift_member(0, "neri", None);
    state["max_hp"] = json!(40);
    state["hp"] = json!(40);
    state.as_object_mut().unwrap().extend(start.as_object().unwrap().clone());
    (bard, state)
}

/// A fight on the open field in which the first of `prepared` goes first and `second` second; the
/// others stand where `bodies` puts them. `turn` is what the Game Master calls then, `rolls` the
/// dice after the two for Initiative.
struct Fight {
    id: String,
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

    /// With the fight still going on at the end, on the bard's own turn, so that whoever is Prone still
    /// is: once it is over, there is time to stand up.
    fn play_on(mut self, expect: J, saved: impl FnOnce(&Path)) {
        self.turn.push(ends_the_turn());
        let result = self.result(&json!({"hp": 40}), vec![], expect, false, saved);
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }

    /// With the bard at `hp` when the fight starts, and `after` it is over.
    fn play_with(self, hp: i64, after: Vec<J>, expect: J, saved: impl FnOnce(&Path)) {
        let result = self.result(&json!({"hp": hp}), after, expect, true, saved);
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }

    /// The turn waits for the player, who says `message`; `calls` answer it.
    fn then(self, message: &str, calls: Vec<J>, expect: J, saved: impl FnOnce(&Path)) {
        let mut scenario = self.scenario(&json!({"hp": 40}), vec![], json!([]), false);
        scenario["steps"].as_array_mut().unwrap().push(step(message, calls, expect));
        let result = play_then(scenario, |directory| {
            passes_startup_check(directory);
            saved(directory);
        });
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }

    fn result(self, start: &J, after: Vec<J>, expect: J, ends: bool, saved: impl FnOnce(&Path)) -> JsonMap {
        play_then(self.scenario(start, after, expect, ends), |directory| {
            passes_startup_check(directory);
            saved(directory);
        })
    }

    fn scenario(self, start: &J, after: Vec<J>, expect: J, ends: bool) -> J {
        let (bard, state) = sturdy_bard(start);
        let first = self.prepared[0]["arguments"]["creature_id"].clone();
        let mut replies = self.prepared;
        replies.push(tool(
            "start_combat_encounter_entities",
            json!({"first_actor": first, "second_actor": self.second, "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(self.bodies)]}),
        ));
        replies.extend(self.turn);
        if ends {
            replies.push(ends_the_fight());
        }
        replies.extend(after);
        let mut rolls = vec![d20(15), d20(5)];
        rolls.extend(self.rolls);
        json!({
            "id": self.id, "description": "A creature uses what its stat block gives it.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": rolls, "steps": by_rounds("I stand my ground.", replies, expect)
        })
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

/// Every line the rules wrote for the Game Master alone, as the Game Master was sent it.
fn heard(directory: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut messages = connection
        .prepare("SELECT content_json FROM agent_session_messages ORDER BY session_id, sequence")
        .unwrap();
    let mut lines = Vec::new();
    for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
        let content: J = serde_json::from_str(&content.unwrap()).unwrap();
        for sent in rows(&content["results"]) {
            let Some(sent) = sent["content"].as_str() else { continue };
            let sent: J = serde_json::from_str(sent).unwrap();
            for line in rows(&sent["result"]["narrative_directives"]) {
                lines.push(line["text"].as_str().unwrap().to_owned());
            }
        }
    }
    lines
}

/// Those of them that hold `words`.
fn heard_of(directory: &Path, words: &str) -> Vec<String> {
    heard(directory).into_iter().filter(|line| line.contains(words)).collect()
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
        id: "wolf-bite-prone".into(),
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({"damage_expression": "d6"}))],
        rolls: vec![d20(15), d6(2)],
    };
    fight.play_on(
        json!([committed(2), holds("neri", "hp", json!(36)), holds("neri", "conditions", json!(["prone"]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Prone"])]),
    );
}

/// The same bite rolled in two steps, as a fight with Reactions plays it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_bite_in_two_steps_knocks_its_target_down() {
    let fight = Fight {
        id: "wolf-bite-prone-two-steps".into(),
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            wolf_bites(json!({"damage_expression": "d6"})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        ],
        rolls: vec![d20(15), d6(2)],
    };
    fight.play_on(
        json!([
            committed(2),
            committed(3),
            holds("neri", "hp", json!(36)),
            holds("neri", "conditions", json!(["prone"]))
        ]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Prone"])]),
    );
}

/// A Hill Giant's club rolls the three dice the book gives it, in one call and in two steps.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hill_giants_club_rolls_three_dice_and_knocks_its_target_down() {
    let club = json!({
        "attack_name": "Tree Club", "attack_modifier": 8,
        "damage_expression": "3d8", "damage_modifier": 5, "damage_type": "bludgeoning"
    });
    let two_steps = vec![
        wolf_bites(club.clone()),
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
    ];
    for (id, turn) in [("giant-club", vec![wolf_attacks(club)]), ("giant-club-two-steps", two_steps)] {
        let giant = json!({"stat_block": "Hill Giant", "creature_type": "giant"});
        let steps = turn.len();
        Fight {
            id: id.into(),
            prepared: vec![creature("wolf-1", "The Tall One", giant)],
            second: "neri",
            bodies: wolf_and_bard(),
            turn,
            rolls: vec![d20(12), d8(2), d8(3), d8(4)],
        }
        .play_on(
            json!([
                committed(1 + steps),
                holds("neri", "hp", json!(26)),
                holds("neri", "conditions", json!(["prone"]))
            ]),
            |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Prone"])]),
        );
    }
}

/// The Bite takes the legs from a Medium or smaller creature only, and a miss from none.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_bite_leaves_a_large_or_missed_target_standing() {
    let large = Fight {
        id: "wolf-bite-large".into(),
        prepared: vec![wolf(), creature("ox-1", "Old Ox", json!({"size_rank": 3}))],
        second: "ox-1",
        bodies: vec![body("wolf-1", [5.0, 0.0, 0.0], "beast"), body("ox-1", [0.0, 0.0, 0.0], "beast")],
        turn: vec![wolf_attacks(json!({"target": "ox-1"}))],
        rolls: vec![d20(15), d6(2)],
    };
    large.play(
        json!([committed(3), holds("ox-1", "hp", json!(36)), holds("ox-1", "conditions", json!([]))]),
        |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]),
    );
    let missed = Fight {
        id: "wolf-bite-missed".into(),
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
        id: "own-creature-bite".into(),
        prepared: vec![creature("wolf-1", "Old Grey", json!({}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({}))],
        rolls: vec![d20(15), d6(2)],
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
    for (id, stunned, rolls) in [
        ("pack-advantage", false, vec![d20(2), d20(15), d6(2)]),
        ("pack-stunned", true, vec![d20(2), d20(2)]),
    ] {
        let hit = !stunned;
        let (bard, state) = sturdy_bard(&json!({}));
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
        if stunned {
            replies.push(tool(
                "resolve_srd_creature_effect",
                json!({"entry": "Falling Rock", "targets": ["wolf-2"], "effect": [{
                    "cost": "none", "save_ability": "constitution", "save_dc": 30, "condition": "stunned",
                    "condition_ends": "one_minute"}]}),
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
        id: "ghoul-bite".into(),
        prepared: vec![ghoul()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(bite)],
        rolls: vec![d20(15), d6(4), d6(3)],
    }
    .play(json!([committed(2), holds("neri", "hp", json!(31))]), |directory| {
        assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Includes 4 Necrotic"])]);
    });
    let claw = json!({"attack_name": "Claw", "damage_expression": "d4", "damage_type": "slashing"});
    Fight {
        id: "ghoul-claw".into(),
        prepared: vec![ghoul()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(claw.clone())],
        rolls: vec![d20(15), d4(1), d20(2)],
    }
    .play(
        json!([
            committed(2),
            holds("neri", "hp", json!(37)),
            holds("neri", "conditions", json!(["paralyzed"]))
        ]),
        |directory| {
            let told = &all_beside(directory, WHAT_IT_DOES)[0];
            assert_eq!(told[0], "Failed the save", "{told}");
            assert!(told[1].as_str().unwrap().starts_with("Paralyzed"), "{told}");
        },
    );
    Fight {
        id: "ghoul-claw-ends".into(),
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

/// The numbers of a book creature's attack are the book's, whatever the Game Master sends, and it is
/// told so once. The name may be written small. The right numbers bring no note.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_book_attack_has_the_books_own_numbers() {
    let told = |times: usize| {
        move |directory: &Path| {
            let line = "The stat block's own numbers were used for this attack, not the ones given.";
            assert_eq!(heard_of(directory, "own numbers"), vec![line; times]);
        }
    };
    let wrong = json!({"attack_name": "bite", "attack_modifier": 9, "damage_expression": "2d12",
                       "damage_modifier": 7, "damage_type": "fire", "normal_range": 30, "long_range": 60});
    let fight = |id: &str, turn| Fight {
        id: id.into(),
        prepared: vec![wolf()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn,
        rolls: vec![d20(9), d6(2)],
    };
    // 9 + 4 is just the bard's Armor Class.
    let hurt = || [holds("neri", "hp", json!(36)), holds("neri", "conditions", json!(["prone"]))];
    let complete = || tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let expect = |mut first: Vec<J>| {
        first.extend(hurt());
        json!(first)
    };
    fight("book-numbers", vec![wolf_attacks(wrong.clone())]).play_on(expect(vec![committed(2)]), told(1));
    fight("book-numbers-two-steps", vec![wolf_bites(wrong), complete()])
        .play_on(expect(vec![committed(2), committed(3)]), told(1));
    fight("book-numbers-given", vec![wolf_attacks(json!({"damage_expression": "d6"}))])
        .play_on(expect(vec![committed(2)]), told(0));
}

/// An attack the stat block doesn't have is the Game Master's. A name that could be more than one of
/// the creature's own is refused with their names, and so is one that only holds such a name.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_of_its_own_keeps_the_numbers_given() {
    let fight = |id: &str, prepared, name: &str, rolls| Fight {
        id: id.into(),
        prepared: vec![prepared],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(json!({"attack_name": name, "damage_type": "fire"}))],
        rolls,
    };
    fight("own-attack", wolf(), "Ember Lash", vec![d20(15), d6(2)]).play(
        json!([committed(2), holds("neri", "hp", json!(36)), holds("neri", "conditions", json!([]))]),
        |_| {},
    );
    let ghoul = creature("wolf-1", "Hungry One", json!({"stat_block": "Ghoul", "creature_type": "undead"}));
    fight("two-attacks-named", ghoul, "Bite and Claw", vec![]).play(
        json!([refused(
            2,
            "This creature's attacks are Bite, Claw. Give 'attack_name' as one of them, or a name with none of \
             them in it for an attack of the creature's own."
        )]),
        |_| {},
    );
    fight("one-attack-half-named", wolf(), "Flaming Bite", vec![]).play(
        json!([refused(
            2,
            "This creature's attacks are Bite. Give 'attack_name' as one of them, or a name with none of them \
             in it for an attack of the creature's own."
        )]),
        |_| {},
    );
}

/// A Hill Giant reaches ten feet with its club though the Game Master says five, and a creature that
/// reaches five doesn't reach ten though the Game Master says so.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_book_attack_reaches_as_far_as_the_book_says() {
    let ten_feet_away =
        || vec![body("wolf-1", [15.0, 0.0, 0.0], "giant"), body("neri", [0.0, 0.0, 0.0], "humanoid")];
    let giant = creature("wolf-1", "Big Tam", json!({"stat_block": "Hill Giant", "creature_type": "giant"}));
    Fight {
        id: "book-reach".into(),
        prepared: vec![giant],
        second: "neri",
        bodies: ten_feet_away(),
        turn: vec![wolf_attacks(json!({"attack_name": "Tree Club"}))],
        rolls: vec![d20(15), d8(1), d8(1), d8(1)],
    }
    .play(json!([committed(2), holds("neri", "hp", json!(32))]), |_| {});
    Fight {
        id: "book-reach-short".into(),
        prepared: vec![wolf()],
        second: "neri",
        bodies: ten_feet_away(),
        turn: vec![wolf_attacks(json!({"normal_range": 10, "long_range": 10}))],
        rolls: vec![],
    }
    .play(
        json!([
            refused(2, "The target must be within this attack's declared reach or range."),
            holds("neri", "hp", json!(40))
        ]),
        |_| {},
    );
}

/// The bard, whose turn it is, steps out of `creature`'s reach, and it takes its Opportunity Attack
/// with `weapon` and no numbers. The bard ends their own turn after it, and the creature Dodges.
/// A move that the hit makes impossible (`held`) is over by itself; any other is ended first.
fn the_bard_steps_away(id: &str, creature: J, weapon: J, rolls: Vec<J>, then: Vec<J>, does: J, held: bool) {
    let (bard, state) = sturdy_bard(&json!({"hp": 40}));
    let mut prepare = json!({
        "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
        "take_reaction": true});
    prepare.as_object_mut().unwrap().extend(weapon.as_object().unwrap().clone());
    let mut replies = vec![
        tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-15, 0, 0]})),
        tool("prepare_srd_coordinate_opportunity", prepare),
        tool(
            "resolve_opportunity_attack",
            json!({
                        "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                        "disadvantage": false}),
        ),
        ends_the_turn(),
        wolf_takes("take_dodge_action", json!({})),
        ends_the_turn(),
    ];
    if !held {
        replies.insert(3, tool("complete_srd_coordinate_movement", json!({"continue_movement": false})));
    }
    let mut expect = (0..4).map(committed).collect::<Vec<_>>();
    expect.extend(then);
    let result = play_then(
        json!({
            "id": id, "description": "The bard steps away from a creature.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": ([vec![d20(15), d20(5), d20(15)], rolls].concat()),
            "steps": [
                step("I face it.", vec![
                    creature,
                    hostile("wolf-1", "neri"),
                    tool("start_combat_encounter_entities", json!({
                        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                        "second_surprised": false, "tie_winner": "first",
                        "combat_scenes": [field(wolf_and_bard())]})),
                ], json!([committed(2)])),
                step("I step back from it.", replies, expect.into())
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(all_beside(directory, WHAT_IT_DOES), [does]);
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wolf's Opportunity Attack needs no numbers: its one melee attack is the book's, and its bite
/// knocks the bard down as on its own turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolfs_opportunity_attack_is_its_own_bite() {
    let then = vec![holds("neri", "hp", json!(36)), holds("neri", "conditions", json!(["prone"]))];
    the_bard_steps_away("book-opportunity", wolf(), json!({}), vec![d6(2)], then, json!(["Prone"]), false);
}

/// An Otyugh's Bite and Tentacle have the same numbers. The Opportunity Attack does what the one
/// named does: the Tentacle grapples, and only the Bite poisons.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_otyughs_opportunity_attack_is_the_one_named() {
    let otyugh = creature("wolf-1", "Mirelurker", json!({"stat_block": "Otyugh"}));
    let then = vec![holds("neri", "hp", json!(30)), holds("neri", "conditions", json!(["grappled"]))];
    let named = json!({"weapon": "Tentacle"});
    the_bard_steps_away(
        "book-opportunity-named",
        otyugh,
        named,
        vec![d8(3), d8(4)],
        then,
        json!(["Grappled (escape DC 13)"]),
        true,
    );
}

/// A Flying Snake's bite always deals 1 Piercing damage, and rolls its poison beside it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_flying_snakes_bite_adds_its_poison_to_a_fixed_1() {
    let bite = json!({"attack_name": "Bite", "damage_expression": "fixed-1", "damage_modifier": 0});
    let fight = |id: &str, turn| Fight {
        id: id.into(),
        prepared: vec![creature("wolf-1", "Ribbon", json!({"stat_block": "Flying Snake"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn,
        rolls: vec![d20(15), d4(3), d4(4)],
    };
    fight("snake-bite", vec![wolf_attacks(bite.clone())])
        .play(json!([committed(2), holds("neri", "hp", json!(32))]), |directory| {
            assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Includes 7 Poison"])])
        });
    let complete = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    fight("snake-bite-two-steps", vec![wolf_bites(bite), complete])
        .play(json!([committed(2), committed(3), holds("neri", "hp", json!(32))]), |directory| {
            assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Includes 7 Poison"])])
        });
}

/// A Satyr's hooves push a Medium target 10 feet straight away on the Combat map, and leave a Large
/// one where it stands.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_satyrs_hooves_push_their_target_away_on_the_map() {
    let hooves = json!({"attack_name": "Hooves", "attack_modifier": 5, "damage_expression": "d4",
                        "damage_modifier": 3, "damage_type": "bludgeoning"});
    let satyr = || creature("wolf-1", "Old Reed", json!({"stat_block": "Satyr", "creature_type": "fey"}));
    Fight {
        id: "satyr-pushes".into(),
        prepared: vec![satyr()],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![wolf_attacks(hooves.clone())],
        rolls: vec![d20(15), d4(2)],
    }
    .play(json!([committed(2), holds("neri", "hp", json!(35))]), |directory| {
        assert_eq!(all_beside(directory, WHAT_IT_DOES), [json!(["Pushed 10 feet away"])]);
        assert_eq!(bard_position(directory), [-10.0, 0.0, 0.0]);
    });
    let mut at_a_horse = hooves;
    at_a_horse["target"] = json!("horse-1");
    let mut bodies = wolf_and_bard();
    bodies[1]["position"] = json!([0.0, 30.0, 0.0]);
    bodies.push(body("horse-1", [0.0, 0.0, 0.0], "beast"));
    Fight {
        id: "satyr-cannot-push-a-large-one".into(),
        prepared: vec![satyr(), creature("horse-1", "Barley", json!({"size_rank": 3}))],
        second: "horse-1",
        bodies,
        turn: vec![wolf_attacks(at_a_horse)],
        rolls: vec![d20(15), d4(2)],
    }
    .play(json!([committed(3), holds("horse-1", "hp", json!(35))]), |directory| {
        assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]);
    });
}

/// A breath that pushes 30 feet carries its target as far as the map goes, and lays it down.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_long_push_goes_as_far_as_the_way_is_free() {
    let mut bodies = wolf_and_bard();
    bodies[0]["position"] = json!([-40.0, 0.0, 0.0]);
    bodies[1]["position"] = json!([-45.0, 0.0, 0.0]);
    let dragon = json!({"stat_block": "Bronze Dragon Wyrmling", "creature_type": "dragon"});
    Fight {
        id: "breath-pushes-to-the-edge".into(),
        prepared: vec![creature("wolf-1", "Old Bell", dragon)],
        second: "neri",
        bodies,
        turn: vec![uses("wolf-1", "Repulsion Breath", json!({"direction": [-1, 0]}))],
        rolls: vec![d20(2)],
    }
    .play_on(
        json!([committed(2), holds("neri", "hp", json!(40)), holds("neri", "conditions", json!(["prone"]))]),
        |directory| {
            let position = bard_position(directory);
            let feet = -45.0 - position[0];
            assert!((10.0..=15.0).contains(&feet), "{position:?}");
            let cards = serde_json::to_string(&cards(directory)).unwrap();
            assert!(cards.contains(&format!("Pushed {feet} feet away")), "{cards}");
        },
    );
}

fn hound() -> J {
    creature("hound-1", "Cinder", json!({"stat_block": "Hell Hound", "creature_type": "fiend"}))
}

fn breathes() -> J {
    uses("hound-1", "Fire Breath", json!({"direction": [-1, 0]}))
}

/// A hidden creature stands in the Hell Hound's cone beside the bard. The breath burns both, and
/// nothing the page is sent of it names the hidden one or counts it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_breath_burns_a_cone_and_never_tells_of_a_hidden_creature_in_it() {
    let mut lurker = body("lurker-1", [-5.0, 5.0, 0.0], "beast");
    lurker["metadata"].as_object_mut().unwrap().remove("player");
    let fight = Fight {
        id: "hound-breath".into(),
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
            let mut records = 0;
            for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
                let content: J = serde_json::from_str(&content.unwrap()).unwrap();
                let sent = &content["safe_payload"];
                if [&sent["tool_name"], &sent["result"]["tool"]]
                    .contains(&&json!("resolve_srd_creature_effect"))
                {
                    records += 1;
                    let page = sylvia_commands::owner_json::json_value(sent).unwrap().to_string();
                    assert!(!page.to_lowercase().contains("lurker"), "{page}");
                }
            }
            assert_eq!(records, 2, "the breath's call and its result");
        },
    );
}

/// A Boar charges by the ground it covers: twenty feet of movement spent on standing up, or on
/// crawling ten feet, are no charge.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_boar_that_stands_up_or_crawls_has_not_charged() {
    let boar = || creature("wolf-1", "Old Tusker", json!({"stat_block": "Boar"}));
    let gore = || {
        wolf_attacks(json!({"attack_name": "Gore", "attack_modifier": 3, "damage_expression": "d6",
                            "damage_modifier": 1, "damage_type": "piercing"}))
    };
    let from =
        |x: f64| vec![body("wolf-1", [x, 0.0, 0.0], "beast"), body("neri", [0.0, 0.0, 0.0], "humanoid")];
    let stands = vec![takes_a_stance("wolf-1", "prone"), takes_a_stance("wolf-1", "standing"), gore()];
    let crawls = vec![takes_a_stance("wolf-1", "prone"), wolf_moves_to(5.0), gore()];
    for (id, bodies, turn, attack) in [
        ("boar-stands-up", from(5.0), stands, vec![d20(18)]),
        ("boar-crawls", from(15.0), crawls, vec![d20(18), d20(18)]),
    ] {
        let mut rolls = attack;
        // The charge's own die is thrown whether or not it counts.
        rolls.extend([d6(6), d6(2)]);
        Fight { id: id.into(), prepared: vec![boar()], second: "neri", bodies, turn, rolls }.play(
            json!([committed(4), holds("neri", "hp", json!(33)), holds("neri", "conditions", json!([]))]),
            |directory| assert_eq!(all_beside(directory, WHAT_IT_DOES), [] as [J; 0]),
        );
    }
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
        id: "hound-recharge".into(),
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

/// An entry that names one creature reaches as far as the book says on the Combat map, and one that
/// needs to see its target doesn't touch a creature its own can't see.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_entry_reaches_only_as_far_as_the_book_says_and_only_what_it_sees() {
    let fight = |id: &str, block: &str, entry: &str, away: f64, unseen: bool, reason: &str| {
        let mut bodies = wolf_and_bard();
        bodies[0]["position"] = json!([away, 0.0, 0.0]);
        bodies[1]["metadata"]["invisible"] = json!(unseen);
        Fight {
            id: id.into(),
            prepared: vec![creature("wolf-1", "Stand-in", json!({"stat_block": block}))],
            second: "neri",
            bodies,
            turn: vec![uses("wolf-1", entry, json!({"targets": ["neri"]}))],
            rolls: vec![],
        }
        .play(json!([refused(2, reason), holds("neri", "hp", json!(40))]), |_| {});
    };
    fight(
        "snake-too-far",
        "Constrictor Snake",
        "Constrict",
        30.0,
        false,
        "That creature is 25 feet away and Constrict reaches 5 feet. Move closer first, or choose another target or \
         action.",
    );
    fight(
        "satyr-sees-nobody",
        "Satyr",
        "Mockery",
        15.0,
        true,
        "Mockery needs a creature it can see, and it can't see that one. Choose another target or action.",
    );
}

/// A breath the Game Master gave names for goes toward the first of them and burns what stands in it:
/// a creature nobody named too, and not one behind the hound. One that doesn't reach is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_breath_with_names_burns_what_stands_in_it() {
    let hound_at = |feet: f64, turn: Vec<J>, id: &str, rolls: Vec<J>| Fight {
        id: id.into(),
        prepared: vec![
            hound(),
            creature("dog-1", "Soot", json!({})),
            creature("horse-1", "Barley", json!({})),
        ],
        second: "neri",
        bodies: vec![
            body("hound-1", [feet, 0.0, 0.0], "fiend"),
            body("neri", [0.0, 0.0, 0.0], "humanoid"),
            body("dog-1", [-5.0, 5.0, 0.0], "beast"),
            body("horse-1", [feet + 10.0, 0.0, 0.0], "beast"),
        ],
        turn,
        rolls,
    };
    let named = || vec![uses("hound-1", "Fire Breath", json!({"targets": ["neri", "horse-1"]}))];
    let burns = vec![d6(1), d6(2), d6(3), d6(4), d6(5), d20(2), d20(17)];
    hound_at(5.0, named(), "breath-named", burns).play(
        json!([
            committed(4),
            holds("neri", "hp", json!(25)),
            holds("dog-1", "hp", json!(33)),
            holds("horse-1", "hp", json!(40))
        ]),
        |_| {},
    );
    hound_at(30.0, named(), "breath-too-far", vec![]).play(
        json!([
            refused(
                4,
                "The first creature in 'targets' is 25 feet away and outside the area of Fire Breath, which is 15 \
                 feet, or behind something solid. Move first, or give another 'direction'."
            ),
            holds("neri", "hp", json!(40))
        ]),
        |_| {},
    );
}

/// A Rakshasa's Baleful Command touches its enemies and leaves its ally alone, when the player can't see
/// the Rakshasa and when the player can't see the ally.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_command_to_enemies_spares_an_ally_when_one_of_the_two_is_unseen() {
    for unseen in 0..2 {
        let mut bodies = vec![
            body("wolf-1", [5.0, 0.0, 0.0], "fiend"),
            body("guard-1", [10.0, 0.0, 0.0], "humanoid"),
            body("neri", [0.0, 0.0, 0.0], "humanoid"),
        ];
        bodies[1 - unseen]["metadata"]["player"]["side"] = json!("enemy");
        bodies[2]["metadata"]["player"]["side"] = json!("party");
        bodies[unseen]["metadata"].as_object_mut().unwrap().remove("player");
        let mut rolls = vec![d6(2); 8];
        rolls.push(d20(2));
        Fight {
            id: format!("baleful-command-{unseen}"),
            prepared: vec![
                creature(
                    "wolf-1",
                    "Silk",
                    json!({"stat_block": "Rakshasa", "creature_type": "fiend", "initiative_modifier": 9}),
                ),
                creature("guard-1", "Door Guard", json!({"creature_type": "humanoid"})),
            ],
            second: "guard-1",
            bodies,
            turn: vec![uses("wolf-1", "Baleful Command", json!({}))],
            rolls,
        }
        .play(
            json!([
                committed(3),
                holds("neri", "hp", json!(24)),
                holds("guard-1", "hp", json!(40)),
                holds("guard-1", "conditions", json!([]))
            ]),
            |directory| {
                let cards = cards(directory);
                let command = cards.iter().find(|card| card["title"] == "Baleful Command").unwrap();
                assert!(beside(command, "Neri Vale").is_some(), "{command}");
                assert_eq!(beside(command, "Door Guard"), None);
            },
        );
    }
}

/// `creature` uses `entry` on `targets` beside the bard and a door guard, with `walls` on the map.
/// Exactly the `caught` have a row on its card.
fn an_area_touches(
    id: &str,
    creature_used: J,
    bodies: Vec<J>,
    walls: Vec<J>,
    turn: J,
    rolls: Vec<J>,
    caught: &[&str],
) {
    let (bard, state) = sturdy_bard(&json!({"hp": 40}));
    let mut scene = field(bodies);
    scene["geometry"] = J::Array(walls);
    let title = turn["arguments"]["entry"].clone();
    let result = play_then(
        json!({
            "id": id, "description": "A creature's area on a map with walls.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": ([vec![d20(15), d20(5)], rolls].concat()),
            "steps": [step("I stand my ground.", vec![
                creature_used,
                creature("guard-1", "Door Guard", json!({"creature_type": "humanoid"})),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]})),
                turn,
                ends_the_fight(),
            ], json!([committed(3)]))]
        }),
        |directory| {
            let cards = cards(directory);
            let used = cards.iter().find(|card| card["title"] == title).unwrap();
            for name in ["Neri Vale", "Door Guard"] {
                assert_eq!(beside(used, name).is_some(), caught.contains(&name), "{id}: {name} on {used}");
            }
        },
    );
    assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
}

/// A sphere is round, as a player's blast is, and doesn't go through a wall: the guard ten feet off on
/// both axes is outside ten feet, and the one eight feet off stands behind a wall.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spittle_catches_what_a_round_blast_would() {
    let mouther = || {
        creature(
            "wolf-1",
            "Babbler",
            json!({"stat_block": "Gibbering Mouther", "creature_type": "aberration"}),
        )
    };
    let around = |guard: [f64; 3]| {
        vec![
            body("wolf-1", [20.0, 0.0, 0.0], "aberration"),
            body("neri", [0.0, 0.0, 0.0], "humanoid"),
            body("guard-1", guard, "humanoid"),
        ]
    };
    let spits = || uses("wolf-1", "Blinding Spittle", json!({"targets": ["neri"]}));
    let one = || vec![d6(2), d6(2), d20(2)];
    let wall = vec![yard_wall("low-wall", [-10.0, 4.0, 0.0], [10.0, 5.0, 12.0])];
    let both = [one(), vec![d20(2)]].concat();
    an_area_touches(
        "spittle-corner",
        mouther(),
        around([10.4, 10.4, 0.0]),
        vec![],
        spits(),
        one(),
        &["Neri Vale"],
    );
    an_area_touches(
        "spittle-near",
        mouther(),
        around([0.0, 8.0, 0.0]),
        vec![],
        spits(),
        both,
        &["Neri Vale", "Door Guard"],
    );
    an_area_touches("spittle-wall", mouther(), around([0.0, 8.0, 0.0]), wall, spits(), one(), &["Neri Vale"]);
}

/// A Dretch's Fetid Cloud reaches the guard beside it and not the bard behind the wall.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_cloud_stops_at_a_wall() {
    let bodies = vec![
        body("wolf-1", [5.0, 0.0, 0.0], "fiend"),
        body("neri", [0.0, 0.0, 0.0], "humanoid"),
        body("guard-1", [10.0, 0.0, 0.0], "humanoid"),
    ];
    let dretch = creature("wolf-1", "Stinker", json!({"stat_block": "Dretch", "creature_type": "fiend"}));
    let wall = vec![yard_wall("cellar-wall", [2.0, -10.0, 0.0], [3.0, 10.0, 12.0])];
    let cloud = uses("wolf-1", "Fetid Cloud", json!({}));
    an_area_touches("cloud-wall", dretch, bodies, wall, cloud, vec![d20(2)], &["Door Guard"]);
}

/// The rock that kills a creature with 20 Hit Points or fewer, and its dice.
fn falling_rock(on: &str) -> J {
    tool(
        "resolve_srd_creature_effect",
        json!({
        "entry": "Falling Rock", "targets": [on], "effect": [{
            "cost": "none", "save_ability": "dexterity", "save_dc": 30,
            "damage": [{"dice": "4d6", "damage_type": "force"}]}]}),
    )
}

fn rock_dice() -> Vec<J> {
    vec![d6(6), d6(6), d6(6), d6(6), d20(2)]
}

/// A burst's 2d4, and a failed save of each creature it touches.
fn burst_dice(touched: usize) -> Vec<J> {
    let mut dice = vec![d4(2), d4(2)];
    dice.extend((0..touched).map(|_| d20(2)));
    dice
}

fn hot_wisp(id: &str) -> J {
    creature(id, "Hot Wisp", json!({"stat_block": "Steam Mephit", "hit_points": 20}))
}

const BURST: &str = "resolve_srd_creature_death_entry";
const LEFT: &str =
    "Death Burst happens when this creature dies. Carry it out now with resolve_srd_creature_effect, \
                    and narrate it only then.";

/// Everything carried out in the campaign, in order.
fn carried_out(directory: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut actions = connection
        .prepare("SELECT tool_name FROM actions WHERE status = 'committed' ORDER BY resulting_revision")
        .unwrap();
    let names = actions.query_map([], |row| row.get(0)).unwrap();
    names.collect::<Result<_, _>>().unwrap()
}

/// How often the words `Death Burst` head a card of the story.
fn bursts_shown(directory: &Path) -> usize {
    cards(directory).iter().filter(|card| card["title"] == "Death Burst").count()
}

/// A mephit that dies bursts by itself, right after its death and before anything else, on its own turn and
/// on the player's. The player reads who the burst touched, and never the name of a mephit they can't see.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_burst_comes_by_itself_right_after_the_death() {
    for (id, seen, players_turn) in
        [("burst-own-turn", true, false), ("burst-players-turn", true, true), ("burst-unseen", false, false)]
    {
        let mut bodies = wolf_and_bard();
        if !seen {
            bodies[0]["metadata"].as_object_mut().unwrap().remove("player");
        }
        let next = if players_turn { ends_the_fight() } else { ends_the_turn() };
        let calls = vec![falling_rock("wolf-1"), next.clone()];
        let rolls = [rock_dice(), burst_dice(1)].concat();
        let expect = json!([
            holds("wolf-1", "is_alive", json!(false)),
            holds("neri", "hp", json!(36)),
            {"subject": "state", "path": [LASTING, "death_entries_due"], "equals": []}
        ]);
        let saved = |directory: &Path| {
            assert!(saved_state(directory, "wolf-1")["due_at_death"].is_null());
            let done = carried_out(directory);
            let rock = done.iter().position(|name| name == "resolve_srd_creature_effect").unwrap();
            assert_eq!(done[rock + 1], BURST, "{done:?}");
            assert_eq!(done[rock + 2], next["tool"], "{done:?}");
            assert_eq!(bursts_shown(directory), 1);
            // The Initiative card names everyone in the fight.
            let mut shown = cards(directory);
            shown.retain(|card| card["title"] != "Initiative");
            let shown = serde_json::to_string(&shown).unwrap();
            assert_eq!(shown.contains("Hot Wisp"), seen, "{shown}");
            assert!(shown.contains("Failed the save"), "{shown}");
        };
        let turn = if players_turn { vec![ends_the_turn()] } else { calls.clone() };
        let fight =
            Fight { id: id.into(), prepared: vec![hot_wisp("wolf-1")], second: "neri", bodies, turn, rolls };
        if players_turn {
            fight.then("I look up.", calls, expect, saved);
        } else {
            fight.play(expect, saved);
        }
    }
}

/// A burst that kills a second mephit makes that one burst too, before anything else.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_burst_that_kills_a_second_mephit_makes_it_burst_too() {
    let mut frail = hot_wisp("wisp-2");
    frail["arguments"]["hit_points"] = json!(3);
    let mut bodies = wolf_and_bard();
    bodies.push(body("wisp-2", [0.0, 5.0, 0.0], "elemental"));
    let mut rolls = rock_dice();
    rolls.extend(burst_dice(2));
    rolls.extend(burst_dice(1));
    let fight = Fight {
        id: "burst-chain".into(),
        prepared: vec![hot_wisp("wolf-1"), frail],
        second: "neri",
        bodies,
        turn: vec![falling_rock("wolf-1"), ends_the_turn()],
        rolls,
    };
    fight.play(
        json!([
            holds("wisp-2", "is_alive", json!(false)),
            holds("neri", "hp", json!(32)),
            {"subject": "state", "path": [LASTING, "death_entry_due"], "equals": false}
        ]),
        |directory| {
            let done = carried_out(directory);
            let rock = done.iter().position(|name| name == "resolve_srd_creature_effect").unwrap();
            assert_eq!(done[rock + 1..rock + 4], [BURST, BURST, "end_combat_turn"], "{done:?}");
            assert_eq!(bursts_shown(directory), 2);
        },
    );
}

/// The last enemy's burst still comes before the fight ends, and it can bring the character to 0.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_last_enemys_burst_brings_a_character_down_before_the_fight_ends() {
    let mut rolls = rock_dice();
    rolls.extend(burst_dice(1));
    let fight = Fight {
        id: "burst-last-enemy".into(),
        prepared: vec![hot_wisp("wolf-1")],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![falling_rock("wolf-1")],
        rolls,
    };
    fight.play_with(
        3,
        vec![],
        json!([holds("neri", "hp", json!(0)), holds("neri", "is_alive", json!(true))]),
        |directory| {
            let done = carried_out(directory);
            assert_eq!(done[done.len() - 2..], [BURST, "end_combat_encounter"], "{done:?}");
        },
    );
}

/// Outside a fight no map shows who stands in the burst. The Game Master gets word of it on the creature and
/// carries it out; nothing the player reads tells of it before.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn without_a_map_the_game_master_is_reminded_of_the_burst() {
    let (bard, state) = sturdy_bard(&json!({}));
    let mut rolls = rock_dice();
    let burst = uses("wolf-1", "Death Burst", json!({"targets": ["neri"]}));
    rolls.extend(burst_dice(1));
    let result = play_then(
        json!({
            "id": "burst-no-fight", "description": "A mephit dies where no map shows who is near.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": rolls, "steps": [
                step("I watch the ceiling.", vec![hot_wisp("wolf-1"), falling_rock("wolf-1")], json!([
                    holds("wolf-1", "due_at_death", json!(LEFT)), holds("neri", "hp", json!(40))])),
                step("I shield my face.", vec![burst], json!([
                    committed(0), holds("wolf-1", "due_at_death", J::Null), holds("neri", "hp", json!(36))]))
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            assert!(!carried_out(directory).iter().any(|name| name == BURST));
            assert_eq!(bursts_shown(directory), 1);
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// When the rules can't tell who an entry at a death touches, the turn goes on: the Game Master gets word of
/// it, the private record says so, and the player is shown nothing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_entry_at_a_death_the_rules_cannot_carry_out_holds_no_turn_open() {
    let (bard, state) = sturdy_bard(&json!({}));
    let mut start = vec![hot_wisp("wolf-1")];
    start.push(tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(wolf_and_bard())]}),
    ));
    start.push(ends_the_turn());
    // Saved so before the fight: a creature that has left the map, with its burst still to come.
    let gone =
        json!({"death_entries_due": [{"creature": "neri", "entry": "Death Burst"}], "death_entry_due": true});
    let result = play_then(
        json!({
            "id": "burst-left", "description": "An entry at a death that can't be carried out.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}, {"key": "state", "value": gone}],
            "participants": [bard], "rolls": [d20(15), d20(5)], "steps": [
                step("I stand my ground.", start, json!([
                    {"subject": "state", "path": [LASTING, "death_entry_due"], "equals": false},
                    {"subject": "state", "path": [COMBAT, "active_actor"], "equals": "neri"}]))
            ]
        }),
        |directory| {
            assert_eq!(bursts_shown(directory), 0);
            let done = carried_out(directory);
            assert_eq!(done.iter().filter(|name| *name == BURST).count(), 1, "{done:?}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Fights saved by 0.4.2 in the middle of a turn take the rules update, and then every step the app takes by
/// itself still comes: a turn begins, a monster's ends, the order goes on in a fight of two and of three, and a
/// character at 0 rolls their Death Saving Throw.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_takes_every_automatic_step_after_the_rules_update() {
    let mut still = wolf();
    still["arguments"]["speed"] = json!(0);
    let bites = |target: &str| wolf_attacks(json!({"target": target}));
    let bodies = || {
        vec![
            body("wolf-1", [5.0, 0.0, 0.0], "beast"),
            body("neri", [0.0, 0.0, 0.0], "humanoid"),
            body("bram", [0.0, 5.0, 0.0], "humanoid"),
        ]
    };
    let two = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(bodies())]}),
    );
    let three = tool(
        "start_group_combat_encounter",
        json!({"combatants": ["bram", "wolf-1", "neri"], "combat_scenes": [field(bodies())]}),
    );
    for (id, start, order, hp, then, steps) in [
        (
            "update-042-two",
            two,
            vec![15, 5],
            40,
            vec![ends_the_turn(), bites("neri")],
            vec!["advance_combat_encounter_turn", "begin_combat_turn", "finish_srd_monster_turn"],
        ),
        (
            "update-042-three",
            three,
            vec![18, 12, 5],
            0,
            vec![ends_the_turn(), bites("bram")],
            vec![
                "advance_group_combat_encounter_turn",
                "begin_combat_turn",
                "finish_srd_monster_turn",
                "death_saving_throw",
            ],
        ),
    ] {
        // Whoever acts first is the player's.
        let (bards, fighters) =
            if hp == 0 { ("companion", "player_character") } else { ("player_character", "companion") };
        let (mut bard, mut bard_state) = sturdy_bard(&json!({"hp": hp}));
        bard["data"]["party_role"] = json!(bards);
        if hp == 0 {
            bard_state["conditions"] = json!(["unconscious", "prone"]);
        }
        let (fighter, fighter_state) = rift_member(1, "bram", Some(fighters));
        let mut rolls = rolled(20, &order);
        // The bite misses. Only the fallen bard rolls after it.
        rolls.push(d20(2));
        rolls.extend((hp == 0).then(|| d20(12)));
        let result = play_updating(
            "shipped-0.4.2",
            json!({
                "id": id, "description": "A saved fight takes the rules update.", "covers": [],
                "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}},
                                  {"key": "state", "value": rift_state("shipped-0.4.2")}],
                "participants": [bard, fighter], "rolls": rolls,
                "steps": [
                    step("I wait.", vec![still.clone(), start], json!([committed(1)])),
                    {"kind": "rules_update", "expect": [
                        {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                        {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                        {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                    {"kind": "resume", "expect": []},
                    step("I look for cover.", then, json!([committed(0), committed(1)])),
                    step("And now?", vec![the_fight_stops()], json!([committed(0)]))
                ]
            }),
            |_| BundledSources::from_repository_root(&repository()),
            |directory| {
                passes_startup_check(directory);
                let done = carried_out(directory);
                let first_end = done.iter().position(|name| name == "end_combat_turn").unwrap();
                for step in &steps {
                    assert!(done[first_end..].iter().any(|name| name == step), "{step}: {done:?}");
                }
            },
        );
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// The Game Master hears what the rules leave out: a creature's entries when it is prepared, and the part
/// of an entry when that entry has just acted, in one step or two. A miss leaves nothing out.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_game_master_hears_what_the_rules_leave_out() {
    Fight {
        id: "spider-left-out".into(),
        prepared: vec![creature("wolf-1", "Spinner", json!({"stat_block": "Giant Spider"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![],
        rolls: vec![],
    }
    .play(json!([committed(0)]), |directory| {
        assert_eq!(
            heard_of(directory, "stat block"),
            ["The rules can't carry out these entries of its stat block yet: Web Walker. Choose another of \
              its actions and don't narrate their effects."]
        );
    });
    let ram = json!({"attack_name": "Ram", "attack_modifier": 2, "damage_expression": "fixed-1",
                     "damage_modifier": 0, "damage_type": "bludgeoning"});
    let complete = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    for (id, turn, roll, hp, times) in [
        ("goat-rams", vec![wolf_attacks(ram.clone())], 15, 39, 1),
        ("goat-rams-in-two-steps", vec![wolf_bites(ram.clone()), complete], 15, 39, 1),
        ("goat-misses", vec![wolf_attacks(ram.clone())], 2, 40, 0),
    ] {
        Fight {
            id: id.into(),
            prepared: vec![creature("wolf-1", "Bramble", json!({"stat_block": "Goat"}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn,
            rolls: vec![d20(roll)],
        }
        .play(json!([committed(2), holds("neri", "hp", json!(hp))]), |directory| {
            let line =
                "The rules carried out only a part of Ram. Don't narrate what they left out: \"or 2 (1d4) \
                        Bludgeoning damage if the goat moved 20+ feet straight toward the target immediately \
                        before the hit\"";
            assert_eq!(heard_of(directory, "left out"), vec![line; times]);
        });
    }
    Fight {
        id: "ravens-left-out".into(),
        prepared: vec![creature("wolf-1", "The Flock", json!({"stat_block": "Swarm of Ravens"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![uses("wolf-1", "Cacophony", json!({"targets": ["neri"]}))],
        rolls: vec![d20(2)],
    }
    .play(json!([committed(2), holds("neri", "conditions", json!(["deafened"]))]), |directory| {
        assert_eq!(heard_of(directory, "left out").len(), 1);
    });
}

/// An entry the rules can't carry out is refused, and so is one the stat block doesn't have.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_entry_that_is_not_built_is_refused() {
    let fight = Fight {
        id: "not-built".into(),
        prepared: vec![creature("wolf-1", "Old Rattle", json!({"stat_block": "Rust Monster"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            uses("wolf-1", "Antennae", json!({"targets": ["neri"]})),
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

const REACTION_SPENT: &str =
    "The Reaction is spent until the next turn, or until six seconds pass outside combat.";

/// A fight that 0.4.2 saved beside a barrel nobody marked as an object: a howl all around the wolf touches the
/// fighter and leaves the barrel alone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_howl_in_a_042_fight_leaves_a_barrel_alone() {
    let howl = uses(
        "wolf-1",
        "Howl",
        json!({"effect": [{
            "cost": "action", "save_ability": "wisdom", "save_dc": 30, "condition": "frightened",
            "condition_ends": "one_minute", "area_shape": "emanation", "area_feet": 30}]}),
    );
    a_042_fight_goes_on(
        "update-042-howl-at-a-barrel",
        &[15, 5, 2],
        vec![body("barrel", [5.0, 10.0, 0.0], "object")],
        vec![ends_the_turn(), howl, the_fight_stops()],
    );
}

/// An entry of a creature of the Plan's own: a small shock that takes `cost`.
fn spark(cost: &str) -> J {
    uses(
        "wolf-1",
        "Spark",
        json!({"targets": ["neri"], "effect": [{
            "cost": cost, "save_ability": "dexterity", "save_dc": 12,
            "damage": [{"dice": "d6", "damage_type": "lightning"}]}]}),
    )
}

/// The bard beside a creature that is already there, with `under` on it. No fight is on.
fn beside_a_crackling_wolf(id: &str, under: J, replies: Vec<J>, rolls: Vec<J>, expect: J) {
    let (bard, bard_state) = sturdy_bard(&json!({}));
    let mut wolf = json!({
        "name": "Crackle", "source": "A creature of the Plan's own.", "creature_kind": "monster",
        "creature_type": "beast", "hp": 40, "max_hp": 40, "temp_hp": 0, "armor_class": 12, "speed": 40,
        "initiative_modifier": 2, "size_rank": 2, "is_alive": true, "conditions": [],
        "exhaustion_level": 0, "bloodied": false, "stable": false, "death_successes": 0,
        "death_failures": 0, "resources": {}, "resource_maxima": {}, "reaction_available": true,
        "saving_throw_modifiers": {"dexterity": 2}, "available_reactions": ["opportunity_attack"],
        "damage_immunities": [], "damage_resistances": [], "damage_vulnerabilities": []});
    wolf.as_object_mut().unwrap().extend(under.as_object().unwrap().clone());
    let result = play(json!({
        "id": id, "description": "A creature that is already there uses an entry.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "wolf-1": wolf}}],
        "participants": [bard], "rolls": rolls, "steps": [step("I stand my ground.", replies, expect)]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Confusion and Slow take a creature's Reaction away, for its stat block's entries too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_confused_or_slowed_creature_has_no_reaction_for_its_entries() {
    for (id, under, reason) in [
        ("confused-spark", "control_confusion_active", "Confusion prevents Bonus Actions and Reactions."),
        ("slowed-spark", "spell_slow", "Slow prevents Reactions."),
    ] {
        beside_a_crackling_wolf(
            id,
            json!({under: true}),
            vec![spark("reaction")],
            vec![],
            json!([refused(0, reason), holds("neri", "hp", json!(40))]),
        );
    }
}

/// Outside a fight a spent Reaction is back after six seconds.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_reaction_spent_outside_a_fight_comes_back() {
    let wait = tool("advance_srd_lasting_time", json!({"elapsed_rounds": 2}));
    beside_a_crackling_wolf(
        "spark-again",
        json!({}),
        vec![spark("reaction"), spark("reaction"), wait, spark("reaction")],
        vec![d6(3), d20(2), d6(3), d20(2)],
        json!([
            committed(0),
            refused(1, REACTION_SPENT),
            committed(2),
            committed(3),
            holds("neri", "hp", json!(34))
        ]),
    );
}

/// Under Slow a creature takes an Action or a Bonus Action, not both.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_slowed_creature_takes_one_entry_a_turn() {
    let start = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(wolf_and_bard())]}),
    );
    let flash = uses(
        "wolf-1",
        "Flash",
        json!({"targets": ["neri"], "effect": [{
            "cost": "bonus_action", "save_ability": "dexterity", "save_dc": 12,
            "damage": [{"dice": "d6", "damage_type": "radiant"}]}]}),
    );
    for (id, under, second, left) in [
        ("slowed-turn", true, refused(2, "No Bonus Action or Action left"), 37),
        ("whole-turn", false, committed(2), 34),
    ] {
        let mut rolls = vec![d20(15), d20(5), d6(3), d20(2)];
        if !under {
            rolls.extend([d6(3), d20(2)]);
        }
        beside_a_crackling_wolf(
            id,
            json!({"spell_slow": under}),
            vec![start.clone(), spark("action"), flash.clone(), ends_the_fight()],
            rolls,
            json!([committed(0), committed(1), second, holds("neri", "hp", json!(left))]),
        );
    }
}

/// A creature has one Reaction a round: an entry that takes it is refused until the creature's next
/// turn starts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_entry_that_takes_a_reaction_comes_once_a_round() {
    let next = || tool("end_combat_turn", json!({}));
    let fight = Fight {
        id: "one-reaction".into(),
        prepared: vec![creature("wolf-1", "Crackle", json!({}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![spark("reaction"), spark("reaction"), next(), next(), spark("reaction")],
        rolls: vec![d6(3), d20(2), d6(3), d20(2)],
    };
    fight.play(
        json!([committed(2), refused(3, REACTION_SPENT), committed(6), holds("neri", "hp", json!(34))]),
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
            id: id.into(),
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
    let (bard, state) = sturdy_bard(&json!({}));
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
        id: "wight-life-drain".into(),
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
    let (bard, state) = sturdy_bard(&json!({}));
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
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"},
                {"subject": "tool_results", "path": [1, "result", "status"], "equals": "rejected"},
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
            id: id.into(),
            prepared: vec![creature("wolf-1", "Red Wing", json!({"stat_block": "Blood Hawk"}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn: vec![wolf_attacks(json!({"attack_name": "Beak", "damage_expression": "d4"}))],
            rolls: vec![d20(15), roll],
        };
        fight.play_with(hp, vec![], json!([committed(2), holds("neri", "hp", json!(left))]), |_| {});
    }
}

/// What the first web of a campaign is called.
const WEB: &str = "hold-tc01-1";
const WEBBED: &str = "Restrained until the web is destroyed (Armor Class 10, 5 Hit Points)";

/// A fight in which a Giant Spider's Web holds the bard, and then what `turn` says.
fn a_web_holds_the_bard(id: &str, then: Vec<J>, rolls: Vec<J>) -> Fight {
    let mut turn = vec![uses("wolf-1", "Web", json!({"targets": ["neri"]})), ends_the_turn()];
    turn.extend(then);
    let mut dice = vec![d20(2)];
    dice.extend(rolls);
    Fight {
        id: id.into(),
        prepared: vec![creature("wolf-1", "Long Leg", json!({"stat_block": "Giant Spider"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn,
        rolls: dice,
    }
}

/// The bard's dagger on the web that holds them.
fn cuts_the_web() -> J {
    let mut cut = bard_dagger_attack("resolve_combat_attack", "melee", false);
    cut["arguments"]["target"] = json!(WEB);
    cut
}

fn web_has(hit_points: i64) -> J {
    holds(WEB, "hp", json!(hit_points))
}

/// A Giant Spider's Web holds its target until the web is destroyed. The one held can cut it, with the
/// Disadvantage of a Restrained creature, and so can anyone else's attack. Fire burns it twice as fast and
/// poison does nothing to it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_web_holds_until_it_is_destroyed() {
    let round = |attack: J| vec![ends_the_turn(), wolf_attacks(attack), ends_the_turn()];
    let bite = json!({"target": WEB, "attack_name": "Bite", "attack_modifier": 5,
                      "damage_expression": "d8", "damage_modifier": 3});
    let ember = json!({"target": WEB, "attack_name": "Ember", "attack_modifier": 5,
                       "damage_expression": "d4", "damage_modifier": 1, "damage_type": "fire"});
    // The spider's own turn comes round before its second attack, with the Web's recharge.
    for (id, then, rolls, left) in [
        ("web-cut", vec![cuts_the_web()], vec![d20(15), d20(15), d4(3)], 0),
        ("web-missed", vec![cuts_the_web()], vec![d20(15), d20(2)], 5),
        ("web-frayed", vec![cuts_the_web()], vec![d20(15), d20(15), d4(2)], 1),
        ("web-bitten", round(bite), vec![d6(1), d20(15), d6(6), d6(6), d8(1)], 1),
        ("web-burned", round(ember), vec![d6(1), d20(15), d4(2)], 0),
    ] {
        let fight = a_web_holds_the_bard(id, then, rolls);
        let conditions = if left == 0 { json!([]) } else { json!(["restrained"]) };
        let expect = json!([committed(2), web_has(left), holds("neri", "conditions", conditions)]);
        let result = fight.result(&json!({"hp": 40}), vec![], expect, false, |directory| {
            let shown = serde_json::to_string(&cards(directory)).unwrap();
            assert!(shown.contains(WEBBED), "{shown}");
            assert!(!shown.contains(WEB), "{shown}");
            assert_eq!(heard_of(directory, WEB).len(), 1);
        });
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// With the fight over there is time to cut a web, so nobody stays in one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_web_is_cut_once_the_fight_is_over() {
    a_web_holds_the_bard("web-fight-over", vec![], vec![])
        .play(json!([committed(2), web_has(0), holds("neri", "conditions", json!([]))]), |_| {});
}

/// A web saved in the middle of a fight still holds after the campaign is opened again, and can be cut then.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_web_still_holds_when_the_campaign_is_opened_again() {
    let (bard, state) = sturdy_bard(&json!({}));
    let start = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(wolf_and_bard())]}),
    );
    let strand = uses("wolf-1", "Web Strand", json!({"targets": ["neri"]}));
    let spinner = creature("wolf-1", "Spinner", json!({"stat_block": "Ettercap"}));
    let result = play_then(
        json!({
            "id": "web-reopened", "description": "A web holds the bard over a reopen.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [bard], "rolls": [d20(15), d20(5), d20(2), d20(15), d20(15), d4(3)], "steps": [
                step("I wait.", vec![spinner, start, strand, ends_the_turn()], json!([
                    committed(2), web_has(5), holds("neri", "conditions", json!(["restrained"]))])),
                {"kind": "resume", "expect": []},
                step("I cut myself loose.", vec![cuts_the_web()], json!([
                    committed(0), web_has(0), holds("neri", "conditions", json!([]))]))
            ]
        }),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `block` starts its fight `feet` from the bard, and then the turns of `turn` pass.
fn near_the_bard(id: &str, block: &str, feet: f64, turn: Vec<J>, rolls: Vec<J>) -> Fight {
    let mut bodies = wolf_and_bard();
    bodies[0]["position"] = json!([feet, 0.0, 0.0]);
    let prepared = vec![creature("wolf-1", "Stand-in", json!({"stat_block": block}))];
    Fight { id: id.into(), prepared, second: "neri", bodies, turn, rolls }
}

/// Whoever starts a turn near enough to a Ghast, a Hezrou, a Sea Hag or a Pit Fiend makes a save by itself.
/// Farther away nobody does.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_turn_that_starts_near_a_stench_or_a_fear_asks_for_a_save() {
    for (block, entry, feet, condition) in [
        ("Ghast", "Stench", 5.0, "poisoned"),
        ("Hezrou", "Stench", 10.0, "poisoned"),
        ("Sea Hag", "Vile Appearance", 30.0, "frightened"),
        ("Pit Fiend", "Fear Aura", 20.0, "frightened"),
    ] {
        for (away, rolls, conditions) in [(0.0, vec![d20(2)], json!([condition])), (10.0, vec![], json!([]))]
        {
            let id = format!("near-{}-{away}", block.to_lowercase().replace(' ', "-"));
            let fight = near_the_bard(&id, block, feet + away, vec![ends_the_turn()], rolls);
            let expect = json!([committed(2), holds("neri", "conditions", conditions)]);
            let result = fight.result(&json!({"hp": 40}), vec![], expect, false, |directory| {
                assert_eq!(all_beside(directory, entry).len(), usize::from(away == 0.0), "{id}");
            });
            assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
        }
    }
}

/// The poison of a Ghast's Stench ends as the next turn starts, when the save comes again. Who saves is
/// safe from it for a day. Outside its reach and time the Game Master can't call for it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_ghasts_stench_comes_each_turn_until_a_save() {
    let called = uses("wolf-1", "Stench", json!({"targets": ["neri"]}));
    let mut turn = vec![called];
    turn.extend((0..5).map(|_| ends_the_turn()));
    let fight = near_the_bard("stench-three-turns", "Ghast", 5.0, turn, vec![d20(2), d20(20)]);
    let refusal = "On the Combat map the rules do this by themselves when a creature starts its turn near \
                   enough. Choose another of its actions.";
    let expect = json!([refused(2, refusal), committed(7), holds("neri", "conditions", json!([]))]);
    let result = fight.result(&json!({"hp": 40}), vec![], expect, false, |directory| {
        let told = serde_json::to_string(&all_beside(directory, "Stench")).unwrap();
        assert!(told.contains("Failed the save") && told.contains("Saved"), "{told}");
        assert_eq!(all_beside(directory, "Stench").len(), 2, "{told}");
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn sings() -> J {
    uses("wolf-1", "Luring Song", json!({}))
}

const LURED: [&str; 2] = ["charmed", "incapacitated"];

/// A bard with a Speed of 30 feet hears a Harpy `feet` away, and then the turns of `turn` pass. The fight
/// goes on.
fn hears_a_harpy(id: &str, feet: f64, turn: Vec<J>, rolls: Vec<J>, expect: J, saved: impl FnOnce(&Path)) {
    let turn = [vec![sings()], turn].concat();
    let fight = near_the_bard(id, "Harpy", feet, turn, [vec![d20(2)], rolls].concat());
    let result = fight.result(&json!({"hp": 40, "speed": 30}), vec![], expect, false, saved);
    assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
}

/// Where `id` stands on the Combat map.
fn stands_at(directory: &Path, id: &str) -> [f64; 2] {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let state: String = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'state'", [], |row| row.get(0))
        .unwrap();
    let state: J = serde_json::from_str(&state).unwrap();
    let body = rows(&state["spatial_scene"]["entities"]).iter().find(|body| body["id"] == id).unwrap();
    [0, 1].map(|axis| body["position"][axis].as_f64().unwrap())
}

/// A Harpy's song draws whoever fails the save to her side, turn by turn, until a save. Then that song is
/// nothing to them for a day.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_harpys_song_draws_its_target_to_her() {
    let turns = || (0..3).map(|_| ends_the_turn()).collect::<Vec<J>>();
    let held = json!([committed(2), holds("neri", "conditions", json!(LURED))]);
    hears_a_harpy("song-walks", 50.0, turns(), vec![d20(2)], held, |directory| {
        let words = json!(["Walks 30 feet toward the song", "Walks 15 feet toward the song"]);
        assert_eq!(json!(all_beside(directory, "Luring Song")), words);
        assert_eq!(stands_at(directory, "neri"), [45.0, 0.0]);
        let shown = serde_json::to_string(&cards(directory)).unwrap();
        let caught =
            "Charmed and Incapacitated until the song ends, with a save at the end of each of its turns";
        assert!(shown.contains(caught), "{shown}");
    });
    let again = vec![ends_the_turn(), ends_the_turn(), sings(), ends_the_turn()];
    let free = json!([committed(5), holds("neri", "conditions", json!([]))]);
    hears_a_harpy("song-saved", 50.0, again, vec![d20(20)], free, |directory| {
        assert_eq!(stands_at(directory, "neri"), [30.0, 0.0]);
        let shown = serde_json::to_string(&cards(directory)).unwrap();
        assert!(shown.contains("Saved against this in the last 24 hours"), "{shown}");
    });
}

/// Something low and solid between the two is walked round.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_harpys_song_leads_round_a_wall() {
    let turn = [vec![sings()], (0..5).map(|_| ends_the_turn()).collect()].concat();
    let mut fight = near_the_bard("song-wall", "Harpy", 40.0, turn, vec![d20(2), d20(2), d20(2)]);
    let mut scene = field(std::mem::take(&mut fight.bodies));
    scene["geometry"] = json!([yard_wall("low-wall", [15.0, -10.0, 0.0], [16.0, 10.0, 2.5])]);
    let (bard, state) = sturdy_bard(&json!({"hp": 40, "speed": 30}));
    let mut replies = fight.prepared;
    replies.push(tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
    ));
    replies.extend(fight.turn);
    let result = play_then(
        json!({
            "id": fight.id, "description": "A song from behind a low wall.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}], "participants": [bard],
            "rolls": ([vec![d20(15), d20(5)], fight.rolls].concat()),
            "steps": by_rounds("I listen.", replies, json!([committed(2)]))
        }),
        |directory| {
            passes_startup_check(directory);
            let [x, y] = stands_at(directory, "neri");
            assert!((x - 40.0).hypot(y) <= 5.01, "{x} {y}: {:?}", all_beside(directory, "Luring Song"));
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Whatever else hurts the target brings another save. The Harpy's own claws don't.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_blow_from_anything_but_the_harpy_brings_a_save_against_her_song() {
    let claw = wolf_attacks(json!({"attack_name": "Claw", "damage_expression": "2d4"}));
    let clawed = vec![ends_the_turn(), ends_the_turn(), claw];
    let claws = vec![d20(2), d20(15), d4(2), d4(2)];
    let still = json!([committed(6), holds("neri", "conditions", json!(LURED))]);
    let turn = [clawed.clone(), vec![ends_the_turn()]].concat();
    hears_a_harpy("song-clawed", 5.0, turn, claws.clone(), still, |directory| {
        assert_eq!(
            json!(all_beside(directory, "Luring Song")),
            json!(["Stays close to the song", "Stays close to the song"])
        );
    });
    for (id, roll, left) in [("song-rock-free", 20, json!([])), ("song-rock-held", 2, json!(LURED))] {
        let turn = [clawed.clone(), vec![falling_rock("neri"), ends_the_turn()]].concat();
        let rolls = [claws.clone(), vec![d6(2), d6(2), d6(2), d6(2), d20(2), d20(roll)]].concat();
        let expect = json!([committed(7), holds("neri", "conditions", left)]);
        hears_a_harpy(id, 5.0, turn, rolls, expect, |_| {});
    }
}

/// The song ends when the Harpy dies, and when a blow breaks her Concentration.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_harpys_song_ends_with_her_concentration() {
    for (id, hit_points, more) in [("song-dies", 20, vec![]), ("song-broken", 60, vec![d20(2)])] {
        let turn = vec![sings(), falling_rock("wolf-1"), ends_the_turn()];
        let mut fight = near_the_bard(id, "Harpy", 20.0, turn, vec![d20(2)]);
        fight.prepared[0]["arguments"]["hit_points"] = json!(hit_points);
        fight.rolls.extend(rock_dice());
        fight.rolls.extend(more);
        let expect = json!([committed(4), holds("neri", "conditions", json!([]))]);
        let result = fight.result(&json!({"hp": 40}), vec![], expect, false, |_| {});
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Everything the Game Master was sent, as saved.
fn all_sent(directory: &Path) -> String {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut messages = connection.prepare("SELECT content_json FROM agent_session_messages").unwrap();
    let rows = messages.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect::<Vec<_>>().concat()
}

/// A fight of three in which a Harpy at one end sings to Bram at the other. With `swarm` the
/// bard first lays an Insect Plague between them; `then` is what follows the start of Bram's, before it ends.
fn sings_to_bram(id: &str, swarm: bool, then: Vec<J>, rolls: Vec<J>, guard: Vec<J>) -> ([f64; 2], String) {
    let (bard, mut bard_state) =
        NeriCast::new("insect_plague", "cast-point", "spell_slot_5", json!({})).caster(None);
    bard_state["saving_throw_modifiers"]["wisdom"] = json!(10);
    let (fighter, mut fighter_state) = rift_member(1, "bram", Some("companion"));
    let made = json!({"max_hp": 60, "hp": 60, "speed": 30});
    fighter_state.as_object_mut().unwrap().extend(made.as_object().unwrap().clone());
    let mut bodies = vec![
        body("wolf-1", [35.0, 0.0, 0.0], "monstrosity"),
        body("neri", [0.0, -50.0, 0.0], "humanoid"),
        body("bram", [-40.0, 0.0, 0.0], "humanoid"),
    ];
    let mut replies = vec![creature("wolf-1", "Ash Wing", json!({"stat_block": "Harpy"}))];
    if !guard.is_empty() {
        bodies.push(body("guard-1", [-35.0, 5.0, 0.0], "humanoid"));
        replies.extend(guard);
    }
    replies.push(tool(
        "start_group_combat_encounter",
        json!({"combatants": ["neri", "wolf-1", "bram"], "combat_scenes": [field(bodies)]}),
    ));
    if swarm {
        let aim = json!({"environment_origin": [-5, 0, 0], "material_item_ids": ["component_pouch"]});
        replies.push(neri_casts("insect_plague", "spell_slot_5", aim));
    }
    replies.extend([ends_the_turn(), sings(), ends_the_turn()]);
    replies.extend(then);
    replies.push(ends_the_turn());
    let mut stood = ([0.0; 2], String::new());
    let result = play_then(
        json!({
            "id": id, "description": "A song draws Bram over the field.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
            "participants": [bard, fighter], "rolls": ([rolled(20, &[18, 12, 5]), rolls].concat()),
            "steps": [step("I hold on.", replies, json!([committed(2)]))]
        }),
        |directory| {
            passes_startup_check(directory);
            stood = (stands_at(directory, "bram"), all_sent(directory));
            println!("{id}: {:?} {:?}", stood.0, all_beside(directory, "Luring Song"));
        },
    );
    assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    stood
}

/// Before ground that would hurt it the target stops and saves. Held still, it walks on. What it then
/// suffers brings the next save, and once that frees it, it goes no farther.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_harpys_target_saves_before_it_walks_into_a_swarm() {
    let stops = |id: &str, rolls: Vec<J>, [from, to]: [f64; 2]| {
        let ([x, _], _) = sings_to_bram(id, true, vec![], rolls, vec![]);
        assert!(!in_this_shard(id) || (from..=to).contains(&x), "{id}: {x}");
    };
    stops("song-swarm-saved", rolled(20, &[20, 2, 20]), [-28.5, -27.9]);
    let stung = |save: i64| [rolled(20, &[20, 2, 2, 2]), rolled(10, &[1; 4]), rolled(20, &[save])].concat();
    stops("song-swarm-stung", stung(20), [-28.0, -27.0]);
    // Held all the way: as far as its Speed takes it over the harder ground.
    stops("song-swarm-held", [stung(2), vec![d20(20)]].concat(), [-26.5, -10.0]);
}

/// A move that ends less than half a foot inside an area is carried out, and the area takes hold.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_step_that_ends_just_inside_a_swarm_is_taken() {
    let aim = json!({"environment_origin": [25, 0, 0], "material_item_ids": ["component_pouch"]});
    let calls = vec![
        neri_casts("insect_plague", "spell_slot_5", aim),
        ends_the_turn(),
        tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [47.2, 0, 0]})),
        ends_the_turn(),
    ];
    let result = NeriCast::new("insect_plague", "cast-point", "spell_slot_5", json!({}))
        .wolf_at(50.0)
        .dice([rolled(20, &[2]), rolled(10, &[1; 4])].concat())
        .play_steps(
            "just-inside-a-swarm",
            vec![step("I loose a plague.", calls, json!([committed(2), holds("wolf-1", "hp", json!(7))]))],
        );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An enemy's Opportunity Attack on the way holds the target up, not back: it walks on afterwards.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_harpys_target_walks_on_after_an_opportunity_attack() {
    let guard = vec![
        creature("guard-1", "Door Guard", json!({"creature_type": "humanoid"})),
        hostile("guard-1", "bram"),
    ];
    let lets_go = vec![
        tool(
            "prepare_srd_coordinate_opportunity",
            json!({"reactor_state": "guard-1", "actor_can_see_target": true, "target_can_see_actor": true,
                   "take_reaction": false}),
        ),
        tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
    ];
    let (place, sent) =
        sings_to_bram("song-past-a-guard", false, lets_go, rolled(20, &[20, 2, 20, 20]), guard);
    if !in_this_shard("song-past-a-guard") {
        return;
    }
    assert_eq!(place, [-10.0, 0.0]);
    // The feet from before the attack count too.
    assert!(sent.contains("Walks 30 feet toward the song"), "{sent}");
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
            id: id.into(),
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
    let fight = |id: &str, save| Fight {
        id: id.into(),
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
    fight("chuul-poison-stays", 2).play(told(json!(["grappled", "paralyzed", "poisoned"])), |_| {});
}

/// The fear a Nalfeshnee spreads ends when its target is hurt.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn damage_ends_the_fear_of_a_nalfeshnee() {
    let d10 = || json!({"sides": 10, "value": 1});
    let rend = json!({"attack_name": "Rend", "damage_expression": "2d10", "damage_type": "slashing"});
    let fight = |id: &str, turn, more: Vec<J>| Fight {
        id: id.into(),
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
            holds("neri", "hp", json!(23)),
            holds("neri", "conditions", json!([]))
        ]),
        |_| {},
    );
}

/// A Cockatrice's bite holds its target, and the save at the end of the target's turn either frees
/// it or turns it to stone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_cockatrices_bite_turns_to_stone_at_the_second_failure() {
    let (stone, freed) = (
        "Constitution saving throw · DC 11 · failure. Petrified for 24 hours",
        "Constitution saving throw · DC 11 · success. No longer Restrained",
    );
    for (id, save, conditions, told) in
        [("cockatrice-stone", 2, json!(["petrified"]), stone), ("cockatrice-freed", 20, json!([]), freed)]
    {
        let fight = Fight {
            id: id.into(),
            prepared: vec![creature("wolf-1", "Old Comb", json!({"stat_block": "Cockatrice"}))],
            second: "neri",
            bodies: wolf_and_bard(),
            turn: vec![
                wolf_attacks(json!({"attack_name": "Petrifying Bite", "damage_expression": "d4"})),
                ends_the_turn(),
                ends_the_turn(),
            ],
            rolls: vec![d20(15), d4(1), d20(2), d20(save)],
        };
        let thrown = json!({"label": "Neri Vale · A creature's effect", "value": told, "emphasis": false,
            "equation": {"die_sides": 20, "roll": save, "modifier": 1, "total": save + 1}});
        fight.play(
            json!([committed(2), committed(4), holds("neri", "conditions", conditions)]),
            |directory| {
                let ended = cards(directory).into_iter().rfind(|card| card["title"] == "End of turn");
                let ended = ended.expect("the throw stands on the End of turn card");
                assert_eq!(ended["details"], json!([thrown]));
                assert_eq!(beside(&ended, "Saving throws"), Some(json!(1)));
                assert_eq!(beside(&ended, "Delayed spell effects"), None);
            },
        );
    }
}

/// An entry for a target its creature holds is refused on one it doesn't hold, and costs nothing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_slam_needs_a_creature_the_otyugh_holds() {
    let fight = Fight {
        id: "otyugh-holds-nobody".into(),
        prepared: vec![creature("wolf-1", "Old Maw", json!({"stat_block": "Otyugh"}))],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![
            uses("wolf-1", "Tentacle Slam", json!({"targets": ["neri"]})),
            wolf_attacks(json!({"attack_name": "Tentacle"})),
        ],
        rolls: [rolled(20, &[15]), rolled(8, &[2, 2])].concat(),
    };
    let reason = "Tentacle Slam needs a creature it has Grappled. Choose another target or action.";
    fight.play(
        json!([refused(2, reason), committed(3), holds("neri", "grappled_by", json!("wolf-1"))]),
        |_| {},
    );
}

/// How one entry is played: what the dice and the field are before it, and how many turns end after.
#[derive(Clone, Copy, Default)]
struct Way {
    saves: bool,
    charges: bool,
    bloodied: bool,
    hurt: bool,
    advantage: bool,
    /// The creature holds its target when the fight starts.
    held: bool,
    /// The target has been knocked Prone before the entry is used.
    lying: bool,
    /// A weapon that can be thrown is.
    thrown: bool,
    turns: usize,
    /// How the save made again at the end of the target's turn goes.
    again: Option<bool>,
}

/// The stat block entries the rules carry out, as SRD Lite ships them.
fn shipped_entries() -> &'static J {
    static ENTRIES: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| {
        let text =
            std::fs::read_to_string(repository().join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
        let rules = sylvia_base::yaml::safe_load(&text).unwrap().to_json().unwrap();
        rules["definitions"]["creature_entries"].clone()
    })
}

fn rating(text: &str) -> f64 {
    let (whole, part) = text.split_once('/').unwrap_or((text, "1"));
    whole.parse::<f64>().unwrap() / part.parse::<f64>().unwrap()
}

/// `rows` of damage with a 2 on every die: what they come to, and the dice in the order given.
fn twos(rows: &[J]) -> (Vec<i64>, Vec<J>) {
    let (mut amounts, mut dice) = (Vec::new(), Vec::new());
    for row in rows {
        let mut amount = row["modifier"].as_i64().unwrap();
        if let Some((count, sides)) = row["dice"].as_str().unwrap().split_once('d') {
            let count = if count.is_empty() { 1 } else { count.parse::<usize>().unwrap() };
            let sides: i64 = sides.parse().unwrap();
            amount += 2 * i64::try_from(count).unwrap();
            dice.extend((0..count).map(|_| json!({"sides": sides, "value": 2})));
        }
        amounts.push(amount);
    }
    (amounts, dice)
}

fn rows(value: &J) -> &[J] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Every way of playing `entry` that the book tells apart.
fn ways(entry: &J) -> Vec<Way> {
    let effects = rows(&entry["effects"]);
    let charges = effects.iter().any(|effect| effect["only"]["charged_feet"].is_i64());
    let needs =
        |condition: &str| effects.iter().any(|effect| effect["targets"]["has_condition"] == condition);
    let usual = Way { charges, held: needs("grappled"), lying: needs("prone"), ..Way::default() };
    let mut ways = vec![usual];
    if effects.iter().any(|effect| effect["save"].is_object()) {
        ways.push(Way { saves: true, ..usual });
    }
    if charges {
        ways.push(Way { charges: false, ..usual });
    }
    if entry["hit"]["bloodied_damage"].is_array() {
        ways.push(Way { bloodied: true, ..usual });
    }
    if entry["hit"]["advantage_damage"].is_array() {
        ways.push(Way { advantage: true, ..usual });
    }
    if entry["attack"]["advantage_if"] == "hurt" {
        ways.push(Way { hurt: true, ..usual });
    }
    if entry["attack"]["advantage_if"] == "held" {
        ways.push(Way { held: true, ..usual });
    }
    if entry["attack"]["mode"] == "either" {
        ways.push(Way { thrown: true, ..usual });
    }
    if conditions(entry, false).iter().any(saves_again) {
        ways.push(Way { turns: 2, again: Some(false), ..usual });
        ways.push(Way { turns: 2, again: Some(true), ..usual });
    }
    // A condition that ends at a turn is still there on the bard's own turn, with the fight going on, and
    // gone after the turn it ends with. (The end of a fight ends the turn under way.)
    if let Some(turns) = turns_held(entry) {
        ways.push(Way { turns: 1, ..usual });
        ways.push(Way { turns, ..usual });
    }
    ways
}

/// Whether a target with this condition saves again at the end of its turn.
fn saves_again(row: &J) -> bool {
    row["ends"]["repeats_save"] == true || row["ends"]["save_each_turn"] == true
}

/// The conditions `names` with those the book has each of them bring.
fn with_what_they_bring(names: Vec<String>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in names {
        let brings: &[&str] = match name.as_str() {
            "unconscious" => &["prone"],
            _ => &[],
        };
        for word in std::iter::once(name.as_str()).chain(brings.iter().copied()) {
            if !all.iter().any(|held| held == word) {
                all.push(word.to_owned());
            }
        }
    }
    all
}

/// How many turns end before the first condition the entry gives is over, by the turn it ends at. The
/// creature acts on its own turn and its target's turn is next.
fn turns_held(entry: &J) -> Option<usize> {
    let ends = conditions(entry, false).first().map(|row| row["ends"].clone())?;
    if ends["repeats_save"] == true {
        return None;
    }
    match (ends["whose"].as_str()?, ends["turn"].as_str()?) {
        ("source", "end") => Some(3),
        _ => Some(2),
    }
}

/// What a failed save does besides to a bard: a Medium Humanoid.
fn also_done(effect: &J) -> impl Iterator<Item = &J> {
    let fits = |only: &J| {
        only["max_size_rank"].as_i64().is_none_or(|rank| rank >= 2)
            && (only["types"].is_null() || rows(&only["types"]).contains(&json!("humanoid")))
    };
    rows(&effect["failure_also"]).iter().filter(move |also| fits(&also["only"])).map(|also| &also["outcome"])
}

/// The conditions the entry gives a target that fails its save, or one that makes it.
fn conditions(entry: &J, saves: bool) -> Vec<J> {
    let mut given = rows(&entry["hit"]["conditions"]).to_vec();
    for effect in rows(&entry["effects"]) {
        given.extend_from_slice(rows(&effect["always"]["conditions"]));
        if !saves {
            given.extend_from_slice(rows(&effect["failure"]["conditions"]));
            for also in also_done(effect) {
                given.extend_from_slice(rows(&also["conditions"]));
            }
        }
    }
    given
}

/// What went wrong when `block`'s entry `name` was played this `way`, or nothing.
fn plays_wrong(block: &str, name: &str, entry: &J, way: Way) -> Option<String> {
    let id: String = format!(
        "{block} {name} {}{}{}{}{}{}{}{}{}",
        if way.saves { "saved " } else { "" },
        if way.charges { "charged " } else { "" },
        if way.bloodied { "bloodied " } else { "" },
        if way.hurt { "hurt " } else { "" },
        if way.advantage { "advantage " } else { "" },
        if way.held { "held " } else { "" },
        if way.thrown { "thrown " } else { "" },
        way.turns,
        way.again.map_or("", |saves| if saves { " then saved" } else { " then failed" })
    )
    .to_lowercase()
    .chars()
    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
    .collect();
    if !in_this_shard(&id) {
        return None;
    }
    let attack = entry["attack"].is_object();
    let dies = entry["on_death"] == true;
    let target_bloodied = way.bloodied && entry["hit"]["bloodied_target"] == true;
    let source_bloodied = way.bloodied && !target_bloodied;
    // As many Hit Points as it takes to live through the entry, and saves good enough to make its own.
    let given = rows(&entry["effects"]).iter().flat_map(|effect| [&effect["always"], &effect["failure"]]);
    let toll: i64 = given.chain([&entry["hit"]]).flat_map(|part| twos(rows(&part["damage"])).0).sum();
    let whole = if toll < 20 { 40 } else { 200 };
    let start = if target_bloodied { whole / 2 } else { whole - i64::from(way.hurt) };
    let hardest = rows(&entry["effects"]).iter().filter_map(|effect| effect["save"]["dc"].as_i64()).max();
    let good = hardest.filter(|dc| *dc > 15).map(|dc| (dc - 19).max(0));
    let far = entry["attack"]["mode"] == "ranged" || way.thrown;
    let pulls = rows(&entry["effects"]).iter().any(|effect| effect["always"]["moves"]["toward"] == true);
    let beside = if way.charges {
        40.0
    } else if far && pulls {
        20.0
    } else if far {
        15.0
    } else {
        5.0
    };
    let (mut turn, mut dice, mut hp, mut maximum) = (Vec::new(), Vec::new(), start, whole);
    let mut lowered = Vec::new();
    if source_bloodied || dies {
        turn.push(tool(
            "resolve_srd_creature_effect",
            json!({
            "entry": "Falling Rock", "targets": ["wolf-1"], "effect": [{
                "cost": "none", "save_ability": "dexterity", "save_dc": 30,
                "damage": [{"dice": "4d6", "damage_type": "force"}]}]}),
        ));
        dice.extend([d6(6), d6(6), d6(6), d6(6), d20(2)]);
    }
    // Whoever lay on the ground before the fight has stood up when it starts.
    if way.lying {
        turn.push(tool(
            "resolve_srd_creature_effect",
            json!({
            "entry": "Loose Stones", "targets": ["neri"], "effect": [{
                "cost": "none", "save_ability": "dexterity", "save_dc": 30, "condition": "prone"}]}),
        ));
        dice.push(d20(2));
    }
    if way.charges {
        turn.push(wolf_moves_to(5.0));
    }
    if attack {
        let hit = &entry["hit"];
        let first = if way.bloodied {
            &hit["bloodied_damage"][0]
        } else if way.held && hit["held_damage"].is_array() {
            &hit["held_damage"][0]
        } else {
            &hit["damage"][0]
        };
        let none = json!({"dice": "", "modifier": 0, "damage_type": "bludgeoning"});
        let harmless = rows(&hit["damage"]).is_empty();
        let (first, printed) = if harmless { (&none, &none) } else { (first, &hit["damage"][0]) };
        let flat = printed["dice"] == "";
        let modifier = printed["modifier"].as_i64().unwrap() - i64::from(flat);
        let reach = &entry["attack"]["reach"];
        turn.push(wolf_attacks(json!({
            "attack_name": name, "attack_mode": if far { "ranged" } else { "melee" },
            "normal_range": if far { &entry["attack"]["range"] } else { reach },
            "long_range": if far { &entry["attack"]["long_range"] } else { reach },
            "attack_modifier": entry["attack"]["to_hit"], "damage_modifier": modifier,
            "damage_expression": if flat { json!("fixed-1") } else { printed["dice"].clone() },
            "damage_type": printed["damage_type"], "advantage": way.advantage})));
        dice.push(d20(15));
        if way.advantage || way.hurt || way.held {
            dice.push(d20(3));
        }
        let mut more = rows(&hit["damage"]).iter().skip(1).cloned().collect::<Vec<J>>();
        if way.advantage {
            more.extend_from_slice(rows(&hit["advantage_damage"]));
        }
        for part in [more.as_slice(), std::slice::from_ref(first)] {
            let (amounts, rolled) = twos(part);
            hp -= amounts.iter().sum::<i64>();
            dice.extend(rolled);
            for (row, amount) in part.iter().zip(amounts) {
                if hit["lowers_maximum"] == row["damage_type"] {
                    maximum -= amount;
                    lowered.push(format!("Hit Point maximum {amount} lower"));
                }
            }
        }
    } else {
        let mut aim = json!({});
        match entry["effects"][0]["targets"]["area"]["shape"].as_str() {
            Some("cone" | "line") => aim["direction"] = json!([-1, 0]),
            Some("emanation") => {}
            _ => aim["targets"] = json!(["neri"]),
        }
        if !dies {
            turn.push(uses("wolf-1", name, aim));
        }
    }
    let called = 1 + turn.len();
    let mut told = lowered;
    if let Some(feet) = entry["hit"]["moves"]["feet"].as_i64() {
        told.push(format!("Pushed {feet} feet away"));
    }
    for effect in rows(&entry["effects"]) {
        let (always, first) = twos(rows(&effect["always"]["damage"]));
        let (failed, second) = twos(rows(&effect["failure"]["damage"]));
        dice.extend(first);
        dice.extend(second);
        if effect["only"]["charged_feet"].is_i64() && !way.charges {
            continue;
        }
        hp -= always.iter().sum::<i64>();
        if effect["save"].is_object() {
            dice.push(d20(if way.saves { 19 } else { 2 }));
            hp -= failed
                .iter()
                .map(|amount| match (way.saves, &effect["half_on_success"]) {
                    (false, _) => *amount,
                    (true, J::Bool(true)) => amount / 2,
                    (true, _) => 0,
                })
                .sum::<i64>();
            told.push(if way.saves { "Saved".to_owned() } else { "Failed the save".to_owned() });
        }
        let mut moves = vec![&effect["always"]["moves"]];
        if !way.saves {
            moves.push(&effect["failure"]["moves"]);
            moves.extend(also_done(effect).map(|also| &also["moves"]));
        }
        for (toward, feet) in
            moves.iter().filter_map(|row| Some((row["toward"] == true, row["feet"].as_i64()?)))
        {
            if !toward {
                told.push(format!("Pushed {feet} feet away"));
            } else if far {
                told.push(format!("Pulled {feet} feet closer"));
            }
        }
        // Life Drain and its like: what they took is gone from the maximum too.
        let given = if way.saves { &effect["always"] } else { &effect["failure"] };
        if effect["always"]["lowers_maximum"] == "all" || given["lowers_maximum"] == "all" {
            maximum = whole - (start - hp);
            told.push(format!("Hit Point maximum {} lower", start - hp));
        }
    }
    if way.turns > 0 && !rows(&shipped_entries()[block]["at_turn_start"]).is_empty() {
        dice.push(d20(20));
    }
    let short_of_a_charge =
        !way.charges && rows(&entry["effects"]).iter().any(|effect| effect["only"]["charged_feet"].is_i64());
    let over = turns_held(entry) == Some(way.turns);
    let mut held = if short_of_a_charge || over { Vec::new() } else { conditions(entry, way.saves) };
    if let Some(saves) = way.again {
        dice.push(d20(if saves { 19 } else { 2 }));
        let next: Vec<J> = rows(&entry["effects"])
            .iter()
            .flat_map(|e| rows(&e["second_failure"]["conditions"]))
            .cloned()
            .collect();
        let over: Vec<J> = held
            .iter()
            .filter(|row| saves_again(row) && (saves || row["ends"]["save_each_turn"] != true))
            .map(|row| row["condition"].clone())
            .collect();
        held.retain(|row| !over.contains(&row["condition"]) && !over.contains(&row["ends"]["with"]));
        held.extend(if saves { Vec::new() } else { next });
    }
    let mut expect =
        vec![committed(called), holds("neri", "hp", json!(hp)), holds("neri", "max_hp", json!(maximum))];
    for row in &held {
        if row["ends"]["escape_dc"].is_i64() {
            expect.push(holds("neri", "grapple_escape_dc", row["ends"]["escape_dc"].clone()));
            expect.push(holds("neri", "grappled_by", json!("wolf-1")));
        }
    }
    let before = [(way.held, "grappled"), (way.lying, "prone")];
    let names = before.into_iter().filter(|(is, _)| *is).map(|(_, name)| name.to_owned());
    let sung = held.iter().any(|row| row["ends"]["song"] == true).then(|| "incapacitated".to_owned());
    let names = names.chain(held.iter().map(|row| row["condition"].as_str().unwrap().to_owned())).chain(sung);
    let mut names = with_what_they_bring(names.collect());
    names.sort_unstable();
    turn.extend((0..way.turns).map(|_| ends_the_turn()));
    // A used entry's recharge is rolled when the creature's turn comes round.
    if way.turns >= 2 && entry["recharge"].is_i64() {
        dice.push(d6(1));
    }
    let mut bodies = wolf_and_bard();
    // The longest push needs more of the map behind the bard than there is from its middle.
    let start_at = if attack { 0.0 } else { 40.0 };
    bodies[0]["position"] = json!([start_at + beside, 0.0, 0.0]);
    bodies[1]["position"] = json!([start_at, 0.0, 0.0]);
    let hit_points = if dies { 20 } else { 40 };
    // Once a fight is over there is time to stand up or to cut a web, so either is looked for on the bard's
    // own turn.
    let webbed = held.iter().any(|row| row["ends"]["destroyed"].is_object());
    let passes = webbed || names.iter().any(|name| name == "prone");
    if passes && way.turns.is_multiple_of(2) {
        turn.push(ends_the_turn());
    }
    let ends = way.turns != 1 && !passes;
    let fight = Fight {
        id: id.clone(),
        prepared: vec![creature(
            "wolf-1",
            "Stand-in",
            json!({"stat_block": block, "hit_points": hit_points, "speed": 40}),
        )],
        second: "neri",
        bodies,
        turn,
        rolls: dice,
    };
    let (mut unsaid, mut left) = (Vec::new(), J::Null);
    let mut before = json!({"hp": start, "max_hp": whole});
    if way.held {
        before["grappled_by"] = json!("wolf-1");
        before["grapple_escape_dc"] = json!(12);
        before["conditions"] = json!(["grappled"]);
    }
    if let Some(good) = good {
        let saves = ["strength", "dexterity", "constitution", "intelligence", "wisdom", "charisma"];
        before["saving_throw_modifiers"] = saves.into_iter().map(|save| (save, good)).collect();
    }
    let result = fight.result(&before, vec![], json!(expect), ends, |directory| {
        let cards = serde_json::to_string(&cards(directory)).unwrap();
        unsaid = told.into_iter().filter(|words| !cards.contains(words)).collect();
        left = saved_state(directory, "neri")["conditions"].clone();
    });
    if !passed(&result) {
        let result = J::Object(result);
        let mut failures = rows(&result["failures"]).to_vec();
        for step in rows(&result["steps"]) {
            failures.extend_from_slice(rows(&step["failures"]));
        }
        return Some(format!("{id}: {}", J::Array(failures)).chars().take(1500).collect());
    }
    let mut left: Vec<&str> = rows(&left).iter().filter_map(J::as_str).collect();
    left.sort_unstable();
    if left != names {
        return Some(format!("{id}: the bard is {left:?}, not {names:?}"));
    }
    (!unsaid.is_empty()).then(|| format!("{id}: no card says {unsaid:?}"))
}

/// Every entry that does more than one kind of plain damage, of every creature rated above `over` and
/// up to `most`, does what the book says, in one part of four.
fn a_quarter_of_the_entries_play_by_the_book(over: f64, most: f64, part: usize) {
    let mut wrong = Vec::new();
    let mut entries = 0;
    for (block, creature) in shipped_entries().as_object().unwrap() {
        let rated = rating(creature["challenge_rating"].as_str().unwrap());
        if rated <= over || rated > most {
            continue;
        }
        for (name, entry) in creature["entries"].as_object().unwrap() {
            let hit = &entry["hit"];
            let plain = entry["attack"].is_object()
                && rows(&entry["effects"]).is_empty()
                && hit.as_object().is_some_and(|hit| hit.len() == 1)
                && rows(&hit["damage"]).len() == 1
                && entry["attack"]["advantage_if"].is_null()
                && entry["recharge"].is_null();
            // What comes by itself as a turn starts is played near its creature, in fights of its own.
            if entry["usable"] != true || plain || entry["at_turn_start"] == true {
                continue;
            }
            entries += 1;
            if entries % 4 != part {
                continue;
            }
            wrong.extend(ways(entry).into_iter().filter_map(|way| plays_wrong(block, name, entry, way)));
        }
    }
    assert!(entries > 0);
    assert!(wrong.is_empty(), "{} played wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_weakest_creatures_entries_play_by_the_book_1() {
    a_quarter_of_the_entries_play_by_the_book(-1.0, 0.5, 0);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_weakest_creatures_entries_play_by_the_book_2() {
    a_quarter_of_the_entries_play_by_the_book(-1.0, 0.5, 1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_weakest_creatures_entries_play_by_the_book_3() {
    a_quarter_of_the_entries_play_by_the_book(-1.0, 0.5, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_weakest_creatures_entries_play_by_the_book_4() {
    a_quarter_of_the_entries_play_by_the_book(-1.0, 0.5, 3);
}

/// The next: Challenge Rating 1 and 2.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_next_creatures_entries_play_by_the_book_1() {
    a_quarter_of_the_entries_play_by_the_book(0.5, 2.0, 0);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_next_creatures_entries_play_by_the_book_2() {
    a_quarter_of_the_entries_play_by_the_book(0.5, 2.0, 1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_next_creatures_entries_play_by_the_book_3() {
    a_quarter_of_the_entries_play_by_the_book(0.5, 2.0, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_next_creatures_entries_play_by_the_book_4() {
    a_quarter_of_the_entries_play_by_the_book(0.5, 2.0, 3);
}

/// Challenge Rating 3.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strong_creatures_entries_play_by_the_book_1() {
    a_quarter_of_the_entries_play_by_the_book(2.0, 3.0, 0);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strong_creatures_entries_play_by_the_book_2() {
    a_quarter_of_the_entries_play_by_the_book(2.0, 3.0, 1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strong_creatures_entries_play_by_the_book_3() {
    a_quarter_of_the_entries_play_by_the_book(2.0, 3.0, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strong_creatures_entries_play_by_the_book_4() {
    a_quarter_of_the_entries_play_by_the_book(2.0, 3.0, 3);
}

/// Challenge Rating 4 and 5.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_stronger_creatures_entries_play_by_the_book_1() {
    a_quarter_of_the_entries_play_by_the_book(3.0, 5.0, 0);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_stronger_creatures_entries_play_by_the_book_2() {
    a_quarter_of_the_entries_play_by_the_book(3.0, 5.0, 1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_stronger_creatures_entries_play_by_the_book_3() {
    a_quarter_of_the_entries_play_by_the_book(3.0, 5.0, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_stronger_creatures_entries_play_by_the_book_4() {
    a_quarter_of_the_entries_play_by_the_book(3.0, 5.0, 3);
}

/// Challenge Rating 6 and up.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strongest_creatures_entries_play_by_the_book_1() {
    a_quarter_of_the_entries_play_by_the_book(5.0, 30.0, 0);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strongest_creatures_entries_play_by_the_book_2() {
    a_quarter_of_the_entries_play_by_the_book(5.0, 30.0, 1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strongest_creatures_entries_play_by_the_book_3() {
    a_quarter_of_the_entries_play_by_the_book(5.0, 30.0, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_strongest_creatures_entries_play_by_the_book_4() {
    a_quarter_of_the_entries_play_by_the_book(5.0, 30.0, 3);
}

/// A Steam Mephit bursts when it dies, once: not while it lives, and not a second time.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_death_burst_comes_once_with_the_death() {
    let burst = || uses("wolf-1", "Death Burst", json!({"targets": ["neri"]}));
    let fight = Fight {
        id: "mephit-bursts-once".into(),
        prepared: vec![creature(
            "wolf-1",
            "Hot Wisp",
            json!({"stat_block": "Steam Mephit", "hit_points": 20}),
        )],
        second: "neri",
        bodies: wolf_and_bard(),
        turn: vec![burst(), falling_rock("wolf-1"), burst()],
        rolls: vec![d6(6), d6(6), d6(6), d6(6), d20(2), d4(2), d4(2), d20(2)],
    };
    fight.play(
        json!([
            refused(2, "It does this when it dies."),
            committed(3),
            refused(4, "It has already done this."),
            holds("neri", "hp", json!(36))
        ]),
        |_| {},
    );
}
