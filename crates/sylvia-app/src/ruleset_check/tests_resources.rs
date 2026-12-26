//! The resource rules, each against a small ruleset written for it with one mistake. The ruleset
//! is made up for these tests: sailors on a watch, who spend stamina, loaded shots, nerve and
//! charm uses.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::admit_package_archive;

const PACKAGE: &str = "example.tidewatch";

/// The Tidewatch ruleset as Builder writes it, its resources and costs declared in full.
const SOURCE: &str = "format: 1
id: example.tidewatch
version: 1.0.0
label: Tidewatch
publisher: Example author
state_kinds:
  sailor:
    type: object
    properties:
      stamina: {type: integer}
      max_stamina: {type: integer}
      hands: {type: integer}
      loaded_shots: {type: integer}
      nerve: {type: integer}
      charms:
        type: object
        additionalProperties: {type: integer}
resources:
  stamina:
    label: Stamina
    kind: sailor
    field: stamina
    refresh: {at: turn_start, to: actor_state.max_stamina}
  shots:
    label: Loaded shot
    kind: sailor
    field: loaded_shots
    refresh: {at: turn_start, to: 0}
    refill: {from: stamina, spend: 1, gives: actor_state.hands}
  nerve:
    label: Nerve
    kind: sailor
    field: nerve
    granted_by: [take_shore_leave]
  charm_use:
    label: Charm use
    kind: sailor
    field: charms
    keyed: true
action_guarantees:
  format: 1
  boundaries:
    turn_start:
    - {tool: stand_watch, holder: sailor}
mechanic_families:
  shoot:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions: []
    spends:
    - {resource: shots, amount: 1, holder: sailor}
    effects:
    - log: {message: A shot is fired.}
    narrative: {}
  steady:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions: []
    spends:
    - one_of:
      - {resource: nerve, amount: 1, holder: sailor}
      - {resource: stamina, amount: 2, holder: sailor}
    effects:
    - log: {message: The sailor braces.}
    narrative: {}
  charm:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    - {name: charm, type: string, source: choice}
    - {name: effort, type: integer, source: choice}
    pre_conditions: []
    spends:
    - {resource: charm_use, amount: 1, holder: sailor, key: charm}
    - {resource: nerve, amount: effort, holder: sailor}
    effects:
    - log: {message: A charm is invoked.}
    narrative: {}
  watch:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions: []
    effects:
    - log: {message: A watch begins.}
    narrative: {}
  rest:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions: []
    effects:
    - set: {field: sailor.nerve, value: '3'}
    - set: {field: sailor.max_stamina, value: '6'}
    - set: {field: sailor.hands, value: '2'}
    narrative: {}
public_actions:
- name: fire_shot
  family: shoot
  description: Fire a shot.
  configure: {}
  capability: example.tidewatch.watch
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
- name: brace
  family: steady
  description: Brace against the swell.
  configure: {}
  capability: example.tidewatch.watch
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
- name: invoke_charm
  family: charm
  description: Invoke a charm.
  configure: {}
  capability: example.tidewatch.watch
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
- name: stand_watch
  family: watch
  description: Begin a sailor's watch.
  configure: {}
  capability: example.tidewatch.watch
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
- name: take_shore_leave
  family: rest
  description: Take shore leave.
  configure: {}
  capability: example.tidewatch.watch
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts: []
operating_guide: null
";

/// The rules these tests are about.
const RESOURCE_RULES: [&str; 10] = [
    "resource_invalid",
    "spends_resource_unknown",
    "spends_invalid",
    "resource_written_outside_spends",
    "control_cost_hint",
    "state_field_undeclared",
    "spends_tool_called",
    "resource_turn_start_missing",
    "turn_start_holder_invalid",
    "resource_field_shared",
];

