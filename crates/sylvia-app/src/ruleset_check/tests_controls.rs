//! The control rules, each against a small ruleset written for it with one mistake. The ruleset
//! is made up for these tests: a crew panel whose one control raises a signal flag.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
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
    findings_after_both(edit, str::to_owned)
}

/// [`findings_after`], with `edit_runtime` also changing the compiled runtime's text.
fn findings_after_both(
    edit: impl FnOnce(&str) -> String,
    edit_runtime: impl FnOnce(&str) -> String,
) -> Vec<RulesetDiagnostic> {
    let source = edit(SOURCE);
    let mut compiled = compile_ruleset_source(source.as_bytes()).expect("the flag ruleset compiles");
    let (_, bytes) = compiled
        .draft
        .payloads
        .iter_mut()
        .find(|(path, _)| path == crate::package_runtime::PACKAGE_RUNTIME_PATH)
        .expect("a runtime");
    *bytes = edit_runtime(&String::from_utf8(bytes.clone()).unwrap()).into_bytes();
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
    serde_json::to_string_pretty(&compiled.draft.record).expect("a record")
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
    assert!(
        finding.guidance.as_deref().is_some_and(|text| !text.is_empty()),
        "{finding:?} says what to change"
    );
    assert_eq!(finding.package_id.as_deref(), Some("example.watch-rules"), "{finding:?}");
    finding
}

#[test]
fn a_ruleset_whose_controls_are_declared_in_full_has_no_control_findings() {
    assert_eq!(findings_after(str::to_owned), Vec::new());
}

#[test]
fn a_control_without_granted_when_is_found() {
    let found = findings_after(replaced("    granted_when: actor", "    # granted_when: actor"));
    let finding = only(&found, "control_granted_when_missing");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0]"));
    assert!(finding.message.contains("'raise-flag'"), "{finding:?}");
}

#[test]
fn a_control_with_only_the_old_hint_is_told_what_replaces_it() {
    let hinted = replaced("    granted_when: actor", "    cost: {class: signaller} # actor");
    let found = findings_after(hinted);
    let finding = only(&found, "control_granted_when_missing");
    let guidance = finding.guidance.as_deref().unwrap_or_default();
    assert!(guidance.starts_with("Replace its cost hint with granted_when"), "{finding:?}");
}

#[test]
fn a_message_control_without_granted_when_is_found() {
    let found = findings_after(replaced("    granted_when: 'true'\n", ""));
    let finding = only(&found, "control_granted_when_missing");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[1]"));
}

#[test]
fn a_granted_when_that_doesnt_parse_is_found() {
    let found = findings_after(replaced(".rank >= 1\n", ".rank >=\n"));
    let finding = only(&found, "control_granted_when_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].granted_when"));
    assert!(finding.message.contains("doesn't parse"), "{finding:?}");
}

#[test]
fn a_granted_when_reading_more_than_the_character_is_found() {
    let found =
        findings_after(replaced("granted_when: actor", "granted_when: combat.round > 1\n    # actor"));
    let finding = only(&found, "control_granted_when_invalid");
    assert!(finding.message.contains("'combat'"), "{finding:?}");
}

#[test]
fn a_status_that_cant_be_worked_out_is_found() {
    for (words, says) in [("actor.data.name +", "doesn't parse"), ("crew.name", "'crew'")] {
        let status = format!("    granted_when: actor_state.rank >= 1\n    status:\n      text: {words}\n");
        let found = findings_after(replaced("    granted_when: actor_state.rank >= 1\n", &status));
        let finding = only(&found, "control_status_invalid");
        assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].status.text"));
        assert!(finding.message.contains(says), "{finding:?}");
    }
}

/// Only a panel that draws characters can keep a line on one.
#[test]
fn a_status_on_a_panel_without_character_cards_is_found() {
    let status = "    granted_when: actor_state.rank >= 1\n    status:\n      text: actor.data.name\n";
    let found = findings_after(|source| {
        let source = replaced("    granted_when: actor_state.rank >= 1\n", status)(source);
        replaced("renderer: unit_list", "renderer: tactical_grid")(&source)
    });
    let finding = found.iter().find(|finding| finding.code == "control_status_invalid").expect("a finding");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].status"));
}

#[test]
fn a_caution_that_cant_be_shown_is_found() {
    for (caution, says) in [
        ("{per: flag, when: flag == 'red', text: Red calls for help.}", None),
        ("{when: flag == 'red', text: Red calls for help.}", Some("hasn't picked")),
        ("{per: height, when: height > 2, text: 'High, under {flag}.'}", Some("hasn't picked")),
        ("{per: mast, when: 'true', text: Mind the mast.}", Some("isn't one of its inputs")),
        ("{when: sailor.rank >, text: Mind the mast.}", Some("doesn't parse")),
        ("{when: sailor.rank > 1}", Some("needs when and text")),
    ] {
        let declared = format!(
            "    narrative: {{}}\n    metadata:\n      player_notes:\n        cautions:\n        - {caution}\n"
        );
        let found = findings_after(replaced("    narrative: {}\n", &declared));
        let Some(says) = says else {
            assert_eq!(found, Vec::new(), "{caution}");
            continue;
        };
        let finding = only(&found, "control_caution_invalid");
        assert!(finding.message.contains(says), "{finding:?}");
    }
}

