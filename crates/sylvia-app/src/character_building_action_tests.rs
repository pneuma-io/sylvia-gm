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
    - condition: confirm
      on_true:
      - request_choice:
          choice_id: take-rank
          prompt: '{character.data.name} earns a rank.'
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

/// The practice Ruleset, playable: its rank action, and whose wanderers are the player's.
fn playable() -> String {
    let runtime =
        RUNTIME.replace("    apply: advance_wanderer", "    apply: advance_wanderer\n    action: take_rank");
    assert_ne!(runtime, RUNTIME);
    format!(
        "{runtime}{ACTION}model_decision_boundary:
  active_actor: {{namespace: {NAMESPACE}, key: combat.active_actor}}
  actor_entities: {{namespace: {NAMESPACE}, key: entities}}
  participant_control: {{field: role, player_values: [hero]}}
  default_owner: gm
"
    )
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
        name: "take_rank".into(),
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

/// The practice wanderer in play as `ash`, whom the player plays when `role` is `hero`.
fn in_play(role: &str, picks: Json) -> MechanicContext {
    let mut wanderer = created();
    wanderer.data["role"] = json!(role);
    MechanicContext {
        campaign_id: "campaign".into(),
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
        by_player: false,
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
    let context = in_play("ally", json!({"oath": "ward"}));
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
    let lines = refusal(run(&in_play("ally", json!({}))));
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
    let context = in_play("ally", json!({"oath": "ward"}));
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
    let lines = refusal(run(&in_play("ally", json!({"oath": "mend", "boon": "bulwark", "steed": "roan"}))));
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
    let mut context = in_play("ally", json!({"oath": "ward"}));
    context.state[&format!("{NAMESPACE}.entities")]["ash"]["marks"] = json!(1);
    assert_eq!(refusal(run(&context)), ["Rank 2 needs more marks than this wanderer has (1)."]);
}

#[test]
fn an_action_that_names_two_characters_or_none_in_play_is_refused() {
    let mut two = in_play("ally", json!({"oath": "ward"}));
    two.participants.insert("bram".into(), two.participants["ash"].clone());
    two.state[&format!("{NAMESPACE}.entities")]["bram"] = json!({"rank": 1, "marks": 20});
    two.parameters["character"] = json!("bram");
    assert!(refusal(run(&two))[0].contains("must name the same character"));
}

/// The Game Master's level for a character the player plays asks the player; the player's own
/// request, and a companion's level, don't.
#[test]
fn only_a_level_the_player_did_not_ask_for_waits_for_their_answer() {
    let mut context = in_play("hero", json!({"oath": "ward"}));
    let asked = run(&context).unwrap();
    let request = asked.choice.clone().expect("the player is asked");
    assert_eq!(
        (request.choice_id.as_str(), request.prompt.as_str()),
        ("take-rank", "Ash of the Ford earns a rank.")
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
    let mut context = in_play("ally", json!({"oath": "ward"}));
    context.state[&format!("{NAMESPACE}.entities")]["ash"]["max_vigor"] = json!(40);
    let outcome = run(&context).unwrap();
    let told: Vec<_> =
        outcome.consequences.iter().filter(|entry| entry["kind"] == "character_disagreement").collect();
    assert_eq!(told.len(), 1, "{:?}", outcome.consequences);
}

/// A Ruleset that doesn't say whose characters are whose asks for each of them.
#[test]
fn without_a_control_declaration_every_level_is_confirmed() {
    let runtime = playable();
    let runtime = runtime.split("model_decision_boundary:").next().unwrap();
    let outcome = action(runtime)
        .run("take_rank", &in_play("ally", json!({"oath": "ward"})), None, Rolls::Campaign)
        .unwrap();
    assert!(outcome.choice.is_some());
}