/// Tidewatch's findings after `edit` changes its source text, every rule's.
fn all_findings_after(edit: impl FnOnce(&str) -> String) -> Vec<RulesetDiagnostic> {
    let source = edit(SOURCE);
    let compiled = compile_ruleset_source(source.as_bytes()).expect("Tidewatch compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("Tidewatch archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    let mut found = check_package(&admitted);
    let compiled = compile_ruleset_source(source.as_bytes()).expect("Tidewatch compiles");
    let record = serde_json::to_string_pretty(&compiled.draft.record).expect("a record");
    locate_record_lines(&mut found, PACKAGE, &record);
    found
}

/// Tidewatch's resource findings with `invoke_charm` paying nerve by `path_cost`, an input the
/// record declares the engine measures (an integer, or a number when `measured` says so).
fn findings_with_a_measured_cost(measured: &str) -> Vec<RulesetDiagnostic> {
    let source = SOURCE.replacen("amount: effort", "amount: path_cost", 1);
    let mut compiled = compile_ruleset_source(source.as_bytes()).expect("Tidewatch compiles");
    let tools = compiled.draft.record.get_mut("tools").and_then(|tools| tools.as_array_mut()).expect("tools");
    let charm = tools.iter_mut().find(|tool| tool["name"] == "invoke_charm").expect("invoke_charm");
    charm["input_schema"]["properties"]["path_cost"] = serde_json::json!({
        "type": measured,
        "x-sylvia-gm-fact": {"fact": "distance", "from": "sailor", "to": "sailor"},
    });
    let archive = materialize_package_archive(&[compiled.draft]).expect("Tidewatch archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    let found = check_package(&admitted);
    found.into_iter().filter(|finding| RESOURCE_RULES.contains(&finding.code.as_str())).collect()
}

/// [`all_findings_after`], of the resource rules only.
fn findings_after(edit: impl FnOnce(&str) -> String) -> Vec<RulesetDiagnostic> {
    let found = all_findings_after(edit);
    found.into_iter().filter(|finding| RESOURCE_RULES.contains(&finding.code.as_str())).collect()
}

fn replaced<'a>(find: &'a str, replace: &'a str) -> impl FnOnce(&str) -> String + 'a {
    move |text: &str| {
        assert!(text.contains(find), "Tidewatch holds {find:?}");
        text.replacen(find, replace, 1)
    }
}

/// The one finding, of rule `code`, with a file, a line and guidance.
fn only(findings: &[RulesetDiagnostic], code: &str) -> RulesetDiagnostic {
    assert_eq!(findings.len(), 1, "one finding in {findings:#?}");
    let finding = findings[0].clone();
    assert_eq!(finding.code, code, "{finding:#?}");
    assert!(finding.file.is_some(), "{finding:?} names its file");
    assert!(finding.line.is_some(), "{finding:?} names its line");
    assert!(
        finding.guidance.as_deref().is_some_and(|text| !text.is_empty()),
        "{finding:?} says what to change"
    );
    assert_eq!(finding.package_id.as_deref(), Some(PACKAGE), "{finding:?}");
    finding
}

#[test]
fn a_ruleset_whose_costs_are_declared_in_full_has_no_findings() {
    assert_eq!(all_findings_after(str::to_owned), Vec::new());
}

#[test]
fn a_resource_of_an_undeclared_kind_is_found() {
    let found = findings_after(replaced(
        "    label: Nerve\n    kind: sailor\n",
        "    label: Nerve\n    kind: gull\n",
    ));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.nerve.kind"));
    assert!(finding.message.contains("'gull'"), "{finding:?}");
}

#[test]
fn a_resource_held_by_a_whole_side_is_found_as_not_yet_declarable() {
    let found = findings_after(replaced(
        "    label: Nerve\n    kind: sailor\n",
        "    label: Nerve\n    kind: state\n",
    ));
    let finding = only(&found, "resource_invalid");
    assert!(finding.message.contains("party or side"), "{finding:?}");
}

#[test]
fn a_resource_whose_field_isnt_an_integer_is_found() {
    let found = findings_after(replaced("      nerve: {type: integer}\n", "      nerve: {type: string}\n"));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.nerve.field"));
    assert!(finding.message.contains("an integer"), "{finding:?}");
}

#[test]
fn a_keyed_resource_whose_field_isnt_a_map_of_integers_is_found() {
    let found = findings_after(replaced(
        "        additionalProperties: {type: integer}\n",
        "        additionalProperties: {type: string}\n",
    ));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.charm_use.field"));
    assert!(finding.message.contains("a map of integers"), "{finding:?}");
}

#[test]
fn a_refresh_at_another_time_is_found_as_not_yet_declarable() {
    let found =
        findings_after(replaced("refresh: {at: turn_start, to: 0}", "refresh: {at: round_start, to: 0}"));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refresh.at"));
}

#[test]
fn a_refresh_reading_past_the_holder_is_found() {
    let found = findings_after(replaced(".max_stamina}", ".max_stamina + combat.round}"));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.stamina.refresh.to"));
    assert!(finding.message.contains("'combat'"), "{finding:?}");
}

#[test]
fn a_refill_count_reading_a_field_the_kind_lacks_is_found() {
    let found = findings_after(replaced(".hands}", ".arms}"));
    let finding = only(&found, "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refill.gives"));
}

#[test]
fn a_refill_that_chains_is_found() {
    let found = findings_after(replaced(
        ".max_stamina}\n",
        ".max_stamina}\n    refill: {from: nerve, spend: 1, gives: 1}\n",
    ));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refill.from"));
    assert!(finding.message.contains("chains"), "{finding:?}");
}

/// The one count a shot's refill gives in Tidewatch.
const HANDS: &str = "actor_state.hands";

/// Tidewatch with a second source for a shot, listed after stamina.
fn refilled_also_from(source: &str) -> impl FnOnce(&str) -> String + '_ {
    move |text: &str| {
        let one = format!("{{from: stamina, spend: 1, gives: {HANDS}}}");
        assert!(text.contains(&one), "Tidewatch holds {one:?}");
        text.replacen(&one, &format!("[{one}, {source}]"), 1)
    }
}

