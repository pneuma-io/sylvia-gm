//! The one path, on a practice Ruleset written for these tests from what the format should allow.
//! It is deliberately unlike SRD Lite: no classes, ranks bought with marks, a rank that grants
//! nothing, a choice that removes something, a choice that depends on an earlier one, and a
//! creation of a written name, assigned attributes and point-bought talents.

use super::*;
use serde_json::json;

#[path = "character_building_action_tests.rs"]
mod action;
#[path = "character_building_card_tests.rs"]
mod card;

const NAMESPACE: &str = "practice.wanderers";

const RUNTIME: &str = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.wanderers}
definitions:
  attributes:
  - {id: grit, name: Grit}
  - {id: wits, name: Wits}
  - {id: nerve, name: Nerve}
  attribute_array: [3, 2, 1]
  talents:
    stealth: {name: Stealth}
    lore: {name: Lore}
    craft: {name: Craft}
  point_costs: [0, 1, 3, 6]
  starting_burdens: [debt, grudge]
  ranks:
  - {price: 0}
  - {price: 0}
  - {price: 3, oath: true}
  - {price: 5}
  - {price: 8, drop: true}
  oaths:
    mend: {name: Mending oath, grants_boon: true}
    ward: {name: Warding oath, grants_boon: false}
  boons:
    salve: {name: Salve, oath: mend}
    bulwark: {name: Bulwark, oath: ward}
    poultice: {name: Poultice, oath: mend}
character_building:
  participant_kind: wanderer
  creation:
    choices:
    - {id: name, label: Name, pick: text, max_length: 40, into: name}
    - id: attributes
      label: Attributes
      pick: assign
      values: definitions.attribute_array
      options: {from: definitions.attributes, label: option.name}
    - id: talents
      label: Talents
      pick: allocate
      points: '4'
      options: {from: definitions.talents, label: option.name, max: '3', cost: 'definitions.point_costs[amount]'}
    apply: create_wanderer
  advancement:
    level: state.rank
    maximum_level: '4'
    requires:
    - condition: state.marks >= definitions.ranks[next_level].price
      reason: 'Rank {next_level} needs more marks than this wanderer has ({state.marks}).'
    facts: survey_wanderer
    choices:
    - id: oath
      label: Oath
      label_from: facts.oath_label
      pick: one
      when: definitions.ranks[next_level].oath == true and facts.oaths_taken < 2
      options: {from: definitions.oaths, label: option.name}
      then:
      - id: boon
        label: Boon
        pick: one
        when: chosen.oath.grants_boon
        options:
          from: definitions.boons
          label: option.name
          requires:
          - {condition: 'option.oath == pick.oath', reason: '{option.name} belongs to another oath.'}
    - id: drop
      label: Burden to set down
      pick: many
      count: {min: '1', max: '1'}
      when: definitions.ranks[next_level].drop == true
      options: {from: state.burdens, label: option.id}
    apply: advance_wanderer
  derive:
  - set: {field: max_vigor, value: '4 + character.data.attributes.grit * 2 + state.rank'}
tools:
  create_wanderer:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    - {name: starting_marks, type: integer, from_state: state.starting_marks}
    effects:
    - set_participant: {participant: _character_id, field: attributes, value: picks.attributes}
    - set: {field: character_state.rank, value: '1'}
    - set: {field: character_state.marks, value: starting_marks}
    - set: {field: character_state.talents, value: picks.talents}
    - set: {field: character_state.burdens, value: definitions.starting_burdens}
    - set: {field: character_state.oaths, value: []}
  survey_wanderer:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    effects:
    - set: {field: _taken, value: '0'}
    - for_each:
        collection: character_state.oaths
        as: _oath
        do:
        - set: {field: _taken, value: '_taken + 1'}
    - set: {field: character_state.rank, value: '99'}
    - publish: {fields: {oaths_taken: _taken, oath_label: '''Oath sworn at this rank'''}}
  advance_wanderer:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    effects:
    - set: {field: _next, value: character_state.rank + 1}
    - set: {field: character_state.marks, value: 'character_state.marks - definitions.ranks[_next].price'}
    - set: {field: character_state.rank, value: _next}
    - dice: {expression: d6}
      store_as: _luck
    - set: {field: character_state.luck, value: _luck.total}
    - condition: picks.oath != null
      on_true:
      - set: {field: _oaths, value: character_state.oaths}
      - list_push: {list: _oaths, value: picks.oath}
      - set: {field: character_state.oaths, value: _oaths}
      on_false: []
    - condition: picks.boon != null
      on_true:
      - set: {field: character_state.boon, value: chosen.boon.name}
      on_false: []
    - publish: {fields: {rank: _next}}
    - condition: picks.drop != null
      on_true:
      - set: {field: character_state.burdens, value: 'without(character_state.burdens, picks.drop)'}
      on_false: []
";

fn rules() -> Rules {
    Rules::load(NAMESPACE, RUNTIME.as_bytes(), None).unwrap()
}

fn map(value: Json) -> Json {
    assert!(value.is_object());
    value
}

fn campaign() -> Json {
    map(json!({"starting_marks": 20}))
}

fn creation_picks() -> Json {
    map(json!({
        "name": "  Ash of the Ford ",
        "attributes": {"grit": 3, "wits": 1, "nerve": 2},
        "talents": {"stealth": 2, "lore": 1},
    }))
}

fn created() -> Character {
    let rules = rules();
    rules
        .apply(Stage::Creation, &rules.blank_character(), &creation_picks(), &campaign(), "seed")
        .unwrap()
        .character
}

fn codes(findings: &[Finding]) -> Vec<&'static str> {
    findings.iter().map(|finding| finding.code).collect()
}

