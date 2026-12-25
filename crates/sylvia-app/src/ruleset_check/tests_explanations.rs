//! The rules about a panel's explanations, against a small ruleset made up for these tests: a crew
//! panel with a bell, three conditions and two items, with one mistake at a time.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::admit_package_archive;

const SOURCE: &str = "format: 1
id: example.flag-rules
version: 1.0.0
label: Flag Rules
publisher: Example author
state_kinds:
  sailor:
    type: object
    properties:
      rank: {type: integer}
      conditions: {type: array, items: {type: string, enum: [seasick, asleep, marooned]}}
mechanic_families:
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The bell rings.}
    narrative: {}
public_actions:
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.flag-rules.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
participant_artifacts:
- kind: sailor
  schema_id: example.flag-rules.sailor.v1
  entity_kind: sailor
  schema:
    $id: example.flag-rules.sailor.v1
    type: object
    required: [name]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      trained: {type: array, items: {type: string}}
    additionalProperties: false
  entity_state_schema:
    type: object
    properties:
      conditions: {type: array, items: {type: string, enum: [seasick, asleep]}}
    additionalProperties: true
  initial_state_calculations: []
ui_surfaces:
- id: crew
  capability: example.flag-rules.crew
  renderer: unit_list
  source:
    kind: object
    fields:
      crew: {kind: participants, kinds: [sailor]}
      item_names:
        kind: literal
        value: {rope: Hemp Rope, bead: '{count} glass beads'}
      explanations:
        kind: literal
        value:
          controls: {ring: Everyone aboard wakes up.}
          conditions: {seasick: Rowing is harder., asleep: Hears nothing but the bell., marooned: Left behind.}
          items: {rope: Holds two sailors., bead: Worth a little in any port.}
  actions:
  - {id: ring, label: Ring the bell, intent: ring_bell, params: {}, bindings: {}, granted_when: actor_state.rank >= 1}
operating_guide: null
";
const AT: &str = "$.ui_surfaces[0].source.fields.explanations";

/// The findings of the two rules after `find` is written as `replace`.
fn findings_with(find: &str, replace: &str) -> Vec<RulesetDiagnostic> {
    assert_eq!(SOURCE.matches(find).count(), 1, "the flag ruleset holds {find:?} once");
    let compiled = compile_ruleset_source(SOURCE.replace(find, replace).as_bytes()).expect("it compiles");
    let record = serde_json::to_string_pretty(&compiled.draft.record).expect("a record");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
    let mut found = check_package(&admit_package_archive(&archive.archive).expect("it admits"));
    locate_record_lines(&mut found, "example.flag-rules", &record);
    found.retain(|finding| finding.code.starts_with("explanation_"));
    found
}

#[test]
fn a_ruleset_that_explains_everything_has_no_finding() {
    assert_eq!(findings_with("Everyone aboard wakes up.", "The whole crew wakes up."), Vec::new());
}

#[test]
fn a_control_condition_or_item_without_a_text_is_found_where_it_is_declared() {
    let artifact = "$.participant_artifacts[0].entity_state_schema.properties.conditions.items.enum[0]";
    let kind = "$.state_kinds.sailor.properties.conditions.items.enum[2]";
    for (find, path, says) in [
        ("ring: Everyone aboard wakes up.", "$.ui_surfaces[0].actions[0]", "the control 'ring'"),
        ("seasick: Rowing is harder., ", artifact, "the condition 'seasick'"),
        (", marooned: Left behind.", kind, "the condition 'marooned'"),
        (
            "rope: Holds two sailors., ",
            "$.ui_surfaces[0].source.fields.item_names.value.rope",
            "the item 'rope'",
        ),
    ] {
        let found = findings_with(find, "");
        assert_eq!(found.len(), 1, "one finding without {find:?}: {found:#?}");
        let finding = &found[0];
        assert_eq!((finding.code.as_str(), finding.path.as_deref()), ("explanation_missing", Some(path)));
        assert!(finding.message.contains(says), "{finding:?}");
        assert!(finding.line.is_some() && finding.guidance.is_some(), "{finding:?}");
    }
}

#[test]
fn a_ruleset_that_explains_nothing_is_told_of_each_thing_and_still_installs() {
    // One text field renamed: the package compiles, archives and admits as before.
    let found = findings_with("explanations:", "sayings:");
    let missing = found.iter().filter(|finding| finding.code == "explanation_missing").count();
    assert_eq!((found.len(), missing), (6, 6), "{found:#?}");
}

#[test]
fn a_text_no_panel_can_show_is_found() {
    for (find, replace, path, says) in [
        ("controls: {ring:", "controls: {rang: The bell., ring:", ".value.controls.rang", "no control"),
        ("rope: Holds", "rum: Warms., rope: Holds", ".value.items.rum", "no item"),
        ("asleep: Hears", "drowsy: Yawns., asleep: Hears", ".value.conditions.drowsy", "no condition"),
        ("Rowing is harder.", "'Rowing is {much} harder.'", ".value.conditions.seasick", "{much}"),
        ("Rowing is harder.", "' '", ".value.conditions.seasick", "can't be shown"),
        ("controls: {ring:", "drills: {ring:", "", "drills"),
    ] {
        let found = findings_with(find, replace);
        let path = format!("{AT}{path}");
        let finding = found.iter().find(|finding| finding.code == "explanation_invalid").expect(replace);
        assert_eq!(finding.path.as_deref(), Some(path.as_str()), "{found:#?}");
        assert!(finding.message.contains(says), "{finding:?}");
        assert!(finding.line.is_some() && finding.guidance.is_some(), "{finding:?}");
    }
}