#[test]
fn a_count_may_choose_with_if() {
    let gives = |gives: &str| findings_after(replaced(HANDS, &format!("\"{gives}\"")));
    assert_eq!(gives(&format!("if({HANDS} > 2, 2, {HANDS})")), Vec::new());
    // The branch not taken is read too, and an if takes three arguments.
    let finding = only(&gives("if(true, 1, actor_state.arms)"), "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refill.gives"));
    let finding = only(&gives("if(true, 1)"), "resource_invalid");
    assert!(finding.message.contains("doesn't parse"), "{finding:?}");
}

#[test]
fn an_if_writing_two_types_is_found_as_two_writes_are() {
    let written = |value: &str| findings_after(replaced("value: '3'", &format!("value: \"{value}\"")));
    assert_eq!(written("if(sailor.hands > 1, 3, 2)"), Vec::new());
    let found = all_findings_after(replaced("value: '3'", "value: \"if(sailor.hands > 1, 3, 'three')\""));
    let finding = only(&found, "state_field_type_undeclared");
    assert!(finding.message.contains("string"), "{finding:?}");
}

#[test]
fn a_refill_may_list_its_sources_in_order() {
    assert_eq!(all_findings_after(refilled_also_from("{from: nerve, spend: 1, gives: 1}")), Vec::new());
    // The same source again is reached when it takes less than the entry before it, or gives another count.
    let source = "{from: stamina, spend: 1, gives: 3}";
    assert_eq!(all_findings_after(refilled_also_from(source)), Vec::new());
}

#[test]
fn a_listed_refill_source_is_checked_as_a_single_one_is() {
    let found = findings_after(refilled_also_from("{from: charm_use, spend: 1, gives: 1}"));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refill[1].from"));
    assert!(finding.message.contains("keyed"), "{finding:?}");
}

#[test]
fn a_refill_entry_that_can_never_be_reached_is_found() {
    let found = findings_after(refilled_also_from(&format!("{{from: stamina, spend: 2, gives: {HANDS}}}")));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refill[1]"));
    assert!(finding.message.contains("refill[0] comes first"), "{finding:?}");
}

#[test]
fn a_tool_giving_a_resource_back_without_writing_it_is_found() {
    let found = findings_after(replaced(
        "    granted_by: [take_shore_leave]\n",
        "    granted_by: [take_shore_leave, brace]\n",
    ));
    let finding = only(&found, "resource_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.resources.nerve.granted_by[1]"));
}