#[test]
fn creation_offers_a_written_name_assigned_attributes_and_point_bought_talents() {
    let rules = rules();
    let offer = rules.offer(Stage::Creation, &rules.blank_character(), &json!({}), &campaign());
    assert!(offer.open, "{offer:?}");
    let kinds: Vec<(&str, &str)> =
        offer.choices.iter().map(|choice| (choice.id.as_str(), choice.pick)).collect();
    assert_eq!(kinds, [("name", "text"), ("attributes", "assign"), ("talents", "allocate")]);
    assert_eq!(offer.choices[0].max_length, Some(40));
    assert_eq!(offer.choices[1].values, Some(vec![json!(3), json!(2), json!(1)]));
    assert_eq!(offer.choices[2].points, Some(4));
    assert_eq!(
        offer.choices[2].options.iter().map(|o| (o.id.as_str(), o.max)).collect::<Vec<_>>(),
        [("stealth", Some(3)), ("lore", Some(3)), ("craft", Some(3))]
    );
}

#[test]
fn creation_applies_the_answers_and_copies_the_name() {
    let character = created();
    assert_eq!(character.kind, "wanderer");
    assert_eq!(character.data["name"], json!("Ash of the Ford"));
    assert_eq!(character.data["attributes"], json!({"grit": 3, "wits": 1, "nerve": 2}));
    assert_eq!(character.state["rank"], json!(1));
    assert_eq!(character.state["marks"], json!(20));
    assert_eq!(character.state["talents"], json!({"stealth": 2, "lore": 1}));
    assert_eq!(character.state["burdens"], json!(["debt", "grudge"]));
    // Derived after the apply tool: 4 + 3 * 2 + 1.
    assert_eq!(character.state["max_vigor"], json!(11));
}

#[test]
fn a_text_answer_never_reaches_the_rules() {
    let rules = rules();
    let applied = rules
        .apply(Stage::Creation, &rules.blank_character(), &creation_picks(), &campaign(), "seed")
        .unwrap();
    assert!(!applied.picks.get("name").is_some(), "{:?}", applied.picks);
}

#[test]
fn every_wrong_answer_is_refused_with_its_choice_what_was_given_and_what_is_allowed() {
    let rules = rules();
    let blank = rules.blank_character();
    let cases: Vec<(&str, Json, &str)> = vec![
        ("name", json!(7), "answer_type"),
        ("name", json!("   "), "text_invalid"),
        ("name", json!("x".repeat(41)), "text_invalid"),
        ("name", json!("two\nlines"), "text_invalid"),
        ("attributes", json!({"grit": 3, "wits": 3, "nerve": 1}), "assign_mismatch"),
        ("attributes", json!({"grit": 3, "wits": 2}), "assign_mismatch"),
        ("attributes", json!({"grit": 3, "wits": 2, "nerve": 1, "luck": 1}), "option_unknown"),
        ("attributes", json!(["grit"]), "answer_type"),
        ("talents", json!({"stealth": 4}), "allocation_over_max"),
        ("talents", json!({"stealth": 1, "lore": 1}), "allocation_total"),
        ("talents", json!({"sailing": 4}), "option_unknown"),
        ("talents", json!({"stealth": -1}), "answer_type"),
    ];
    for (choice, given, code) in cases {
        let mut picks = creation_picks();
        picks[choice] = given.clone();
        let refusal = rules.apply(Stage::Creation, &blank, &picks, &campaign(), "seed").unwrap_err();
        assert_eq!(codes(&refusal.findings), [code], "{choice} = {given}: {:?}", refusal.findings);
        let finding = &refusal.findings[0];
        assert_eq!(finding.choice.as_deref(), Some(choice));
        assert!(!finding.reason.is_empty());
        assert!(!finding.is_ruleset_defect());
    }
    let mut picks = creation_picks();
    picks.as_object_mut().unwrap().remove("talents");
    picks["surname"] = json!("Ford");
    let findings = rules.check(Stage::Creation, &blank, &picks, &campaign());
    assert_eq!(codes(&findings), ["choice_missing", "choice_unknown"], "{findings:?}");
    assert_eq!(findings[0].choice.as_deref(), Some("talents"));
    assert_eq!(findings[1].choice.as_deref(), Some("surname"));
    // Answers that aren't a mapping at all are one wrong answer, not a crash.
    let findings = rules.check(Stage::Creation, &blank, &json!(["Ash"]), &campaign());
    assert!(findings.iter().any(|finding| finding.code == "answer_type" && finding.choice.is_none()));
    assert!(findings.iter().all(|finding| !finding.is_ruleset_defect()));
}

#[test]
fn ranks_are_bought_with_marks_and_a_closed_offer_says_why() {
    let rules = rules();
    let mut character = created();
    character.state["marks"] = json!(2);
    let offer = rules.offer(Stage::Advancement, &character, &json!({}), &campaign());
    assert!(!offer.open);
    assert_eq!(offer.reason.as_deref(), Some("Rank 2 needs more marks than this wanderer has (2)."));
    let refusal = rules.apply(Stage::Advancement, &character, &json!({}), &campaign(), "seed").unwrap_err();
    assert_eq!(codes(&refusal.findings), ["advancement_closed"]);
    character.state["marks"] = json!(3);
    let offer = rules.offer(Stage::Advancement, &character, &json!({}), &campaign());
    assert!(offer.open, "{offer:?}");
    assert_eq!((offer.level, offer.next_level), (Some(1), Some(2)));
}

