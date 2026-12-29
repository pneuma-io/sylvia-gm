//! A level taken by the Ruleset's own action, on the practice Ruleset: the action the page and the
//! Game Master call, run as any package tool is.

use super::*;
use crate::package_mechanic::{materialize_package_mechanic, MechanicFailure, PackageMechanic, Rolls};
use sylvia_domain::authority::{MechanicContext, MechanicOutcome, MechanicsChoiceResolution};
use sylvia_domain::package_library::ToolDeclaration;

const ACTION: &str = "
  take_rank:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, kind: creature, resolve: entity}
    - {name: picks, type: object}
    effects:
    - set: {field: _answer, value: \"'take'\"}
    - set: {field: _told, value: \"''\"}
    - for_each:
        collection: named
        as: _row
        do:
        - set: {field: _told, value: \"_told + '; ' + _row.label + if(_row.nothing_left, ' has none', ': ' + _row.text)\"}
    - condition: confirm
      on_true:
      - request_choice:
          choice_id: take-rank
          prompt: '{character.data.name} earns a rank{_told}.'
          options:
          - {id: take, label: Take it}
          - {id: keep, label: Not yet}
        store_as: _answer
      on_false: []
    - condition: _answer == 'take'
      on_true:
      - call: advance_wanderer
        params: {character: '{_character_id}', character_state: '{_character_state_id}', picks: '{picks}', chosen: '{chosen}'}
      on_false: []
    - publish: {fields: {answer: _answer, rank: character_state.rank, character_state: character_state}}
";

/// The practice Ruleset, playable: with its rank action.
fn playable() -> String {
    let runtime =
        RUNTIME.replace("    apply: advance_wanderer", "    apply: advance_wanderer\n    action: take_rank");
    assert_ne!(runtime, RUNTIME);
    format!("{runtime}{ACTION}")
}

fn participants() -> Vec<ParticipantArtifactDeclaration> {
    vec![ParticipantArtifactDeclaration {
        kind: "wanderer".into(),
        schema_id: "practice.wanderer".into(),
        schema_sha256: String::new(),
        schema: json!({"type": "object"}).as_object().cloned().unwrap(),
        entity_state_schema: None,
        initial_state_calculations: Vec::new(),
        initial_state_validation: None,
        entity_kind: None,
    }]
}

fn action(runtime: &str) -> PackageMechanic {
    public_tool(runtime, "take_rank")
}

fn public_tool(runtime: &str, name: &str) -> PackageMechanic {
    let input = json!({
        "type": "object", "additionalProperties": false,
        "required": ["character", "character_state", "picks"],
        "properties": {
            "character": {"type": "string", "x-sylvia-gm-reference": "participant"},
            "character_state": {"type": "string", "x-sylvia-gm-reference": "entity"},
            "picks": {"type": "object"}
        }
    });
    let declaration = ToolDeclaration {
        name: name.into(),
        capability: "practice.ranks".into(),
        input_schema: input.as_object().cloned().unwrap(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"0".repeat(64),
        &declaration,
        &runtime.as_bytes().to_vec(),
        &participants(),
    )
    .unwrap()
}

/// The practice wanderer in play as `ash`, whose next rank the player takes themselves.
fn in_play(picks: Json) -> MechanicContext {
    let wanderer = created();
    MechanicContext {
        campaign_id: "campaign".into(),
        campaign_revision: 1,
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: json!({
            format!("{NAMESPACE}.entities"): {"ash": wanderer.state},
            format!("{NAMESPACE}.state"): campaign(),
        })
        .as_object()
        .cloned()
        .unwrap(),
        parameters: json!({"character": "ash", "character_state": "ash", "picks": picks})
            .as_object()
            .cloned()
            .unwrap(),
        participants: json!({"ash": {"id": "ash", "kind": "wanderer", "schema_id": "practice.wanderer",
                                     "data": wanderer.data}})
        .as_object()
        .cloned()
        .unwrap(),
        choice_resolution: None,
        by_player: true,
    }
}

fn run(context: &MechanicContext) -> Result<MechanicOutcome, MechanicFailure> {
    action(&playable()).run("take_rank", context, None, Rolls::Campaign)
}

/// `ash` as the outcome leaves its state.
fn ash(outcome: &MechanicOutcome) -> Json {
    let entities = outcome.mutations.iter().find(|mutation| mutation.key == "entities");
    entities.expect("the level writes the wanderer").value["ash"].clone()
}

fn refusal(result: Result<MechanicOutcome, MechanicFailure>) -> Vec<String> {
    match result {
        Err(MechanicFailure::Rejected(error)) => error.mechanics().unwrap().refusal_reasons.clone(),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_level_taken_with_the_right_picks_is_the_one_the_path_builds() {
    let context = in_play(json!({"oath": "ward"}));
    let outcome = run(&context).unwrap();
    let state = ash(&outcome);
    assert_eq!((&state["rank"], &state["oaths"]), (&json!(2), &json!(["ward"])));
    // Worked out after the action, as after every apply.
    assert_eq!(state["max_vigor"], json!(12));
    assert_eq!(outcome.result["context"]["rank"], json!(2));
    assert_eq!(outcome.result["context"]["character_state"]["max_vigor"], json!(12));
}

/// Nothing changes, and the refusal is enough to answer from: every open choice, what each allows,
/// and what an option opens.
#[test]
fn a_level_without_picks_is_refused_with_every_open_choice_at_once() {
    let lines = refusal(run(&in_play(json!({}))));
    assert_eq!(
        lines,
        [
            "Still to choose: Oath sworn at this rank.",
            "Give every answer together in input 'picks', keyed by choice id. The open choices are:",
            "oath: one of mend (Mending oath), ward (Warding oath).",
            "If oath is mend, boon: one of salve, poultice.",
        ]
    );
}

/// A list of one opens choices as a single pick does, a row of a repeated choice included, and two
/// open choices that can't both take an option are named.
#[test]
fn what_a_list_of_one_opens_is_told_in_the_same_refusal() {
    let packs = "    - id: pack
      label: Pack
      pick: many
      each: {from: definitions.pack_rows, id: item.id}
      count: {min: '1', max: '1'}
      options: {from: definitions.packs, label: option.name}
    - id: herbs
      label: Herbs
      pick: many
      when: pick.pack != null and definitions.packs[pick.pack.road[0]].holds_herbs
      count: {min: '2', max: '2'}
      options: {from: definitions.herbs, label: option.name}
    - id: spare
      label: Spare herb
      pick: one
      when: pick.pack != null and definitions.packs[pick.pack.road[0]].holds_herbs
      options:
        from: definitions.herbs
        label: option.name
        requires:
        - {condition: 'pick.herbs == null or not (option.id in pick.herbs)', reason: '{option.name} is packed.'}
    - id: drop
";
    let tables = "definitions:
  pack_rows: [{id: road}]
  packs: {rope: {name: Rope, holds_herbs: false}, satchel: {name: Satchel, holds_herbs: true}}
  herbs: {mint: {name: Mint}, rue: {name: Rue}, sage: {name: Sage}}
";
    let runtime = playable().replace("    - id: drop\n", packs).replace("definitions:\n", tables);
    let context = in_play(json!({"oath": "ward"}));
    let lines = refusal(action(&runtime).run("take_rank", &context, None, Rolls::Campaign));
    assert_eq!(
        lines[lines.len() - 4..],
        [
            "pack.road: a list of 1 of rope, satchel.",
            "If pack.road is satchel, herbs: a list of 2 of mint, rue, sage.",
            "If pack.road is satchel, spare: one of mint, rue, sage.",
            "What spare allows depends on the answer to herbs.",
        ],
        "{lines:?}"
    );
}

#[test]
fn a_wrong_pick_is_refused_with_what_it_was_and_every_choice_still_open() {
    let lines = refusal(run(&in_play(json!({"oath": "mend", "boon": "bulwark", "steed": "roan"}))));
    assert_eq!(lines[0], "Boon: Bulwark belongs to another oath.");
    assert!(lines.contains(&"boon, given \"bulwark\": Bulwark belongs to another oath.".into()), "{lines:?}");
    assert!(lines.iter().any(|line| line.starts_with("steed, given \"roan\": ")), "{lines:?}");
    assert!(lines.contains(&"boon: one of salve, poultice.".into()), "{lines:?}");
    // The oath is answered, so it isn't asked again.
    assert!(!lines.iter().any(|line| line.starts_with("oath: ")), "{lines:?}");
}

/// A level that isn't due says why in the rules' own words.
#[test]
fn a_level_that_is_not_due_says_so() {
    let mut context = in_play(json!({"oath": "ward"}));
    context.state[&format!("{NAMESPACE}.entities")]["ash"]["marks"] = json!(1);
    assert_eq!(refusal(run(&context)), ["Rank 2 needs more marks than this wanderer has (1)."]);
}

#[test]
fn an_action_that_names_two_characters_or_none_in_play_is_refused() {
    let mut two = in_play(json!({"oath": "ward"}));
    two.participants.insert("bram".into(), two.participants["ash"].clone());
    two.state[&format!("{NAMESPACE}.entities")]["bram"] = json!({"rank": 1, "marks": 20});
    two.parameters["character"] = json!("bram");
    assert!(refusal(run(&two))[0].contains("must name the same character"));
}

/// What the question can say: every choice by its label and the picked options by their names, an amount
/// with each where the choice has them, a written answer as written, what a choice could still have
/// taken, and a choice with nothing left.
#[test]
fn the_action_is_given_every_choice_in_the_players_words() {
    let rules = rules();
    let checked = |stage: Stage, character: &Character, picks: Json| {
        let campaign = campaign();
        let checked = rules.checked(stage, character, &picks, &campaign).unwrap_or_else(|f| panic!("{f:?}"));
        to_json(&Dict::from_iter([("named".to_owned(), Value::list(checked.walk.named.clone()))])).unwrap()
            ["named"]
            .clone()
    };
    let row = |choice: &str, label: &str, options: &[&str], text: &str| {
        json!({"choice": choice, "label": label, "options": options, "text": text, "more": 0,
               "nothing_left": false})
    };
    let mut picks = creation_picks();
    picks["talents"]["craft"] = json!(0);
    assert_eq!(
        checked(Stage::Creation, &rules.blank_character(), picks),
        json!([
            row("name", "Name", &[], "Ash of the Ford"),
            row("attributes", "Attributes", &["grit", "wits", "nerve"], "Grit 3, Wits 1, Nerve 2"),
            row("talents", "Talents", &["stealth", "lore"], "Stealth 2, Lore 1"),
        ])
    );
    assert_eq!(
        checked(Stage::Advancement, &created(), json!({"oath": "mend", "boon": "salve"})),
        json!([
            row("oath", "Oath sworn at this rank", &["mend"], "Mending oath"),
            row("boon", "Boon", &["salve"], "Salve"),
        ])
    );
    let built = rules
        .build(None, Some(&creation_picks()), &[json!({"oath": "ward"}), json!({})], &campaign(), "seed")
        .unwrap();
    let mut third = built.last().unwrap().clone();
    assert_eq!(
        checked(Stage::Advancement, &third, json!({"drop": ["debt"]})),
        json!([row("drop", "Burden to set down", &["debt"], "debt")])
    );
    third.state["burdens"] = json!([]);
    let mut nothing = row("drop", "Burden to set down", &[], "");
    nothing["nothing_left"] = json!(true);
    assert_eq!(checked(Stage::Advancement, &third, json!({})), json!([nothing]));
}

/// The level the Game Master proposes asks the player, whoever plays the character; the level the
/// player takes themselves doesn't.
#[test]
fn only_a_level_the_player_did_not_ask_for_waits_for_their_answer() {
    let mut context = in_play(json!({"oath": "ward"}));
    context.by_player = false;
    let asked = run(&context).unwrap();
    let request = asked.choice.clone().expect("the player is asked");
    assert_eq!(
        (request.choice_id.as_str(), request.prompt.as_str()),
        ("take-rank", "Ash of the Ford earns a rank; Oath sworn at this rank: Warding oath.")
    );
    assert!(asked.mutations.is_empty());

    let answered = |option: &str| {
        let mut context = context.clone();
        context.choice_resolution = Some(MechanicsChoiceResolution {
            choice_id: "take-rank".into(),
            option_id: option.into(),
            expected_request: request.clone(),
            prior_answers: Vec::new(),
        });
        run(&context).unwrap()
    };
    assert_eq!(ash(&answered("take"))["max_vigor"], json!(12));
    // Kept at the rank they have: nothing is written, not even what is worked out.
    assert!(answered("keep").mutations.is_empty());

    context.by_player = true;
    assert_eq!(ash(&run(&context).unwrap())["rank"], json!(2));
}

/// A saved value the rules work out differently stays, and the result says so once.
#[test]
fn a_disagreement_is_told_with_the_result() {
    let mut context = in_play(json!({"oath": "ward"}));
    context.state[&format!("{NAMESPACE}.entities")]["ash"]["max_vigor"] = json!(40);
    let outcome = run(&context).unwrap();
    let told: Vec<_> =
        outcome.consequences.iter().filter(|entry| entry["kind"] == "character_disagreement").collect();
    assert_eq!(told.len(), 1, "{:?}", outcome.consequences);
}

const KEEPSAKES: &str = "
  survey_keepsakes:
    parameters: [{name: character, resolve: participant}, {name: character_state, resolve: entity}]
    effects:
    - publish: {fields: {missing: 'if(character_state.keepsakes == null, 2, 2 - len(character_state.keepsakes))'}}
  keep_keepsakes:
    parameters: [{name: character, resolve: participant}, {name: character_state, resolve: entity}]
    effects:
    - set: {field: _kept, value: []}
    - set: {field: _kept, value: character_state.keepsakes}
      condition: character_state.keepsakes != null
    - set: {field: '{_character_state_id}.keepsakes', value: 'joined(_kept, picks.keepsake)'}
  name_keepsakes:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    - {name: picks, type: object}
    effects:
    - call: keep_keepsakes
      params: {character: '{_character_id}', character_state: '{_character_state_id}', picks: '{picks}', chosen: '{chosen}'}
    - publish: {fields: {character_state: character_state}}
";

/// The playable practice Ruleset, whose wanderers carry two keepsakes that earlier versions never asked for.
fn with_keepsakes() -> String {
    let runtime = playable();
    let declared = "  between_levels:
    facts: survey_keepsakes
    choices:
    - id: keepsake
      label: Keepsakes
      pick: many
      when: facts.missing > 0
      count: {min: '0', max: facts.missing}
      options: {from: definitions.keepsakes, label: option.name}
    apply: keep_keepsakes
    action: name_keepsakes
  derive:
";
    let tables = "definitions:
  keepsakes: {ring: {name: Ring}, map: {name: Old map}, whistle: {name: Whistle}}
";
    let changed = runtime.replacen("  derive:\n", declared, 1).replacen("definitions:\n", tables, 1);
    assert_eq!(
        changed.len(),
        runtime.len() + declared.len() + tables.len() - "  derive:\ndefinitions:\n".len()
    );
    format!("{changed}{KEEPSAKES}")
}

/// A choice an earlier version never asked for is made outside a level, by the Ruleset's own action: some now
/// and the rest later, never more than are missing, and then there is nothing to choose. The level goes on
/// as before.
#[test]
fn a_choice_outside_a_level_is_recorded_by_its_own_action() {
    let runtime = with_keepsakes();
    let name = |context: &MechanicContext| {
        public_tool(&runtime, "name_keepsakes").run("name_keepsakes", context, None, Rolls::Campaign)
    };
    // The campaign's catalog leaves out what this says, so the Game Master is never offered the action.
    assert!(public_tool(&runtime, "name_keepsakes").runs_from_a_card_only());
    assert!(!action(&runtime).runs_from_a_card_only());
    let asks = |most: i64| {
        [
            "Still to choose: Keepsakes.".to_owned(),
            "Give every answer together in input 'picks', keyed by choice id. The open choices are:"
                .to_owned(),
            format!("keepsake: optional, a list of at most {most} of ring, map (Old map), whistle."),
        ]
    };
    assert_eq!(refusal(name(&in_play(json!({})))), asks(2));
    assert_eq!(refusal(name(&in_play(json!({"keepsake": []})))).first(), asks(2).first());
    let over = refusal(name(&in_play(json!({"keepsake": ["ring", "map", "whistle"]}))));
    assert!(over[0].starts_with("Keepsakes: "), "{over:?}");

    let state = ash(&name(&in_play(json!({"keepsake": ["map"]}))).unwrap());
    assert_eq!((&state["keepsakes"], &state["rank"]), (&json!(["map"]), &json!(1)));
    let mut later = in_play(json!({"keepsake": ["ring"]}));
    later.state[&format!("{NAMESPACE}.entities")]["ash"] = state;
    let state = ash(&name(&later).unwrap());
    assert_eq!(state["keepsakes"], json!(["map", "ring"]));
    later.state[&format!("{NAMESPACE}.entities")]["ash"] = state;
    assert_eq!(refusal(name(&later))[0], "There's nothing to choose for this character now.");

    let level = action(&runtime).run("take_rank", &in_play(json!({"oath": "ward"})), None, Rolls::Campaign);
    assert_eq!(ash(&level.unwrap())["rank"], json!(2));
}

/// A pick the rules would save empty, or not at all, is refused with the value at fault, so the player never
/// believes in a choice that isn't on the character. The same holds for a level.
#[test]
fn a_choice_the_rules_would_not_save_is_refused_and_named() {
    let refused = |runtime: &str, tool: &str, picks: Json| {
        let ran = public_tool(runtime, tool).run(tool, &in_play(picks), None, Rolls::Campaign);
        let Err(MechanicFailure::NotWorkedOut(values)) = ran else { panic!("not refused: {ran:?}") };
        let told = values.into_iter().find(|value| value.felt).expect("a value the player would miss");
        (told.rule, told.value)
    };
    let named = |rule: &str, value: &str| (rule.to_owned(), value.to_owned());
    let changed = |runtime: String, from: &str, to: &str| {
        assert_eq!(runtime.matches(from).count(), 1, "{from}");
        runtime.replace(from, to)
    };
    let saved = "joined(_kept, picks.keepsake)";
    let map = || json!({"keepsake": ["map"]});
    // The step can't work the value out, so it would save an empty one.
    let broken = changed(with_keepsakes(), saved, "joined(_kept, picks.keepsakes)");
    let value = "joined(_kept, picks.keepsakes)";
    assert_eq!(refused(&broken, "name_keepsakes", map()), named("keep_keepsakes", value));
    // Every value is worked out, and the pick isn't among what is saved.
    let forgetful = changed(with_keepsakes(), saved, "_kept");
    assert_eq!(refused(&forgetful, "name_keepsakes", map()), named("name_keepsakes", "picks.keepsake"));
    let broken = changed(playable(), "value: _oaths}", "value: 'joined(_oaths, picks.nothing)'}");
    let value = "joined(_oaths, picks.nothing)";
    assert_eq!(refused(&broken, "take_rank", json!({"oath": "ward"})), named("advance_wanderer", value));
}

/// The playable practice Ruleset, whose wanderers are asked outside a level for the oaths `most` counts.
fn with_owed_oaths(most: &str) -> String {
    let declared = "  between_levels:
    facts: survey_oaths
    choices:
    - id: oath
      label: Oaths
      pick: many
      when: facts.most > 0
      count: {min: '0', max: facts.most}
      options: {from: definitions.oaths, label: option.name}
    apply: swear_oaths
  derive:
";
    let tools = format!(
        "
  survey_oaths:
    parameters: [{{name: character, resolve: participant}}, {{name: character_state, resolve: entity}}]
    effects:
    - publish: {{fields: {{most: '{most}'}}}}
  swear_oaths:
    parameters: [{{name: character, resolve: participant}}, {{name: character_state, resolve: entity}}]
    effects:
    - set: {{field: character_state.oaths, value: picks.oath}}
"
    );
    format!("{}{tools}", playable().replacen("  derive:\n", declared, 1))
}

/// A level whose rules don't save one of its picks is refused and names it, however it was taken: by the player,
/// or by their yes to what the Game Master proposed. Not yet gives nothing, so nothing is missing.
#[test]
fn a_level_that_would_not_save_a_pick_is_refused_and_named() {
    let saves = with_owed_oaths("character_state.rank - 1 - len(character_state.oaths)");
    let forgets = saves.replacen("value: _oaths}", "value: []}", 1);
    assert_ne!(forgets, saves);
    let unsaved = |ran: Result<MechanicOutcome, MechanicFailure>| {
        let Err(MechanicFailure::NotWorkedOut(values)) = ran else { panic!("not refused: {ran:?}") };
        values.into_iter().map(|value| (value.rule, value.value)).collect::<Vec<_>>()
    };
    let named = [("take_rank".to_owned(), "picks.oath".to_owned())];
    for by_player in [true, false] {
        let mut context = in_play(json!({"oath": "ward"}));
        context.by_player = by_player;
        let run = |runtime: &str, option: &str| {
            let action = action(runtime);
            let mut context = context.clone();
            if !by_player {
                let asked = action.run("take_rank", &context, None, Rolls::Campaign).unwrap();
                context.choice_resolution = Some(MechanicsChoiceResolution {
                    choice_id: "take-rank".into(),
                    option_id: option.into(),
                    expected_request: asked.choice.expect("the player is asked"),
                    prior_answers: Vec::new(),
                });
            }
            action.run("take_rank", &context, None, Rolls::Campaign)
        };
        assert_eq!(unsaved(run(&forgets, "take")), named);
        assert_eq!(ash(&run(&saves, "take").unwrap())["oaths"], json!(["ward"]));
        if !by_player {
            assert!(run(&forgets, "keep").unwrap().mutations.is_empty());
        }
    }
}

/// A choice outside a level that may be made again and again still offers what the level gave. That is no reason to
/// refuse the level.
#[test]
fn a_level_is_not_refused_for_a_choice_that_may_be_made_again() {
    let runtime = with_owed_oaths("1");
    let taken = action(&runtime).run("take_rank", &in_play(json!({"oath": "ward"})), None, Rolls::Campaign);
    assert_eq!(ash(&taken.unwrap())["oaths"], json!(["ward"]));
}

/// The card for it is ready once something is picked, and closed when nothing is missing.
#[test]
fn the_card_for_a_choice_outside_a_level_waits_for_an_answer() {
    let rules = Rules::load(NAMESPACE, with_keepsakes().as_bytes(), None).unwrap();
    let card =
        |character: &Character, picks: Json| rules.card(Stage::BetweenLevels, character, &picks, &campaign());
    let wanderer = created();
    let first = card(&wanderer, json!({}));
    assert_eq!((first.offer.open, first.ready, first.offer.choices.len()), (true, false, 1));
    assert_eq!((first.offer.next_level, &first.missing), (None, &Vec::new()));
    assert!(card(&wanderer, json!({"keepsake": ["map"]})).ready);
    let mut whole = wanderer;
    whole.state["keepsakes"] = json!(["map", "ring"]);
    let closed = card(&whole, json!({}));
    assert_eq!((closed.offer.open, closed.ready, closed.offer.choices.len()), (false, false, 0));
}