/// Tidewatch with `invoke_charm` paying its nerve only `when`.
fn nerve_when(when: &str) -> impl FnOnce(&str) -> String + '_ {
    move |text: &str| {
        let always = "amount: effort, holder: sailor}";
        assert!(text.contains(always), "Tidewatch holds {always:?}");
        text.replacen(always, &format!("amount: effort, holder: sailor, when: \"{when}\"}}"), 1)
    }
}

#[test]
fn a_spend_may_apply_only_when_its_condition_over_the_inputs_holds() {
    for when in [
        "effort > 1",
        "charm == 'storm' and sailor.hands > 0",
        "effort > definitions.easy",
        "_sailor_id != ''",
    ] {
        assert_eq!(all_findings_after(nerve_when(when)), Vec::new(), "{when}");
    }
}

#[test]
fn a_spends_condition_that_doesnt_parse_is_found() {
    let finding = only(&findings_after(nerve_when("effort >")), "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].when"));
    assert!(finding.message.contains("doesn't parse"), "{finding:?}");
}

#[test]
fn a_spends_condition_reading_past_the_tools_inputs_is_found() {
    for (when, name) in [("combat.turns_running == true", "'combat'"), ("efort > 1", "'efort'")] {
        let finding = only(&findings_after(nerve_when(when)), "spends_invalid");
        assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].when"));
        assert!(finding.message.contains(name), "{finding:?}");
    }
}

#[test]
fn a_spends_condition_reading_a_field_the_kind_lacks_is_found_once() {
    let finding = only(&findings_after(nerve_when("sailor.arms > 1")), "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].when"));
}

#[test]
fn a_condition_inside_one_of_is_checked_at_its_own_place() {
    let found = findings_after(replaced(
        "{resource: stamina, amount: 2, holder: sailor}",
        "{resource: stamina, amount: 2, holder: sailor, when: tide > 1}",
    ));
    let finding = only(&found, "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.brace.spends[0].one_of[1].when"));
}

#[test]
fn a_spend_of_an_undeclared_resource_is_found() {
    let found = findings_after(replaced("{resource: shots, amount: 1", "{resource: powder, amount: 1"));
    let finding = only(&found, "spends_resource_unknown");
    assert_eq!(finding.path.as_deref(), Some("$.tools.fire_shot.spends[0].resource"));
}

#[test]
fn a_spend_whose_holder_isnt_an_input_of_the_resources_kind_is_found() {
    let found = findings_after(replaced(
        "{resource: shots, amount: 1, holder: sailor}",
        "{resource: shots, amount: 1, holder: gunner}",
    ));
    let finding = only(&found, "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.fire_shot.spends[0].holder"));
    let found = findings_after(replaced(
        "    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}\n    pre_conditions: []\n    spends:\n    - one_of:",
        "    - {name: sailor, type: entity_id, source: choice, resolve: entity}\n    pre_conditions: []\n    spends:\n    - one_of:",
    ));
    let holders: Vec<_> = found.iter().filter_map(|finding| finding.path.as_deref()).collect();
    assert_eq!(
        holders,
        ["$.tools.brace.spends[0].one_of[0].holder", "$.tools.brace.spends[0].one_of[1].holder"]
    );
}

#[test]
fn a_spend_whose_amount_is_no_integer_input_is_found() {
    let found = findings_after(replaced("amount: effort", "amount: zeal"));
    let finding = only(&found, "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].amount"));
    let found = findings_after(replaced("{name: effort, type: integer", "{name: effort, type: string"));
    only(&found, "spends_invalid");
}

#[test]
fn a_spends_amount_may_be_worked_out_from_what_a_condition_can_read() {
    let costing = |amount: &str| {
        let priced = format!("amount: '{amount}',");
        move |text: &str| replaced("amount: effort,", &priced)(text)
    };
    for amount in ["effort - 1", "if(sailor.hands > 1, 1, effort)", "definitions.easy + 1"] {
        assert_eq!(all_findings_after(costing(amount)), Vec::new(), "{amount}");
    }
    for (amount, says) in [("effort -", "doesn't parse"), ("efort - 1", "'efort'")] {
        let finding = only(&findings_after(costing(amount)), "spends_invalid");
        assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].amount"));
        assert!(finding.message.contains(says), "{finding:?}");
    }
    let finding = only(&findings_after(costing("sailor.arms - 1")), "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].amount"));
}