#[test]
fn a_choice_follows_the_pick_it_depends_on() {
    let rules = rules();
    let character = created();
    let offer = rules.offer(Stage::Advancement, &character, &json!({}), &campaign());
    assert_eq!(offer.choices.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["oath"]);
    let offer = rules.offer(Stage::Advancement, &character, &map(json!({"oath": "ward"})), &campaign());
    assert_eq!(offer.choices.len(), 1, "the warding oath grants no boon");
    let offer = rules.offer(Stage::Advancement, &character, &map(json!({"oath": "mend"})), &campaign());
    let boon = offer.choices.iter().find(|choice| choice.id == "boon").unwrap();
    assert_eq!(boon.parent.as_deref(), Some("oath"));
    // The label comes from the data, read by the facts tool; its writes are thrown away.
    assert_eq!(offer.choices[0].label, "Oath sworn at this rank");
    assert_eq!(character.state["rank"], json!(1));
    let bulwark = boon.options.iter().find(|option| option.id == "bulwark").unwrap();
    assert!(!bulwark.available);
    assert_eq!(bulwark.reason.as_deref(), Some("Bulwark belongs to another oath."));
    let refusal = rules
        .apply(
            Stage::Advancement,
            &character,
            &map(json!({"oath": "mend", "boon": "bulwark"})),
            &campaign(),
            "seed",
        )
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["option_unavailable"]);
    assert_eq!(refusal.findings[0].allowed, json!(["salve", "poultice"]));
    let applied = rules
        .apply(
            Stage::Advancement,
            &character,
            &map(json!({"oath": "mend", "boon": "salve"})),
            &campaign(),
            "seed",
        )
        .unwrap();
    assert_eq!(applied.character.state["oaths"], json!(["mend"]));
    assert_eq!(applied.character.state["boon"], json!("Salve"));
    assert_eq!(applied.context, json!({"rank": 2}));
    assert_eq!(applied.character.state["rank"], json!(2));
    assert_eq!(applied.character.state["marks"], json!(17));
    assert_eq!(applied.level, Some(2));
}

#[test]
fn a_rank_can_grant_nothing_and_a_rank_can_take_something_away() {
    let rules = rules();
    let built = rules
        .build(None, Some(&creation_picks()), &[map(json!({"oath": "ward"})), json!({})], &campaign(), "seed")
        .unwrap();
    let third = built.last().unwrap();
    assert_eq!(third.state["rank"], json!(3));
    let offer = rules.offer(Stage::Advancement, third, &json!({}), &campaign());
    let drop = &offer.choices[0];
    assert_eq!((drop.id.as_str(), drop.count), ("drop", Some((1, 1))));
    assert_eq!(drop.options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["debt", "grudge"]);
    let fourth =
        rules.apply(Stage::Advancement, third, &map(json!({"drop": ["debt"]})), &campaign(), "seed").unwrap();
    assert_eq!(fourth.character.state["burdens"], json!(["grudge"]));
    let refusal = rules
        .apply(Stage::Advancement, third, &map(json!({"drop": ["debt", "grudge"]})), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["count_wrong"]);
    let refusal = rules
        .apply(Stage::Advancement, third, &map(json!({"drop": ["debt", "debt"]})), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["duplicate"]);
    let offer = rules.offer(Stage::Advancement, &fourth.character, &json!({}), &campaign());
    assert!(!offer.open);
    assert_eq!(
        offer.reason.as_deref(),
        Some("This character is at the highest level these rules allow (4).")
    );
}

#[test]
fn a_choice_nothing_can_answer_is_left_out_and_reported_and_the_level_goes_ahead() {
    let rules = rules();
    let built = rules
        .build(None, Some(&creation_picks()), &[map(json!({"oath": "ward"})), json!({})], &campaign(), "seed")
        .unwrap();
    let mut third = built.last().unwrap().clone();
    third.state["burdens"] = json!([]);
    let offer = rules.offer(Stage::Advancement, &third, &json!({}), &campaign());
    // The list is shown with nothing left on it.
    assert!(offer.open && offer.choices.len() == 1, "{offer:?}");
    assert_eq!((offer.choices[0].count, offer.choices[0].asks), (Some((0, 0)), Some(1)));
    assert_eq!(codes(&offer.findings), [UNANSWERABLE]);
    let defect = &offer.findings[0];
    assert!(defect.is_ruleset_defect() && !defect.refuses());
    assert_eq!(defect.choice.as_deref(), Some("drop"));
    assert!(defect.reason.ends_with("nothing is left to choose for Burden to set down."), "{defect:?}");
    assert!(rules.check(Stage::Advancement, &third, &json!({}), &campaign()).is_empty());
    let applied = rules.apply(Stage::Advancement, &third, &json!({}), &campaign(), "seed").unwrap();
    assert_eq!(applied.character.state["rank"], json!(4));
    assert_eq!(codes(&applied.defects), [UNANSWERABLE]);
    // Picking nothing is right, and something isn't on the list.
    rules.apply(Stage::Advancement, &third, &map(json!({"drop": []})), &campaign(), "seed").unwrap();
    let refusal = rules
        .apply(Stage::Advancement, &third, &map(json!({"drop": ["debt"]})), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings)[..1], ["option_unknown"]);
}

#[test]
fn a_list_with_fewer_left_than_the_level_gives_asks_for_those() {
    let runtime = RUNTIME.replace("count: {min: '1', max: '1'}", "count: {min: '2', max: '3'}");
    assert_ne!(runtime, RUNTIME);
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let built = rules
        .build(None, Some(&creation_picks()), &[map(json!({"oath": "ward"})), json!({})], &campaign(), "seed")
        .unwrap();
    let mut third = built.last().unwrap().clone();
    let asked = |character: &Character| {
        let offer = rules.offer(Stage::Advancement, character, &json!({}), &campaign());
        assert!(offer.findings.is_empty(), "{offer:?}");
        (offer.choices[0].count, offer.choices[0].asks)
    };
    assert_eq!(asked(&third), (Some((2, 3)), None));
    third.state["burdens"] = json!(["debt"]);
    assert_eq!(asked(&third), (Some((1, 1)), Some(2)));
    let refusal = rules.apply(Stage::Advancement, &third, &json!({}), &campaign(), "seed").unwrap_err();
    assert_eq!(codes(&refusal.findings), ["choice_missing"]);
    let taken = rules
        .apply(Stage::Advancement, &third, &map(json!({"drop": ["debt"]})), &campaign(), "seed")
        .unwrap();
    assert_eq!(taken.character.state["burdens"], json!([]));
    assert!(taken.defects.is_empty(), "{:?}", taken.defects);
}

