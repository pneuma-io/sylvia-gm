//! The control rules, each against a small ruleset written for it with one mistake. The ruleset
//! is made up for these tests: a crew panel whose one control raises a signal flag.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_base::Json;
use sylvia_domain::package_archive::admit_package_archive;

/// The flag ruleset as Builder writes it, with its one control declared in full.
const SOURCE: &str = "format: 1
id: example.watch-rules
version: 1.0.0
label: Watch Rules
publisher: Example author
mechanic_families:
  signal:
    parameters:
    - name: sailor
      type: entity_id
      source: choice
      resolve: entity
    - name: flag
      type: string
      source: choice
    - name: height
      type: integer
      source: choice
    pre_conditions:
    - condition: flag != ''
      error: Name a flag. Check input 'flag'.
      reason: Choose a flag to raise.
    effects:
    - log:
        message: A flag is raised.
    narrative: {}
public_actions:
- name: raise_flag
  family: signal
  description: Raise a signal flag.
  configure: {}
  capability: example.watch-rules.signal
  state_predicates: []
  turn_statuses:
  - open
  writers:
  - dm
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts: []
ui_surfaces:
- id: watch-crew
  capability: example.watch-rules.signal
  renderer: unit_list
  source:
    kind: literal
    value: {}
  actions:
  - id: raise-flag
    label: Raise a flag
    intent: raise_flag
    params: {}
    bindings:
      sailor: actor
    granted_when: actor_state.rank >= 1
    choices:
      flag:
        from: state.flags
        label: value
      height:
        range:
          min: '1'
          max: actor_state.rank
  - id: hail
    label: Hail the ship
    say: I hail the ship.
    granted_when: 'true'
operating_guide: null
";

/// The flag ruleset's findings after `edit` changes its source text, without the findings of
/// rules these tests aren't about (it declares no state kinds or action guarantees).
fn findings_after(edit: impl FnOnce(&str) -> String) -> Vec<RulesetDiagnostic> {
    let source = edit(SOURCE);
    let compiled = compile_ruleset_source(source.as_bytes()).expect("the flag ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("the flag ruleset archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    let mut found = check_package(&admitted);
    let record = compiled_record_text(&source);
    locate_record_lines(&mut found, "example.watch-rules", &record);
    found
        .into_iter()
        .filter(|finding| {
            !matches!(finding.code.as_str(), "action_guarantees_missing" | "state_kinds_missing")
        })
        .collect()
}

/// The compiled record's text, as a caller with the package's record locates lines in it.
fn compiled_record_text(source: &str) -> String {
    let compiled = compile_ruleset_source(source.as_bytes()).expect("the flag ruleset compiles");
    serde_json::to_string_pretty(&Json::Object(compiled.draft.record)).expect("a record")
}

fn replaced<'a>(find: &'a str, replace: &'a str) -> impl FnOnce(&str) -> String + 'a {
    move |text: &str| {
        assert!(text.contains(find), "the flag ruleset holds {find:?}");
        text.replacen(find, replace, 1)
    }
}

/// The one finding of rule `code`, with a file, a line and guidance.
fn only(findings: &[RulesetDiagnostic], code: &str) -> RulesetDiagnostic {
    let found: Vec<&RulesetDiagnostic> = findings.iter().filter(|finding| finding.code == code).collect();
    assert_eq!(found.len(), 1, "one {code} finding in {findings:#?}");
    let finding = found[0].clone();
    assert!(finding.file.is_some(), "{finding:?} names its file");
    assert!(finding.line.is_some(), "{finding:?} names its line");
    assert!(finding.guidance.as_deref().is_some_and(|text| !text.is_empty()), "{finding:?} says what to change");
    assert_eq!(finding.package_id.as_deref(), Some("example.watch-rules"), "{finding:?}");
    finding
}

#[test]
fn a_ruleset_whose_controls_are_declared_in_full_has_no_control_findings() {
    assert_eq!(findings_after(str::to_owned), Vec::new());
}

#[test]
fn a_control_without_granted_when_is_found() {
    let found = findings_after(replaced("    granted_when: actor_state.rank >= 1\n", ""));
    let finding = only(&found, "control_granted_when_missing");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0]"));
    assert!(finding.message.contains("'raise-flag'"), "{finding:?}");
}

#[test]
fn a_message_control_without_granted_when_is_found() {
    let found = findings_after(replaced("    granted_when: 'true'\n", ""));
    let finding = only(&found, "control_granted_when_missing");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[1]"));
}

#[test]
fn a_granted_when_that_doesnt_parse_is_found() {
    let found = findings_after(replaced("actor_state.rank >= 1\n", "actor_state.rank >=\n"));
    let finding = only(&found, "control_granted_when_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].granted_when"));
    assert!(finding.message.contains("doesn't parse"), "{finding:?}");
}

#[test]
fn a_granted_when_reading_more_than_the_character_is_found() {
    let found = findings_after(replaced("actor_state.rank >= 1\n", "combat.round > 1\n"));
    let finding = only(&found, "control_granted_when_invalid");
    assert!(finding.message.contains("'combat'"), "{finding:?}");
}

#[test]
fn a_required_input_no_control_fills_is_found() {
    let found = findings_after(replaced(
        "      flag:\n        from: state.flags\n        label: value\n",
        "",
    ));
    let finding = only(&found, "control_input_unfilled");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0]"));
    assert!(finding.message.contains("'flag'"), "{finding:?}");
}

#[test]
fn a_choice_for_an_input_the_tool_lacks_is_found() {
    let found = findings_after(replaced("      flag:\n        from:", "      pennant:\n        from:"));
    let invalid = only(&found, "control_choice_invalid");
    assert_eq!(invalid.path.as_deref(), Some("$.ui_surfaces[0].actions[0].choices.pennant"));
    only(&found, "control_input_unfilled");
}

#[test]
fn an_input_filled_twice_is_found() {
    let found = findings_after(replaced("    params: {}\n    bindings:", "    params:\n      flag: red\n    bindings:"));
    let finding = only(&found, "control_choice_invalid");
    assert!(finding.message.contains("filled twice"), "{finding:?}");
}

#[test]
fn a_choice_with_both_a_list_and_a_range_is_found() {
    let found = findings_after(replaced("        label: value\n", "        label: value\n        range:\n          min: '1'\n          max: '3'\n"));
    let finding = only(&found, "control_choice_invalid");
    assert!(finding.message.contains("both or neither"), "{finding:?}");
}

#[test]
fn a_choice_reading_a_name_outside_its_scope_is_found() {
    let found = findings_after(replaced("from: state.flags", "from: crew.flags"));
    let finding = only(&found, "control_choice_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].choices.flag.from"));
    assert!(finding.message.contains("'crew'"), "{finding:?}");
}

#[test]
fn a_range_limit_that_doesnt_parse_is_found() {
    let found = findings_after(replaced("max: actor_state.rank", "max: actor_state.rank +"));
    let finding = only(&found, "control_choice_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].choices.height.range.max"));
}

#[test]
fn a_precondition_of_a_tool_a_control_runs_without_a_reason_is_found() {
    let found = findings_after(replaced("      reason: Choose a flag to raise.\n", ""));
    let finding = only(&found, "precondition_reason_missing");
    assert_eq!(finding.file.as_deref(), Some(crate::package_runtime::PACKAGE_RUNTIME_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.tools.raise_flag.pre_conditions[0]"));
}