#[test]
fn a_help_that_cant_be_worked_out_is_found() {
    for (helps, says) in [
        ("{per: flag, when: flag == 'red'}", None),
        ("{when: 'true'}", None),
        ("{per: mast, when: 'true'}", Some("isn't one of its inputs")),
        ("{per: flag, when: flag == 'red' and sailor.rank > 1}", Some("reads 'sailor'")),
        ("{when: flag == 'red'}", Some("reads 'flag'")),
        ("{when: flag ==}", Some("needs a condition")),
        ("{per: flag}", Some("needs a condition")),
        ("{when: 'true', text: Helps.}", Some("needs a condition")),
    ] {
        let declared =
            format!("    narrative: {{}}\n    metadata:\n      player_notes:\n        helps: {helps}\n");
        let found = findings_after(replaced("    narrative: {}\n", &declared));
        let Some(says) = says else {
            assert_eq!(found, Vec::new(), "{helps}");
            continue;
        };
        let finding = only(&found, "control_helps_invalid");
        assert!(finding.message.contains(says), "{finding:?}");
    }
}

#[test]
fn a_note_among_the_controls_is_found() {
    let declared = |place: &str| {
        let note = "cautions: [{when: 'true', text: Mind the mast.}]";
        let text = format!("    narrative: {{}}\n    metadata:\n      {place}:\n        {note}\n");
        findings_after(replaced("    narrative: {}\n", &text))
    };
    assert_eq!(declared("player_notes"), Vec::new());
    let found = declared("player_controls");
    let finding = only(&found, "control_note_misplaced");
    assert!(finding.path.as_deref().unwrap().ends_with(".metadata.player_controls.cautions"), "{finding:?}");
    assert!(finding.guidance.as_deref().unwrap().contains("player_notes"), "{finding:?}");
}

#[test]
fn a_required_input_no_control_fills_is_found() {
    let found =
        findings_after(replaced("      flag:\n        from: state.flags\n        label: value\n", ""));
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
    let found = findings_after(replaced(
        "    params: {}\n    bindings:",
        "    params:\n      flag: red\n    bindings:",
    ));
    let finding = only(&found, "control_choice_invalid");
    assert!(finding.message.contains("filled twice"), "{finding:?}");
}