#[test]
fn a_build_is_one_character_per_step_and_repeats_with_its_seed() {
    let rules = rules();
    let levels =
        [map(json!({"oath": "mend", "boon": "poultice"})), json!({}), map(json!({"drop": ["grudge"]}))];
    let first = rules.build(None, Some(&creation_picks()), &levels, &campaign(), "seed").unwrap();
    assert_eq!(first.len(), 4);
    assert_eq!(
        first.iter().map(|c| c.state["rank"].clone()).collect::<Vec<_>>(),
        [json!(1), json!(2), json!(3), json!(4)]
    );
    assert_eq!(rules.build(None, Some(&creation_picks()), &levels, &campaign(), "seed").unwrap(), first);
    let stop = rules.build(None, Some(&creation_picks()), &[json!({})], &campaign(), "seed").unwrap_err();
    assert_eq!((stop.step, stop.built.len()), (1, 1));
    assert_eq!(codes(&stop.refusal.findings), ["choice_missing"]);
}

#[test]
fn a_refusal_by_the_apply_tool_after_the_check_is_the_rulesets() {
    let rules = rules();
    // The campaign doesn't say how many marks a wanderer starts with.
    let refusal = rules
        .apply(Stage::Creation, &rules.blank_character(), &creation_picks(), &json!({}), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["checked_then_refused"]);
    assert!(refusal.findings[0].is_ruleset_defect());
}

/// In play an expression that fails gives its own text; on a sheet that text would be saved.
#[test]
fn an_expression_that_fails_stops_the_level_and_is_named() {
    let runtime = RUNTIME.replace(
        "value: 'character_state.marks - definitions.ranks[_next].price'",
        "value: 'definitions.oaths[character_state.rank]'",
    );
    assert_ne!(runtime, RUNTIME);
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let refusal = rules
        .apply(Stage::Advancement, &created(), &json!({"oath": "ward"}), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["checked_then_refused"]);
    assert!(refusal.findings[0].reason.contains("definitions.oaths["), "{refusal:?}");
}

#[test]
fn a_saved_value_the_rules_disagree_with_keeps_its_difference_and_is_reported() {
    let rules = rules();
    let mut character = created();
    // A blessing the rules don't know about added 3.
    character.state["max_vigor"] = json!(14);
    let applied = rules
        .apply(Stage::Advancement, &character, &map(json!({"oath": "ward"})), &campaign(), "seed")
        .unwrap();
    assert_eq!(applied.character.state["max_vigor"], json!(15));
    assert_eq!(
        applied.disagreements,
        [Disagreement { field: "max_vigor".into(), saved: json!(14), rules: json!(11), reason: None }]
    );
}

#[test]
fn odd_saved_values_never_refuse_a_level() {
    let rules = rules();
    let character = created();
    let odd = [json!(null), json!("seven"), json!(-40), json!([1, 2]), json!({"x": 1}), json!(1.5)];
    // Every field but the ones this level itself reads: its rank, the marks it costs and the
    // oaths it adds to.
    let mut state_fields: Vec<String> = character
        .state
        .as_object()
        .unwrap()
        .keys()
        .filter(|key| !matches!(key.as_str(), "rank" | "marks" | "oaths"))
        .cloned()
        .collect();
    state_fields.sort();
    assert_eq!(state_fields, ["burdens", "max_vigor", "talents"]);
    for field in &state_fields {
        for value in &odd {
            let mut damaged = character.clone();
            damaged.state[field.as_str()] = value.clone();
            let applied =
                rules.apply(Stage::Advancement, &damaged, &map(json!({"oath": "ward"})), &campaign(), "seed");
            assert!(applied.is_ok(), "state.{field} = {value}: {applied:?}");
        }
    }
    for value in &odd {
        let mut damaged = character.clone();
        damaged.data["attributes"] = value.clone();
        let applied = rules
            .apply(Stage::Advancement, &damaged, &map(json!({"oath": "ward"})), &campaign(), "seed")
            .unwrap();
        // The rules can't compute the derived field from this sheet; the level applies and says so.
        assert_eq!(applied.disagreements.len(), 1, "attributes = {value}: {:?}", applied.disagreements);
        assert!(applied.disagreements[0].reason.is_some());
    }
}

#[test]
fn a_placeholder_that_reads_nothing_leaves_the_sentence_and_is_the_rulesets() {
    let runtime =
        RUNTIME.replace("'{option.name} belongs to another oath.'", "'{option.title}Not for this oath.'");
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let offer = rules.offer(Stage::Advancement, &created(), &map(json!({"oath": "mend"})), &campaign());
    let boon = offer.choices.iter().find(|choice| choice.id == "boon").unwrap();
    let bulwark = boon.options.iter().find(|option| option.id == "bulwark").unwrap();
    assert_eq!(bulwark.reason.as_deref(), Some("Not for this oath."));
    let defect = offer.findings.iter().find(|finding| finding.code == "ruleset_reason_placeholder").unwrap();
    assert!(defect.reason.contains("{option.title}") && defect.is_ruleset_defect(), "{defect:?}");
    // A defect in the wording never refuses: what is allowed is still known.
    let picks = map(json!({"oath": "mend", "boon": "salve"}));
    assert_eq!(rules.check(Stage::Advancement, &created(), &picks, &campaign()), []);
    let applied = rules.apply(Stage::Advancement, &created(), &picks, &campaign(), "seed").unwrap();
    assert_eq!(applied.character.state["boon"], json!("Salve"));
    assert_eq!(codes(&applied.defects), ["ruleset_reason_placeholder"]);
    // A closed level stays closed, with the sentence the player reads.
    let runtime = RUNTIME.replace("({state.marks})", "({state.coins})");
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let mut poor = created();
    poor.state["marks"] = json!(2);
    let refusal = rules.apply(Stage::Advancement, &poor, &json!({}), &campaign(), "seed").unwrap_err();
    assert_eq!(codes(&refusal.findings), ["advancement_closed"]);
    assert_eq!(refusal.findings[0].reason, "Rank 2 needs more marks than this wanderer has ().");
    let offer = rules.offer(Stage::Advancement, &poor, &json!({}), &campaign());
    assert_eq!(codes(&offer.findings), ["ruleset_reason_placeholder"]);
}