/// Tidewatch with `invoke_charm` paying the nerve it works out from `value`, under `name`.
fn working_out<'a>(name: &'a str, value: &'a str) -> impl FnOnce(&str) -> String + 'a {
    move |text: &str| {
        let costs = "    spends:\n    - {resource: charm_use";
        assert!(text.contains(costs) && text.contains("amount: effort,"), "Tidewatch holds {costs:?}");
        text.replacen(costs, &format!("    works_out:\n    - {{name: {name}, value: '{value}'}}\n{costs}"), 1)
            .replacen("amount: effort,", "amount: _strain,", 1)
    }
}

#[test]
fn a_spend_may_read_what_the_tool_works_out() {
    assert_eq!(all_findings_after(working_out("_strain", "effort + sailor.hands")), Vec::new());
    let finding = only(&findings_after(working_out("_effort", "effort + 1")), "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].amount"));
    let finding = only(&findings_after(working_out("_strain", "sailor.arms")), "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.works_out[0].value"));
}

/// An app that can't work a value out is told so, and doesn't play on with the wrong cost.
#[test]
fn a_ruleset_that_works_values_out_says_so() {
    let requires = |source: &str| {
        let compiled = compile_ruleset_source(source.as_bytes()).expect("Tidewatch compiles");
        compiled.required_engine_features.iter().any(|name| name == "worked_out_values.v1")
    };
    assert!(!requires(SOURCE));
    assert!(requires(&replaced("amount: effort,", "amount: effort - 1,")(SOURCE)));
    let named =
        "    works_out:\n    - {name: _strain, value: effort}\n    spends:\n    - {resource: charm_use";
    assert!(requires(&replaced("    spends:\n    - {resource: charm_use", named)(SOURCE)));
}

#[test]
fn a_spend_may_cost_an_integer_the_engine_measures() {
    assert_eq!(findings_with_a_measured_cost("integer"), Vec::new());
    let found = findings_with_a_measured_cost("number");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].path.as_deref(), Some("$.tools.invoke_charm.spends[1].amount"));
}

#[test]
fn a_keyed_spend_without_its_key_and_an_unkeyed_one_with_a_key_are_found() {
    let found = findings_after(replaced(", holder: sailor, key: charm}", ", holder: sailor}"));
    let finding = only(&found, "spends_invalid");
    assert!(finding.message.contains("keyed"), "{finding:?}");
    let found = findings_after(replaced(
        "{resource: nerve, amount: effort, holder: sailor}",
        "{resource: nerve, amount: effort, holder: sailor, key: charm}",
    ));
    let finding = only(&found, "spends_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.invoke_charm.spends[1].key"));
}

#[test]
fn a_tool_writing_a_resources_field_outside_its_cost_is_found() {
    let found = findings_after(replaced(
        "    - log: {message: The sailor braces.}\n",
        "    - log: {message: The sailor braces.}\n    - set: {field: sailor.stamina, value: '0'}\n",
    ));
    let finding = only(&found, "resource_written_outside_spends");
    assert_eq!(finding.path.as_deref(), Some("$.tools.brace.effects[1].set.field"));
    assert!(finding.message.contains("'stamina'"), "{finding:?}");
}

#[test]
fn a_control_stating_its_own_cost_in_a_package_with_resources_is_found() {
    let surface = "ui_surfaces:
- id: watch
  capability: example.tidewatch.watch
  renderer: unit_list
  source:
    kind: literal
    value: {}
  actions:
  - id: fire
    label: Fire
    intent: fire_shot
    params: {}
    bindings:
      sailor: actor
    granted_when: 'true'
    cost:
      resource: shots
operating_guide: null
";
    let found = findings_after(replaced("operating_guide: null\n", surface));
    let finding = only(&found, "control_cost_hint");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].cost"));
}

