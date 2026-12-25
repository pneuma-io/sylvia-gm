//! The rules about a panel's character lines and a map's sides, against a small ruleset made up for
//! these tests: a crew panel that lists each sailor's drills, with one mistake at a time.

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
public_actions:
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.drill-rules.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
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
      sides:
        kind: literal
        value: {rule: ring_bell, ally: _ours, hostile: _theirs}
  actions: []
operating_guide: null
";
const AT: &str = "$.ui_surfaces[0].source.fields.character_lines.value";
const SIDES: &str = "$.ui_surfaces[0].source.fields.sides.value";

/// The findings on the panel's lines after `find` is written as `replace`.
fn findings_with(find: &str, replace: &str) -> Vec<RulesetDiagnostic> {
    assert_eq!(SOURCE.matches(find).count(), 1, "the drill ruleset holds {find:?} once");
    let compiled = compile_ruleset_source(SOURCE.replace(find, replace).as_bytes()).expect("it compiles");
    let record = serde_json::to_string_pretty(&compiled.draft.record).expect("a record");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
    let mut found = check_package(&admit_package_archive(&archive.archive).expect("it admits"));
    locate_record_lines(&mut found, "example.drill-rules", &record);
    let ours = |path: &str| path.starts_with(AT) || path.starts_with(SIDES);
    found.retain(|finding| finding.path.as_deref().is_some_and(ours));
    found
}

#[test]
fn lines_that_read_the_character_and_the_row_have_no_finding() {
    assert_eq!(findings_with("label: Drills", "label: Practice"), Vec::new());
}

#[test]
fn a_line_that_can_never_be_worked_out_is_found() {
    for (find, replace, path, says) in [
        ("text: value.label", "text: value.label +", ".drills.text", "doesn't parse"),
        ("from: definitions.drills", "from: state.drills", ".drills.from", "reads 'state'"),
        ("from: definitions.drills", "from: value.drills", ".drills.from", "reads 'value'"),
        ("number: actor_state.rank", "number: actor_state.rnak", ".drills.number", "rnak"),
        ("in actor.data.trained", "in actor.data.trianed", ".drills.marked", "trianed"),
        ("text: value.label", "words: value.label", "", "words"),
        (
            "from: definitions.drills",
            "from: {rule: whistle, for: sailor, rows: _r}",
            ".drills.from",
            "doesn't have",
        ),
        (
            "from: definitions.drills",
            "from: {rule: ring_bell, for: sailor, rows: _r}",
            ".drills.from",
            "no input",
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

#[test]
fn a_rule_for_a_maps_sides_that_cant_run_is_found() {
    for (find, replace, says) in [
        ("rule: ring_bell", "rule: ring_bells", "which the runtime doesn't have"),
        ("ally: _ours", "allies: _ours", "can't be read"),
        (
            "parameters: []",
            "parameters: [{name: rope, type: string, source: choice, required: true}]",
            "needs the input 'rope'",
        ),
    ] {
        let found = findings_with(find, replace);
        assert_eq!(found.len(), 1, "one finding for {replace:?}: {found:#?}");
        assert_eq!(found[0].path.as_deref(), Some(SIDES));
        assert!(found[0].message.contains(says) && found[0].line.is_some(), "{:?}", found[0]);
    }
}