#[test]
fn a_result_that_cannot_be_written_is_refused_and_never_blanks_the_character() {
    // The apply tool reports a number too large to write.
    let runtime = RUNTIME.replace(
        "    - set: {field: character_state.oaths, value: []}\n",
        "    - set: {field: character_state.oaths, value: []}\n    - set: {field: _spread, value: '10.0 ** 300 * 10.0 ** 300'}\n    - publish: {fields: {spread: _spread}}\n",
    );
    assert_ne!(runtime, RUNTIME);
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let refusal = rules
        .apply(Stage::Creation, &rules.blank_character(), &creation_picks(), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["ruleset_unwritable"], "{refusal:?}");
    assert!(refusal.findings[0].is_ruleset_defect() && refusal.findings[0].refuses());
    let mut values = Dict::new();
    values.insert("vigor".into(), Value::Float(f64::NAN));
    assert!(to_json(&values).is_err());
}

#[test]
fn a_facts_tool_that_fails_closes_the_flow_and_says_why() {
    let runtime = RUNTIME.replace(
        "    - set: {field: character_state.rank, value: '99'}",
        "    - require: {condition: character_state.rank > 5, error: Not yet.}",
    );
    assert_ne!(runtime, RUNTIME);
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let offer = rules.offer(Stage::Advancement, &created(), &json!({}), &campaign());
    assert!(!offer.open);
    assert_eq!(offer.reason.as_deref(), Some("The rules couldn't work out what this character can choose."));
    assert_eq!(codes(&offer.findings), ["ruleset_facts"]);
    let refusal = rules
        .apply(Stage::Advancement, &created(), &json!({"oath": "ward"}), &campaign(), "seed")
        .unwrap_err();
    assert_eq!(codes(&refusal.findings), ["ruleset_facts"]);
}

#[test]
fn an_allocation_too_large_to_add_up_is_a_wrong_total() {
    // Without a max or a cost, each point costs one, so the amounts are summed as given.
    let runtime = RUNTIME.replace(", max: '3', cost: 'definitions.point_costs[amount]'", "");
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let mut picks = creation_picks();
    picks["talents"] = json!({"stealth": i64::MAX, "lore": 1});
    let refusal =
        rules.apply(Stage::Creation, &rules.blank_character(), &picks, &campaign(), "seed").unwrap_err();
    assert_eq!(codes(&refusal.findings), ["allocation_total"]);
}

#[test]
fn a_creation_without_choices_goes_through_the_same_path() {
    let runtime = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.table}
character_building:
  participant_kind: seat
  creation: {choices: [], apply: take_seat}
tools:
  take_seat:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    effects:
    - set: {field: character_state.points, value: '25000'}
";
    let rules = Rules::load("practice.table", runtime.as_bytes(), None).unwrap();
    let offer = rules.offer(Stage::Creation, &rules.blank_character(), &json!({}), &json!({}));
    assert!(offer.open && offer.choices.is_empty());
    let built = rules.build(None, Some(&json!({})), &[], &json!({}), "seed").unwrap();
    assert_eq!(built[0].state["points"], json!(25000));
    let offer = rules.offer(Stage::Advancement, &built[0], &json!({}), &json!({}));
    assert!(!offer.open);
    assert_eq!(offer.reason.as_deref(), Some("These rules have no advancement rules."));
}

#[test]
fn a_package_without_the_section_is_a_named_skip_and_a_broken_one_is_refused() {
    let runtime = "sylvia_gm_runtime: {format: 1, state_namespace: practice.none}\ntools:\n  noop:\n    parameters: []\n    effects:\n    - set: {field: _x, value: '1'}\n";
    assert_eq!(
        Rules::load("practice.none", runtime.as_bytes(), None).unwrap_err(),
        Unavailable::NoCharacterBuilding
    );
    let broken = RUNTIME.replace("apply: advance_wanderer", "apply: advance_wandrer");
    // Package admission refuses both; the engine's tests read the findings themselves.
    assert!(matches!(Rules::load(NAMESPACE, broken.as_bytes(), None), Err(Unavailable::Invalid(_))));
    let branching = RUNTIME.replace("when: chosen.oath.grants_boon", "when: pick.oath == 'mend'");
    assert!(matches!(Rules::load(NAMESPACE, branching.as_bytes(), None), Err(Unavailable::Invalid(_))));
}

/// The practice Ruleset's wanderer, its state declared as the kind `traveller`.
const KINDS: &str = "state_kinds:
  traveller:
    type: object
    required: [rank, marks]
    properties:
      rank: {type: integer}
      marks: {type: integer}
      talents: {type: object, additionalProperties: {type: integer}}
      burdens: {type: array, items: {type: string}}
      oaths: {type: array, items: {type: string}}
      luck: {type: integer}
      boon: {type: string}
      max_vigor: {type: integer}
";