#[test]
fn a_package_without_resources_spends_through_its_own_tools() {
    let without = |text: &str| {
        let start = text.find("resources:\n").expect("resources");
        let end = text.find("mechanic_families:\n").expect("families");
        let text = format!("{}{}", &text[..start], &text[end..]);
        let mut kept = Vec::new();
        let mut spends = false;
        for line in text.lines() {
            if line == "    spends:" {
                spends = true;
            } else if spends && line.starts_with("    - ") || spends && line.starts_with("      ") {
            } else {
                spends = false;
                kept.push(line);
            }
        }
        let text = kept.join("\n") + "\n";
        text.replacen(
            "    - log: {message: The sailor braces.}\n",
            "    - log: {message: The sailor braces.}\n    - set: {field: sailor.stamina, value: sailor.stamina - 2}\n",
            1,
        )
    };
    assert_eq!(findings_after(without), Vec::new());
}

#[test]
fn a_tool_with_a_cost_called_by_another_tool_is_found() {
    let found = findings_after(replaced(
        "    - log: {message: A watch begins.}\n",
        "    - log: {message: A watch begins.}\n    - call: fire_shot\n      params: {sailor: '{_sailor_id}'}\n",
    ));
    let finding = only(&found, "spends_tool_called");
    assert_eq!(finding.path.as_deref(), Some("$.tools.stand_watch"));
    assert!(finding.message.contains("'fire_shot'"), "{finding:?}");
}

#[test]
fn a_caller_that_says_what_it_costs_answers_for_the_tools_it_calls() {
    for cost in ["[]", "[{resource: stamina, amount: 1, holder: sailor}]"] {
        let found = findings_after(|text| {
            text.replacen("  watch:\n    parameters:\n", &format!("  watch:\n    spends: {cost}\n    parameters:\n"), 1).replacen(
                "    - log: {message: A watch begins.}\n",
                "    - log: {message: A watch begins.}\n    - call: fire_shot\n      params: {sailor: '{_sailor_id}'}\n",
                1,
            )
        });
        assert_eq!(found, Vec::new(), "spends: {cost}");
    }
}

#[test]
fn a_deferred_call_of_a_tool_with_a_cost_is_not_found() {
    let found = findings_after(replaced(
        "    - log: {message: A watch begins.}\n",
        "    - log: {message: A watch begins.}\n    - defer: {call: fire_shot, params: {sailor: '{_sailor_id}'}}\n",
    ));
    assert_eq!(found, Vec::new());
}

#[test]
fn a_refresh_at_turn_start_without_a_declared_turn_start_is_found() {
    let found = findings_after(replaced(
        "    turn_start:\n    - {tool: stand_watch, holder: sailor}\n",
        "    turn_end: [stand_watch]\n",
    ));
    assert_eq!(found.len(), 2, "stamina and shots refresh at turn start: {found:#?}");
    assert!(found.iter().all(|finding| finding.code == "resource_turn_start_missing"), "{found:#?}");
    let finding = only(&found[..1], "resource_turn_start_missing");
    assert_eq!(finding.path.as_deref(), Some("$.resources.shots.refresh"));
}

#[test]
fn a_turn_start_whose_holder_has_no_declared_kind_is_found() {
    let found = findings_after(replaced(
        "    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}\n    pre_conditions: []\n    effects:\n    - log: {message: A watch begins.}",
        "    - {name: sailor, type: entity_id, source: choice, resolve: entity}\n    pre_conditions: []\n    effects:\n    - log: {message: A watch begins.}",
    ));
    let finding = only(&found, "turn_start_holder_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.action_guarantees.boundaries.turn_start[0].holder"));
}

#[test]
fn a_per_turn_field_another_kind_holds_for_itself_is_found() {
    let found = findings_after(replaced(
        "state_kinds:\n",
        "state_kinds:\n  gull:\n    type: object\n    properties:\n      stamina: {type: integer}\n",
    ));
    let finding = only(&found, "resource_field_shared");
    assert_eq!(finding.path.as_deref(), Some("$.resources.stamina.field"));
    assert!(finding.message.contains("'gull'"), "{finding:?}");
}

#[test]
fn a_tool_may_read_whether_turns_are_running() {
    let found = all_findings_after(replaced(
        "    pre_conditions: []\n    effects:\n    - log: {message: A watch begins.}",
        "    pre_conditions:\n    - {condition: combat.turns_running != true, error: A watch is already being stood., reason: A watch is already being stood.}\n    effects:\n    - log: {message: A watch begins.}",
    ));
    assert_eq!(found, Vec::new());
}