#[test]
fn a_choice_with_both_a_list_and_a_range_is_found() {
    let found = findings_after(replaced(
        "        label: value\n",
        "        label: value\n        range:\n          min: '1'\n          max: '3'\n",
    ));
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
    let found = findings_after(replaced(".rank\n", ".rank +\n"));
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

/// The flag ruleset with a mate to hand the flag to, whom no control binds to the character, and
/// this reason.
fn reason_after(reason: &'static str) -> impl FnOnce(&str) -> String {
    move |text: &str| {
        let text = replaced("reason: Choose a flag to raise.", reason)(text);
        let mate =
            "    - name: mate\n      type: entity_id\n      source: choice\n      resolve: entity\n      \
                    required: false\n    - name: flag\n";
        replaced("    - name: flag\n", mate)(&text)
    }
}

#[test]
fn a_reason_may_name_a_plain_input_and_the_acting_character() {
    let found =
        findings_after(reason_after("reason: '{sailor.name} has no {flag}, only {definitions.flag}.'"));
    assert!(found.iter().all(|finding| finding.code != "precondition_reason_reads"), "{found:#?}");
}

#[test]
fn a_reason_naming_what_the_player_may_not_know_is_found() {
    for (reason, named) in [
        ("reason: '{mate.name} is out of sight.'", "{mate.name}"),
        ("reason: 'The ship is at {state.position}.'", "{state.position}"),
        ("reason: 'It is round {combat.round}.'", "{combat.round}"),
        ("reason: '{_sailor_id} has no flag.'", "{_sailor_id}"),
        ("reason: '{sailor} has no flag.'", "{sailor}"),
    ] {
        let finding = only(&findings_after(reason_after(reason)), "precondition_reason_reads");
        assert_eq!(finding.path.as_deref(), Some("$.tools.raise_flag.pre_conditions[0].reason"));
        assert!(finding.message.contains(named), "{finding:?}");
    }
}

#[test]
fn a_source_may_choose_with_if_wherever_it_writes_an_expression() {
    const RANKED: &str = "actor_state.rank >= 1";
    let found = findings_after(|text: &str| {
        let text = replaced("condition: flag != ''", "condition: if(flag == '', false, height > 0)")(text);
        let text = replaced(RANKED, &format!("if({RANKED}, true, false)"))(&text);
        let text = replaced(
            "from: state.flags",
            "from: if(state.storm == true, state.storm_flags, state.flags)",
        )(&text);
        replaced("min: '1'", "min: if(state.storm == true, 2, 1)")(&text)
    });
    assert_eq!(found, Vec::new());
    // Each argument's names are read, and any other number of arguments doesn't parse.
    let found = findings_after(replaced(RANKED, "if(true, true, crew.rank >= 1)"));
    assert!(only(&found, "control_granted_when_invalid").message.contains("'crew'"));
    let found = findings_after(replaced(RANKED, "if(true, true)"));
    assert!(only(&found, "control_granted_when_invalid").message.contains("doesn't parse"));
}

/// Two kinds of player character, parrots and sailors (in schema order), each naming the state kind its entity is.
const TWO_CREWS: &str = "participant_artifacts:
- kind: parrot
  schema_id: example.watch-rules.parrot.v1
  schema:
    $id: example.watch-rules.parrot.v1
    type: object
    properties:
      name:
        type: string
    additionalProperties: false
  entity_kind: parrot
  entity_state_schema:
    type: object
    properties:
      wingspan:
        type: integer
    additionalProperties: false
  initial_state_calculations: []
- kind: sailor
  schema_id: example.watch-rules.sailor.v1
  schema:
    $id: example.watch-rules.sailor.v1
    type: object
    properties:
      name:
        type: string
    additionalProperties: false
  entity_kind: sailor
  entity_state_schema:
    type: object
    properties:
      rank:
        type: integer
    additionalProperties: false
  initial_state_calculations: []
";

/// The flag ruleset with sailors and parrots, its control's character input of kind `kind`.
fn two_crews(kind: &'static str) -> (impl FnOnce(&str) -> String, impl FnOnce(&str) -> String) {
    let source = |text: &str| text.replacen("participant_artifacts: []\n", TWO_CREWS, 1);
    let runtime = move |text: &str| {
        let at = text.find("name: sailor\n").expect("the sailor input is in the runtime");
        let line_start = text[..at].rfind('\n').map_or(0, |index| index + 1);
        let indent: String = text[line_start..at].chars().map(|c| if c == '-' { ' ' } else { c }).collect();
        let end = at + "name: sailor\n".len();
        format!("{}{indent}kind: {kind}\n{}", &text[..end], &text[end..])
    };
    (source, runtime)
}

#[test]
fn a_control_both_kinds_of_character_see_is_checked_against_each_kind() {
    let (source, runtime) = two_crews("sailor");
    let found = findings_after_both(source, runtime);
    let finding = only(&found, "control_actor_kind");
    assert_eq!(finding.path.as_deref(), Some("$.ui_surfaces[0].actions[0].bindings"));
    assert!(finding.message.contains("'parrot'"), "{finding:?}");
}

#[test]
fn a_control_shown_only_to_its_own_kind_of_character_has_no_kind_finding() {
    let (source, runtime) = two_crews("sailor");
    let shown_to_sailors = |text: &str| {
        source(text).replacen(
            "  source:\n    kind: literal\n    value: {}\n",
            "  source:\n    kind: participants\n    kinds:\n    - sailor\n",
            1,
        )
    };
    let found = findings_after_both(shown_to_sailors, runtime);
    assert!(found.iter().all(|finding| finding.code != "control_actor_kind"), "{found:#?}");
}

/// The crew panel's data with `names` as its items' names, written as a literal field of an
/// object source and as part of one literal.
fn panels_naming(names: &str) -> [String; 2] {
    let literal = "    kind: literal\n    value: {}\n";
    let field = format!(
        "    kind: object\n    fields:\n      item_names:\n        kind: literal\n        value: {names}\n"
    );
    let whole = format!("    kind: literal\n    value:\n      item_names: {names}\n");
    [field, whole].map(|source| {
        assert!(SOURCE.contains(literal));
        SOURCE.replacen(literal, &source, 1)
    })
}

#[test]
fn an_item_name_with_one_count_or_none_has_no_finding() {
    for source in panels_naming("{rope: Hemp Rope, bead: '{count} beads'}") {
        assert_eq!(findings_after(|_| source), Vec::new());
    }
}

#[test]
fn an_item_name_with_a_placeholder_the_panel_doesnt_fill_is_found() {
    for name in ["{amount} beads", "{count} of {count} beads", "{ count } beads", "{count beads"] {
        let [field, whole] = panels_naming(&format!("{{rope: Hemp Rope, bead: '{name}'}}"));
        for (source, path) in [
            (field, "$.ui_surfaces[0].source.fields.item_names.value.bead"),
            (whole, "$.ui_surfaces[0].source.value.item_names.bead"),
        ] {
            let finding = only(&findings_after(|_| source), "item_name_placeholder");
            assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
            assert_eq!(finding.path.as_deref(), Some(path));
            assert!(finding.message.contains("'bead'") && finding.message.contains(name), "{finding:?}");
        }
    }
}