/// `runtime` as a package whose participant names `kind` for its entity.
fn rules_naming(runtime: &str, kind: Option<&str>) -> Rules {
    let declaration = ParticipantArtifactDeclaration {
        kind: "wanderer".into(),
        schema_id: "practice.wanderer".into(),
        schema_sha256: String::new(),
        schema: json!({"type": "object"}).as_object().cloned().unwrap(),
        // What creation and the player see. Nothing a level writes is held against it.
        entity_state_schema: json!({"type": "object", "properties": {}, "additionalProperties": false})
            .as_object()
            .cloned(),
        initial_state_calculations: Vec::new(),
        initial_state_validation: None,
        entity_kind: kind.map(str::to_owned),
    };
    Rules::load(NAMESPACE, runtime.as_bytes(), Some(&declaration)).unwrap()
}

fn declared_rules(runtime: &str) -> Rules {
    rules_naming(&format!("{runtime}{KINDS}"), Some("traveller"))
}

/// The practice Ruleset whose level does one `step` more.
fn with_step(step: &str) -> String {
    RUNTIME.replace(
        "    - publish: {fields: {rank: _next}}",
        &format!("    - {step}\n    - publish: {{fields: {{rank: _next}}}}"),
    )
}

#[test]
fn a_character_who_has_played_levels_up_whatever_other_tools_wrote() {
    let rules = declared_rules(RUNTIME);
    let mut character = rules
        .apply(Stage::Creation, &rules.blank_character(), &creation_picks(), &campaign(), "seed")
        .unwrap()
        .character;
    // Play wrote a field the kind doesn't declare, and a declared one the way the kind doesn't
    // allow. Neither is this level's to answer for.
    character.state["position"] = json!({"x": 3, "y": 4});
    character.state["talents"] = json!("spent");
    let applied =
        rules.apply(Stage::Advancement, &character, &json!({"oath": "ward"}), &campaign(), "seed").unwrap();
    assert_eq!(applied.level, Some(2));
    assert_eq!(applied.character.state["position"], json!({"x": 3, "y": 4}));
    assert_eq!(applied.character.state["talents"], json!("spent"));
}

#[test]
fn what_a_level_writes_is_held_to_the_kind_the_participant_names() {
    let refused = |step: &str| {
        let refusal = declared_rules(&with_step(step))
            .apply(Stage::Advancement, &created(), &json!({"oath": "ward"}), &campaign(), "seed")
            .unwrap_err();
        assert_eq!(codes(&refusal.findings), ["ruleset_result_schema"]);
        refusal.findings[0].reason.clone()
    };
    let undeclared = refused("set: {field: character_state.scratch, value: '1'}");
    assert!(undeclared.contains("doesn't declare 'scratch'"), "{undeclared}");
    let mistyped = refused("set: {field: character_state.luck, value: '''lucky'''}");
    assert!(mistyped.contains("'luck' is string, declared as integer"), "{mistyped}");
    // Inside a field as well as at its top.
    let inside = refused("set: {field: character_state.talents.lore, value: '''much'''}");
    assert!(inside.contains("'talents.lore' is string"), "{inside}");
    // Values are held as they are: a field that may be empty needs `null` among its types.
    let empty = refused("set: {field: character_state.boon, value: 'null'}");
    assert!(empty.contains("'boon' is null, declared as string"), "{empty}");
}

/// Without a declared kind for the participant there is nothing to hold a write against, and no
/// other schema stands in.
#[test]
fn a_ruleset_that_declares_no_kind_for_its_participant_levels_unchecked() {
    let runtime = with_step("set: {field: character_state.scratch, value: '1'}");
    let with_kinds = format!("{runtime}{KINDS}");
    for rules in [
        rules_naming(&runtime, None),
        rules_naming(&runtime, Some("traveller")),
        rules_naming(&with_kinds, None),
        rules_naming(&with_kinds, Some("stranger")),
    ] {
        let applied = rules
            .apply(Stage::Advancement, &created(), &json!({"oath": "ward"}), &campaign(), "seed")
            .unwrap();
        assert_eq!(applied.character.state["scratch"], json!(1));
    }
}

#[test]
fn a_level_writes_the_fields_that_differ_and_may_not_remove_a_required_one() {
    let before = json!({"rank": 1, "marks": 3, "boon": "salve", "luck": 2});
    let after = json!({"rank": 2, "luck": 2, "oaths": []});
    assert_eq!(
        written_fields(&before, &after).into_iter().collect::<Vec<_>>(),
        ["boon", "marks", "oaths", "rank"]
    );
    let character = |state: &Json| Character { state: state.clone(), ..Character::blank("wanderer", "") };
    let refusal = declared_rules(RUNTIME).check_result(&character(&before), &character(&after)).unwrap_err();
    assert!(refusal.findings[0].reason.ends_with(": 'marks' is required and was removed"), "{refusal:?}");
}

/// The practice Ruleset where rank 2 also asks for gifts: one choice per row of the rank's
/// `gifts` table, each with its own wording, options and count.
fn gifted_rules() -> Rules {
    let runtime = RUNTIME
        .replace(
            "  - {price: 3, oath: true}",
            "  - price: 3\n    oath: true\n    gifts:\n    - {id: tongue, label: A tongue learned on the road, choose: 1, options: [river, hill, old]}\n    - {id: knack, label: Two knacks, choose: 2, options: [knots, tracks, herbs]}",
        )
        .replace(
            "    - id: drop\n",
            "    - id: gift\n      label: Gift\n      label_from: item.label\n      pick: many\n      each: {from: 'definitions.ranks[next_level].gifts', id: item.id}\n      count: {min: item.choose, max: item.choose}\n      options: {from: item.options, label: option.id}\n    - id: drop\n",
        )
        .replace(
            "    - publish: {fields: {rank: _next}}",
            "    - condition: picks.gift != null\n      on_true: [{set: {field: character_state.gifts, value: picks.gift}}]\n      on_false: []\n    - publish: {fields: {rank: _next}}",
        );
    Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap()
}

