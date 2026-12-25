//! The rule about the names a panel shows, against a small ruleset made up for these tests: a crew
//! panel whose sailors have knots to tie and stores to use up, with one name left out at a time.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use serde_json::json;
use sylvia_domain::package_archive::admit_package_archive;

const SOURCE: &str = "format: 1
id: example.knot-rules
version: 1.0.0
label: Knot Rules
publisher: Example author
state_kinds:
  sailor:
    type: object
    properties:
      conditions: {type: array, items: {type: string, enum: [soaked, 'Sea-sick']}}
      resources: {type: object, properties: {rations_1: {type: integer}, rations_2: {type: integer}}}
mechanic_families:
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The bell rings.}
    narrative: {}
public_actions:
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.knot-rules.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
definitions:
  knots: {bowline: Bowline, hunters_bend: Hunter's Bend}
  counted: {bowline: 1}
participant_artifacts:
- kind: sailor
  schema_id: example.knot-rules.sailor.v1
  entity_kind: sailor
  schema:
    $id: example.knot-rules.sailor.v1
    type: object
    required: [name]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      species: {type: string}
      skill_proficiencies: {type: array, items: {type: string, enum: [steering]}}
    additionalProperties: false
  entity_state_schema:
    type: object
    properties:
      prepared_spells: {type: array, items: {type: string, enum: [bowline, hunters_bend]}}
    additionalProperties: true
  initial_state_calculations: []
ui_surfaces:
- id: crew
  capability: example.knot-rules.crew
  renderer: unit_list
  source:
    kind: object
    fields:
      crew: {kind: participants, kinds: [sailor]}
      spell_categories: {kind: literal, value: {bowline: loop}}
      names:
        kind: literal
        value:
          spells: definitions.knots
          conditions: {soaked: Soaked}
          resources: {rations: Rations, rations_1: Day one, rations_2: Day two}
          skills: [{steering: Steering}]
          schools: {loop: Loop}
  actions: []
operating_guide: null
";
const AT: &str = "$.ui_surfaces[0].source.fields.names.value";

fn admitted(source: &str) -> AdmittedPackageArchive {
    let compiled = compile_ruleset_source(source.as_bytes()).expect("the knot ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
    admit_package_archive(&archive.archive).expect("it admits")
}

/// Each finding of these two rules after `find` is written as `replace`: its code, path and words.
fn findings_with(find: &str, replace: &str) -> Vec<(String, String, String)> {
    assert_eq!(SOURCE.matches(find).count(), 1, "the knot ruleset holds {find:?} once");
    check_package(&admitted(&SOURCE.replace(find, replace)))
        .into_iter()
        .filter(|finding| finding.code.starts_with("panel_name"))
        .map(|finding| {
            assert!(RULES.iter().any(|rule| rule.code == finding.code), "{}", finding.code);
            assert!(finding.guidance.is_some());
            (finding.code, finding.path.unwrap(), finding.message)
        })
        .collect()
}

#[test]
fn a_panel_with_a_name_for_every_id_has_no_finding() {
    assert_eq!(findings_with("label: Knot Rules", "label: Knots"), []);
}

#[test]
fn every_id_a_panel_can_show_without_a_name_is_found_where_it_is_listed() {
    let entity = "$.participant_artifacts[0].entity_state_schema.properties.prepared_spells";
    let record = "$.participant_artifacts[0].schema.properties.skill_proficiencies";
    let schools = "$.ui_surfaces[0].source.fields.spell_categories.value";
    for (find, replace, path, id) in [
        ("hunters_bend: Hunter's Bend", "reef: Reef Knot", entity, "hunters_bend"),
        (
            "conditions: {soaked: Soaked}",
            "conditions: {}",
            "$.state_kinds.sailor.properties.conditions",
            "soaked",
        ),
        ("rations_2: Day two", "other: Other", "$.state_kinds.sailor.properties.resources", "rations_2"),
        ("{rations: Rations, ", "{", "$.state_kinds.sailor.properties.resources", "rations"),
        ("{steering: Steering}", "{}", record, "steering"),
        ("schools: {loop: Loop}", "schools: {loop: ''}", schools, "loop"),
    ] {
        let found = findings_with(find, replace);
        assert_eq!(found.len(), 1, "one finding for {replace:?}: {found:#?}");
        let (code, at, message) = &found[0];
        assert_eq!((code.as_str(), at.as_str()), ("panel_name_missing", path));
        assert!(message.ends_with(&format!(": {id}")), "{message}");
    }
}

#[test]
fn a_declaration_that_gives_no_names_is_found() {
    for (replace, says) in [
        ("spells: definitions.ropes", "'definitions.ropes'"),
        ("spells: definitions.counted", "'definitions.counted'"),
        ("spells: state.knots", "'state.knots'"),
        ("knots: definitions.knots", "unknown variant `knots`"),
    ] {
        let found = findings_with("spells: definitions.knots", replace);
        let (code, at, message) = &found[0];
        assert_eq!((code.as_str(), at.as_str()), ("panel_names_invalid", AT), "{found:#?}");
        assert!(message.contains(says), "{message}");
    }
}

/// What no schema lists is found on a shipped character. Words are their own name.
#[test]
fn a_shipped_character_shows_no_id_without_a_name() {
    let admitted = admitted(SOURCE);
    let names = &names_by_package(&admitted)["example.knot-rules"];
    let found = |character| {
        check_shipped_names(&admitted.manifests[0], names, "crew.json", "$[1]", &character)
            .into_iter()
            .map(|finding| finding.path.unwrap())
            .collect::<Vec<_>>()
    };
    let named = json!({"participant": {"name": "Ann", "species": "Harbour Folk"},
                       "entity_state": {"prepared_spells": ["hunters_bend"], "resources": {"rations_1": 2}}});
    assert_eq!(found(named), Vec::<String>::new());
    let unnamed = json!({"participant": {"name": "Bo", "species": "harbour_folk"},
                         "entity_state": {"prepared_spells": ["reef"], "resources": {"rations_3": 0}}});
    assert_eq!(
        found(unnamed),
        ["$[1].entity_state.resources", "$[1].participant.species", "$[1].entity_state.prepared_spells"]
    );
}
