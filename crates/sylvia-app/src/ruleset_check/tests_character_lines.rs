//! The rule about a panel's character lines, against a small ruleset made up for these tests: a
//! crew panel that lists each sailor's drills, with one mistake at a time.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::admit_package_archive;

const SOURCE: &str = "format: 1
id: example.drill-rules
version: 1.0.0
label: Drill Rules
publisher: Example author
state_kinds:
  sailor:
    type: object
    properties:
      rank: {type: integer}
mechanic_families:
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The bell rings.}
    narrative: {}
  watch:
    parameters:
    - {name: creature, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions: []
    effects:
    - set: {field: _watch, value: creature.rank}
    narrative: {}
public_actions:
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.drill-rules.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics:
- {name: work_out_watch, family: watch, description: Work out a sailor's watch., configure: {}}
definitions:
  drills:
  - {id: rowing, label: Rowing}
participant_artifacts:
- kind: sailor
  schema_id: example.drill-rules.sailor.v1
  entity_kind: sailor
  schema:
    $id: example.drill-rules.sailor.v1
    type: object
    required: [name]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      trained: {type: array, items: {type: string}}
    additionalProperties: false
  entity_state_schema: {type: object, properties: {}, additionalProperties: true}
  initial_state_calculations: []
ui_surfaces:
- id: crew
  capability: example.drill-rules.crew
  renderer: unit_list
  source:
    kind: object
    fields:
      crew: {kind: participants, kinds: [sailor]}
      character_lines:
        kind: literal
        value:
          drills:
            label: Drills
            from: definitions.drills
            text: value.label
            number: actor_state.rank
            marked: value.id in actor.data.trained
          watch:
            label: Watch
            for: creatures
            worked_out_by: work_out_watch
            from: definitions.drills
            text: value.label
            number: found._watch
            ends: value.id
            note: \"'{found._watch} hours of {value.label}'\"
  actions: []
operating_guide: null
";
const AT: &str = "$.ui_surfaces[0].source.fields.character_lines.value";

/// The findings on the panel's lines after `find` is written as `replace`.
fn findings_with(find: &str, replace: &str) -> Vec<RulesetDiagnostic> {
    assert_eq!(SOURCE.matches(find).count(), 1, "the drill ruleset holds {find:?} once");
    let compiled = compile_ruleset_source(SOURCE.replace(find, replace).as_bytes()).expect("it compiles");
    let record = serde_json::to_string_pretty(&compiled.draft.record).expect("a record");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
    let mut found = check_package(&admit_package_archive(&archive.archive).expect("it admits"));
    locate_record_lines(&mut found, "example.drill-rules", &record);
    found.retain(|finding| finding.path.as_deref().is_some_and(|path| path.starts_with(AT)));
    found
}

#[test]
fn lines_that_read_the_character_and_the_row_have_no_finding() {
    assert_eq!(findings_with("label: Drills", "label: Practice"), Vec::new());
}

#[test]
fn a_line_that_can_never_be_worked_out_is_found() {
    for (find, replace, path, says) in [
        (
            "Drills\n            from: definitions.drills\n            text: value.label",
            "Drills\n            from: definitions.drills\n            text: value.label +",
            ".drills.text",
            "doesn't parse",
        ),
        (
            "Drills\n            from: definitions",
            "Drills\n            from: state",
            ".drills.from",
            "reads 'state'",
        ),
        (
            "Drills\n            from: definitions",
            "Drills\n            from: value",
            ".drills.from",
            "reads 'value'",
        ),
        ("number: actor_state.rank", "number: actor_state.rnak", ".drills.number", "rnak"),
        ("in actor.data.trained", "in actor.data.trianed", ".drills.marked", "trianed"),
        ("ends: value.id", "lasts: value.id", "", "lasts"),
        ("for: creatures", "for: everyone", "", "everyone"),
        ("ends: value.id", "ends: \"'{found.watch} hours left'\"", ".watch.ends", "never sets"),
        ("ends: value.id", "ends: \"'Kept by {actor.name}'\"", ".watch.ends", "reads 'actor'"),
        ("ends: value.id", "ends: actor.name", ".watch.ends", "reads 'actor'"),
        ("marked: value.id in", "marked: found._watch in", ".drills.marked", "reads 'found'"),
        ("found._watch", "found.watch", ".watch.number", "never sets"),
        (
            "worked_out_by: work_out_watch",
            "worked_out_by: keep_watch",
            ".watch.worked_out_by",
            "no procedure",
        ),
        (
            "value: creature.rank}\n",
            "value: creature.rank}\n    - log: {message: The watch is set.}\n",
            ".watch.worked_out_by",
            "runs a 'log' step",
        ),
        (
            "value: creature.rank}\n",
            "value: creature.rank}\n    - set: {field: creature.rank, value: 1}\n",
            ".watch.worked_out_by",
            "changes 'creature.rank'",
        ),
        (
            "name: creature, type: entity_id",
            "name: sailor, type: entity_id",
            ".watch.worked_out_by",
            "'sailor'",
        ),
    ] {
        let found = findings_with(find, replace);
        assert_eq!(found.len(), 1, "one finding for {replace:?}: {found:#?}");
        let finding = &found[0];
        assert_eq!(finding.path.as_deref(), Some(format!("{AT}{path}").as_str()));
        assert!(finding.message.contains(says), "{finding:?}");
        assert!(finding.line.is_some() && finding.guidance.is_some(), "{finding:?}");
    }
}