#[test]
fn a_choice_repeated_over_a_table_is_offered_once_per_row_and_answered_by_row() {
    let rules = gifted_rules();
    let character = created();
    let offer = rules.offer(Stage::Advancement, &character, &json!({"oath": "ward"}), &campaign());
    let gifts: Vec<String> = offer
        .choices
        .iter()
        .filter(|choice| choice.id == "gift")
        .map(|choice| {
            format!("{} | {} | {:?} | {}", choice.key(), choice.label, choice.count, choice.options.len())
        })
        .collect();
    assert_eq!(
        gifts,
        [
            "gift.tongue | A tongue learned on the road | Some((1, 1)) | 3",
            "gift.knack | Two knacks | Some((2, 2)) | 3",
        ]
    );
    let picks = json!({"oath": "ward", "gift": {"tongue": ["river"], "knack": ["knots", "herbs"]}});
    let applied = rules.apply(Stage::Advancement, &character, &picks, &campaign(), "seed").unwrap();
    assert_eq!(applied.character.state["gifts"], json!({"tongue": ["river"], "knack": ["knots", "herbs"]}));

    // Each row is answered and judged on its own, and findings name the row.
    let findings = rules.check(
        Stage::Advancement,
        &character,
        &json!({"oath": "ward", "gift": {"tongue": ["river"], "knack": ["knots"], "wings": ["up"]}}),
        &campaign(),
    );
    let named: Vec<(&str, Option<&str>)> =
        findings.iter().map(|finding| (finding.code, finding.choice.as_deref())).collect();
    assert!(named.contains(&("count_wrong", Some("gift.knack"))), "{named:?}");
    assert!(named.contains(&("choice_unknown", Some("gift.wings"))), "{named:?}");
    let findings = rules.check(
        Stage::Advancement,
        &character,
        &json!({"oath": "ward", "gift": {"tongue": ["river"]}}),
        &campaign(),
    );
    assert_eq!(codes(&findings), ["choice_missing"]);
    assert_eq!(findings[0].choice.as_deref(), Some("gift.knack"));
    let findings =
        rules.check(Stage::Advancement, &character, &json!({"oath": "ward", "gift": ["river"]}), &campaign());
    assert!(codes(&findings).contains(&"answer_type"), "{findings:?}");
}

/// The practice Ruleset where rank 2 also teaches `count` techniques, some of which build on
/// others.
fn techniques_offer(count: usize, picks: &Json) -> (Offer, Vec<Finding>) {
    let runtime = RUNTIME
        .replace(
            "  boons:\n",
            "  techniques:\n    stance: {name: Stance}\n    parry: {name: Parry, builds_on: [stance]}\n    riposte: {name: Riposte, builds_on: [parry]}\n    feint: {name: Feint, builds_on: [mask]}\n  boons:\n",
        )
        .replace(
            "    - id: drop\n",
            &format!("    - id: technique\n      label: Techniques\n      pick: many\n      count: {{min: '{count}', max: '{count}'}}\n      options: {{from: definitions.techniques, label: option.name, needs: option.builds_on}}\n    - id: drop\n"),
        );
    let rules = Rules::load(NAMESPACE, runtime.as_bytes(), None).unwrap();
    let character = created();
    let offer = rules.offer(Stage::Advancement, &character, picks, &campaign());
    let findings = rules.check(Stage::Advancement, &character, picks, &campaign());
    (offer, findings)
}

#[test]
fn an_option_that_builds_on_another_is_picked_with_it() {
    let reasons = |count: usize| {
        let (offer, _) = techniques_offer(count, &json!({"oath": "ward"}));
        let choice = offer.choices.into_iter().find(|choice| choice.id == "technique").unwrap();
        choice
            .options
            .into_iter()
            .map(|option| format!("{}: {}", option.id, option.reason.unwrap_or_else(|| "open".into())))
            .collect::<Vec<_>>()
    };
    // Something it builds on isn't on offer, or there is no room for everything it builds on.
    assert_eq!(
        reasons(1),
        ["stance: open", "parry: Needs Stance.", "riposte: Needs Parry.", "feint: Needs mask."]
    );
    assert_eq!(reasons(2), ["stance: open", "parry: open", "riposte: Needs Parry.", "feint: Needs mask."]);
    assert_eq!(reasons(3), ["stance: open", "parry: open", "riposte: open", "feint: Needs mask."]);

    let judged =
        |count: usize, picked: Json| techniques_offer(count, &json!({"oath": "ward", "technique": picked})).1;
    assert_eq!(judged(2, json!(["parry", "stance"])), []);
    assert_eq!(judged(3, json!(["riposte", "parry", "stance"])), []);
    let alone = judged(1, json!(["parry"]));
    assert_eq!(codes(&alone), ["option_unavailable"], "{alone:?}");
    let without = judged(2, json!(["riposte", "stance"]));
    assert_eq!(codes(&without), ["option_unavailable"], "{without:?}");
    let without = judged(3, json!(["riposte", "stance", "parry", "stance"]));
    assert!(codes(&without).contains(&"duplicate"), "{without:?}");
    // The finding names what is missing, by the ids to answer with.
    let without = judged(3, json!(["riposte", "stance"]));
    assert_eq!(codes(&without), ["option_needs", "count_wrong"], "{without:?}");
    assert_eq!(without[0].reason, "Riposte needs Parry too.");
    assert_eq!(without[0].allowed, json!(["parry"]));
}

/// The practice Ruleset whose Game Master awards the marks a rank costs.
fn with_award(earned: &str) -> String {
    let runtime = RUNTIME.replace(
        "    facts: survey_wanderer\n",
        &format!("    earned:\n{earned}    facts: survey_wanderer\n"),
    );
    assert_ne!(runtime, RUNTIME);
    runtime
}

const MARKS_AWARD: &str =
    "    - set: {field: marks, value: 'state.marks + definitions.ranks[next_level].price'}\n";

#[test]
fn an_award_leaves_the_character_what_the_next_level_reads_and_nothing_else() {
    let rules = declared_rules(&with_award(MARKS_AWARD));
    let mut poor = created();
    poor.state["marks"] = json!(0);
    assert!(!rules.offer(Stage::Advancement, &poor, &json!({}), &campaign()).open);
    let earned = rules.earn(&poor, &campaign()).unwrap();
    assert_eq!(written_fields(&poor.state, &earned.state).into_iter().collect::<Vec<_>>(), ["marks"]);
    assert_eq!(earned.state["marks"], json!(3));
    assert_eq!(earned.data, poor.data);
    let applied =
        rules.apply(Stage::Advancement, &earned, &json!({"oath": "ward"}), &campaign(), "seed").unwrap();
    assert_eq!((applied.level, &applied.character.state["marks"]), (Some(2), &json!(0)));
}

/// Each calculation reads what the ones before it set, and one whose condition is false sets
/// nothing.
#[test]
fn an_award_of_several_fields_is_worked_out_in_order() {
    let rules = Rules::load(
        NAMESPACE,
        with_award(
            "    - {set: {field: marks, value: '10'}}\n    - {set: {field: marks, value: state.marks + next_level}}\n    - {set: {field: marks, value: '0'}, condition: state.rank > 1}\n",
        )
        .as_bytes(),
        None,
    )
    .unwrap();
    assert_eq!(rules.earn(&created(), &campaign()).unwrap().state["marks"], json!(12));
}

#[test]
fn a_character_is_unchanged_where_no_award_is_needed_or_no_level_is_left() {
    let character = created();
    assert_eq!(rules().earn(&character, &campaign()).unwrap(), character);
    let rules = declared_rules(&with_award(MARKS_AWARD));
    let mut highest = created();
    highest.state["rank"] = json!(4);
    assert_eq!(rules.earn(&highest, &campaign()).unwrap(), highest);
}

#[test]
fn an_award_the_rules_cannot_make_is_refused_as_theirs() {
    let refused = |earned: &str, character: &Character| {
        let refusal = declared_rules(&with_award(earned)).earn(character, &campaign()).unwrap_err();
        assert!(refusal.findings[0].is_ruleset_defect() && refusal.findings[0].refuses(), "{refusal:?}");
        (refusal.findings[0].code, refusal.findings[0].reason.clone())
    };
    // A value that can't be worked out names the calculation.
    let (code, reason) = refused("    - set: {field: marks, value: 'state.coins + 1'}\n", &created());
    assert_eq!(code, "ruleset_award");
    assert!(reason.contains("character_building.advancement.earned[0]"), "{reason}");
    // What it sets is held to the character's declared kind, as a level's writes are.
    let (code, reason) = refused("    - set: {field: marks, value: \"'many'\"}\n", &created());
    assert_eq!(code, "ruleset_result_schema");
    assert!(reason.contains("'marks' is string, declared as integer"), "{reason}");
    let mut unranked = created();
    unranked.state["rank"] = json!("first");
    let (code, reason) = refused(MARKS_AWARD, &unranked);
    assert_eq!(code, "ruleset_award");
    assert!(reason.starts_with("character_building.advancement.level: "), "{reason}");
}

/// The practice Ruleset with `effects` as the update's tool.
fn after_update_rules(effects: &str) -> Rules {
    let runtime = RUNTIME.replace("  derive:\n", "  after_update: mend_wanderer\n  derive:\n").replace(
        "  advance_wanderer:\n",
        &format!(
            "  mend_wanderer:\n    parameters:\n    - {{name: character, resolve: participant}}\n    \
             - {{name: character_state, resolve: entity}}\n    effects:\n{effects}  advance_wanderer:\n"
        ),
    );
    declared_rules(&runtime)
}

#[test]
fn an_update_moves_what_an_earlier_version_saved_once() {
    let rules = after_update_rules(
        "    - condition: character_state.marks > 9\n      on_true:\n      - set: {field: character_state.marks, value: \
         '9'}\n      - set: {field: character_state.luck, value: '1'}\n      on_false: []\n",
    );
    let saved = created();
    let mended = rules.after_update(&saved, &campaign()).unwrap();
    let mut expected = saved.clone();
    expected.state["marks"] = json!(9);
    expected.state["luck"] = json!(1);
    assert_eq!(mended, expected);
    assert_eq!(rules.after_update(&mended, &campaign()).unwrap(), mended);
    assert_eq!(declared_rules(RUNTIME).after_update(&saved, &campaign()).unwrap(), saved);
}

/// A tool that would do more on a second update, can't work a value out, refuses or writes what the
/// rules don't allow leaves the character alone, and says what is wrong.
#[test]
fn a_faulty_update_leaves_the_character_alone() {
    for (effects, fault) in [
        (
            "    - set: {field: character_state.marks, value: character_state.marks + 1}\n",
            "a second time changes the character again",
        ),
        (
            "    - set: {field: character_state.luck, value: character_state.omens + 1}\n",
            "character_state.omens + 1",
        ),
        ("    - require: {condition: '1 > 2', error: The stars are wrong.}\n", "The stars are wrong."),
        ("    - set: {field: character_state.luck, value: '''lucky'''}\n", "'luck' is string"),
    ] {
        let refused = after_update_rules(effects).after_update(&created(), &campaign()).unwrap_err();
        assert!(refused.contains(fault), "{refused}");
    }
    // What was already wrong with the field isn't the tool's doing.
    let rules = after_update_rules("    - set: {field: character_state.talents.lore, value: '2'}\n");
    let mut saved = created();
    saved.state["talents"]["stealth"] = json!("much");
    assert_eq!(rules.after_update(&saved, &campaign()).unwrap().state["talents"]["lore"], json!(2));
}
