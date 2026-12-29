//! Each rule against a small ruleset written for it with one mistake. None of these rulesets is
//! a bundled one, and the mistakes are made up for the test.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_archive::admit_package_archive;

/// A one-tool ruleset as Builder writes it: a coin flip.
const SOURCE: &str = "format: 1
id: example.coin-rules
version: 1.0.0
label: Coin Rules
publisher: Example author
mechanic_families:
  flip:
    parameters: []
    pre_conditions: []
    effects:
    - dice:
        expression: 1d2
      store_as: _result
    narrative: {}
public_actions:
- name: flip_coin
  family: flip
  description: Flip a coin.
  configure: {}
  capability: example.coin-rules.flip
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
operating_guide: null
";

/// The compiled coin ruleset's runtime text and record.
fn compiled() -> (String, JsonMap) {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the coin ruleset compiles");
    let runtime = compiled
        .draft
        .payloads
        .iter()
        .find(|(path, _)| path == PACKAGE_RUNTIME_PATH)
        .map(|(_, bytes)| String::from_utf8(bytes.clone()).unwrap())
        .expect("a runtime");
    (runtime, compiled.draft.record)
}

/// The findings for the coin ruleset after `edit_runtime` and `edit_record`.
fn findings_with(
    edit_runtime: impl FnOnce(&str) -> String,
    edit_record: impl FnOnce(&mut JsonMap),
) -> Vec<RulesetDiagnostic> {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the coin ruleset compiles");
    let mut draft = compiled.draft;
    let (_, bytes) =
        draft.payloads.iter_mut().find(|(path, _)| path == PACKAGE_RUNTIME_PATH).expect("a runtime");
    *bytes = edit_runtime(&String::from_utf8(bytes.clone()).unwrap()).into_bytes();
    edit_record(&mut draft.record);
    let archive = materialize_package_archive(&[draft]).expect("the edited ruleset archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    check_package(&admitted)
}

fn runtime_edit<'a>(find: &'a str, replace: &'a str) -> impl FnOnce(&str) -> String + 'a {
    move |text: &str| {
        assert!(text.contains(find), "the coin runtime holds {find:?}:\n{text}");
        text.replacen(find, replace, 1)
    }
}

/// The one finding of rule `code`, which must have a file, a line and guidance.
fn only(findings: &[RulesetDiagnostic], code: &str) -> RulesetDiagnostic {
    let found: Vec<&RulesetDiagnostic> = findings.iter().filter(|finding| finding.code == code).collect();
    assert_eq!(found.len(), 1, "one {code} finding in {findings:#?}");
    let finding = found[0].clone();
    assert!(finding.file.is_some(), "{finding:?} names its file");
    assert!(
        finding.guidance.as_deref().is_some_and(|text| !text.is_empty()),
        "{finding:?} says what to change"
    );
    assert_eq!(finding.package_id.as_deref(), Some("example.coin-rules"), "{finding:?}");
    finding
}

/// The coin flip's one effect, as the compiled runtime writes it.
const FLIP: &str = "    - dice:\n        expression: 1d2\n      store_as: _result\n";

/// The coin ruleset with `after` added after its flip.
fn with_effect(after: &str) -> Vec<RulesetDiagnostic> {
    findings_with(runtime_edit(FLIP, &format!("{FLIP}{after}")), |_| {})
}

/// The coin ruleset with a valid, empty action guarantees section, so only the mistake under
/// test is found.
fn guaranteed(edit: impl FnOnce(&str) -> String) -> impl FnOnce(&str) -> String {
    move |text: &str| format!("{}action_guarantees:\n  format: 1\n", edit(text))
}

/// The line `needle` is on in the edited runtime, counted from 1.
fn line_of(edit: impl FnOnce(&str) -> String, needle: &str) -> usize {
    let (runtime, _) = compiled();
    let edited = edit(&runtime);
    edited.lines().position(|line| line.contains(needle)).expect("the needle is in the runtime") + 1
}

#[test]
fn a_clean_ruleset_has_no_findings() {
    let found = findings_with(guaranteed(|text| text.to_owned()), |_| {});
    assert_eq!(found, Vec::new());
}

#[test]
fn an_effect_field_the_effect_doesnt_define_is_found() {
    let edit =
        || runtime_edit("        expression: 1d2\n", "        expression: 1d2\n        sides_wrong: 3\n");
    let finding = only(&findings_with(edit(), |_| {}), "runtime_effect_field_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[0].dice.sides_wrong"));
    assert_eq!(finding.line, Some(line_of(edit(), "sides_wrong")));
}

#[test]
fn a_configuration_section_of_the_wrong_shape_is_found() {
    let found =
        findings_with(|text: &str| text.replacen("abilities: {}\n", "abilities: [strength]\n", 1), |_| {});
    let finding = only(&found, "ruleset_configuration_invalid");
    assert!(finding.message.contains("configuration section"), "{finding:?}");
}

#[test]
fn an_executable_section_of_the_wrong_shape_is_found_at_its_key() {
    let edit = || runtime_edit("procedures: {}\n", "procedures: 5\n");
    let finding = only(&findings_with(edit(), |_| {}), "ruleset_executable_invalid");
    assert_eq!(finding.path.as_deref(), Some("$.procedures"));
    assert_eq!(finding.line, Some(line_of(edit(), "procedures: 5")));
}

#[test]
fn a_dot_less_write_is_found() {
    let finding = only(
        &with_effect("    - set:\n        field: result\n        value: _result.total\n"),
        "runtime_write_field_dot_less",
    );
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].set.field"));
    assert!(finding.line.is_some(), "{finding:?}");
}

#[test]
fn an_expression_that_doesnt_parse_is_found() {
    let after = "    - set:\n        field: _total\n        value: _result.total +\n";
    let finding = only(&with_effect(after), "runtime_expression_unparsed");
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].set.value"));
    assert_eq!(finding.line, Some(line_of(runtime_edit(FLIP, &format!("{FLIP}{after}")), "_result.total +")));
}

#[test]
fn a_runtime_without_action_guarantees_is_found_and_one_with_them_is_not() {
    let finding = only(&findings_with(|text| text.to_owned(), |_| {}), "action_guarantees_missing");
    assert_eq!(finding.path.as_deref(), Some("$"));
    let declared = findings_with(guaranteed(|text| text.to_owned()), |_| {});
    assert!(declared.iter().all(|finding| finding.code != "action_guarantees_missing"), "{declared:?}");
}

#[test]
fn a_bare_word_a_value_reads_is_found() {
    let finding = only(
        &with_effect("    - set:\n        field: _attitude\n        value: hostile\n"),
        "runtime_expression_name_unknown",
    );
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].set.value"));
    assert!(finding.message.contains("'hostile'"), "{finding:?}");
    assert!(finding.line.is_some(), "{finding:?}");
}

#[test]
fn a_placeholder_naming_nothing_is_found() {
    let finding = only(
        &with_effect("    - log:\n        message: The coin lands for {nobody}.\n"),
        "runtime_placeholder_name_unknown",
    );
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].log.message"));
    assert!(finding.message.contains("{nobody}"), "{finding:?}");
    assert!(finding.line.is_some(), "{finding:?}");
}

/// The coin flip asks another tool, which counts the flips, for a name it sets and one it doesn't.
#[test]
fn a_name_a_call_asks_for_that_its_tool_never_sets_is_found() {
    let edit = |text: &str| {
        let tool = "tools:\n  count_flips:\n    parameters: []\n    effects:\n    - set:\n        \
                    field: _count\n        value: 1\n";
        let call = "    - call: count_flips\n      export_context:\n        _count: _count\n        \
                    _total: _sum\n";
        runtime_edit("tools:\n", tool)(&runtime_edit(FLIP, &format!("{FLIP}{call}"))(text))
    };
    let finding = only(&findings_with(edit, |_| {}), "runtime_export_name_unknown");
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].export_context._total"));
    assert!(finding.message.contains("'count_flips' for '_sum'"), "{finding:?}");
    assert!(finding.line.is_some(), "{finding:?}");
}

/// The coin ruleset's Builder source with `steps` after its flip.
fn source_with(steps: &str) -> String {
    let flip = "      store_as: _result\n";
    assert_eq!(SOURCE.matches(flip).count(), 1, "one flip");
    SOURCE.replacen(flip, &format!("{flip}{steps}"), 1)
}

/// An app that doesn't know a step or a question names what it lacks only if the package says it
/// needs it. Builder says so by itself; a package written by hand isn't installed until it does.
#[test]
fn a_ruleset_says_which_newer_steps_it_uses() {
    let step =
        "    - dry_run:\n        do:\n        - set:\n            field: _clear\n            value: true\n";
    let way = "    - spatial_query:\n        scene: state.scene\n        operation: path\n        query:\n          \
               map_id: hall\n          start: [0, 0]\n          away_from: [3, 3]\n          max_cost: 2\n          \
               allow_diagonal: true\n          corner_policy: forbid_cutting\n          \
               include_entities: false\n          max_steps: 100\n      store_as: _way\n";
    let word_only = "    - set:\n        field: _dry_run\n        value: 1\n";
    for (steps, word, needs) in [
        (step, "dry_run", Some("dry_run.v1")),
        (way, "away_from", Some("spatial_path_away.v1")),
        (word_only, "", None),
    ] {
        let compiled = compile_ruleset_source(source_with(steps).as_bytes()).expect("it compiles");
        let said = |draft: &JsonMap| -> Vec<String> {
            let requires = draft["compatibility"]["requires"].as_array().expect("what it needs");
            requires.iter().map(|need| need.as_str().unwrap().to_owned()).collect()
        };
        let newer = ["dry_run.v1", "spatial_path_away.v1"];
        let mut named = said(&compiled.draft.record);
        named.retain(|need| newer.contains(&need.as_str()));
        assert_eq!(named, Vec::from_iter(needs.map(str::to_owned)), "what Builder says for {steps}");

        let admitted = |lacks: Option<&str>| {
            let mut draft = compiled.draft.clone();
            let requires = draft.record["compatibility"]["requires"].as_array_mut().unwrap();
            requires.retain(|need| need.as_str() != lacks);
            let archive = materialize_package_archive(&[draft]).expect("it archives");
            admit_package_archive(&archive.archive).expect("the archive admits")
        };
        let install = |lacks: Option<&str>| {
            crate::package_library::validate_admitted_package_runtimes(&admitted(lacks))
        };
        install(None).expect("it installs");
        let Some(needs) = needs else { continue };
        let refused = install(Some(needs)).expect_err("it isn't installed");
        let [why] = refused.diagnostics() else { panic!("one reason: {refused:?}") };
        assert_eq!(why.path.as_deref(), Some("$.compatibility.requires"));
        assert_eq!(
            why.message,
            format!("the runtime uses {word}, and the package doesn't say it needs '{needs}'")
        );
        let checked = check_package(&admitted(Some(needs)));
        assert!(checked.iter().any(|finding| finding.message == why.message), "{checked:#?}");
    }
}

/// The coin flip asks another tool to count, without saying what.
#[test]
fn a_required_input_a_call_leaves_out_is_found() {
    let edit = |text: &str| {
        let tool = "tools:\n  count_flips:\n    parameters:\n    - name: flips\n      type: integer\n    \
                    effects: []\n";
        let call = "    - call: count_flips\n";
        runtime_edit("tools:\n", tool)(&runtime_edit(FLIP, &format!("{FLIP}{call}"))(text))
    };
    let finding = only(&findings_with(edit, |_| {}), "runtime_call_input_missing");
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1]"));
    assert!(finding.message.contains("leaves out 'flips', which 'count_flips' requires"), "{finding:?}");
    assert!(finding.line.is_some(), "{finding:?}");
}

#[test]
fn a_runtime_admission_refuses_is_found_with_admissions_message() {
    let edit =
        runtime_edit("  state_namespace: example.coin-rules\n", "  state_namespace: example.other-rules\n");
    let finding = only(&findings_with(edit, |_| {}), "package_runtime_invalid");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RUNTIME_PATH));
    assert_eq!(finding.message, "Package runtime contract does not match its manifest");
}

#[test]
fn a_public_input_without_the_role_the_action_guarantees_need_is_found_in_the_record() {
    let add_input = |record: &mut JsonMap| {
        let tool = &mut record["tools"][0];
        tool["input_schema"]["properties"]["call"] = serde_json::json!({"type": "string"});
    };
    let finding =
        only(&findings_with(guaranteed(|text| text.to_owned()), add_input), "action_guarantees_invalid");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.tools[0].input_schema.properties.call"));
    assert!(finding.message.starts_with("flip_coin.call has no role"), "{finding:?}");
}

#[test]
fn a_refusal_naming_an_input_the_tool_lacks_is_found() {
    let after =
        "    - require:\n        condition: _result.total > 0\n        error: Check input 'distnace'.\n";
    let finding = only(&with_effect(after), "refusal_input_unknown");
    assert_eq!(finding.path.as_deref(), Some("$.tools.flip_coin.effects[1].require.error"));
    assert!(finding.message.contains("'distnace'"), "{finding:?}");
    assert!(finding.line.is_some(), "{finding:?}");
}

#[test]
fn an_argument_contract_naming_an_input_the_tool_lacks_is_found() {
    let found = findings_with(
        |text| text.to_owned(),
        |record| {
            let schema = record["tools"][0]["input_schema"].as_object_mut().unwrap();
            schema.insert(
                "x-sylvia-gm-argument-contracts".into(),
                serde_json::json!({"common": ["side"], "by_value": {}}),
            );
        },
    );
    let finding = only(&found, "contract_input_unknown");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.tools[0].input_schema.x-sylvia-gm-argument-contracts"));
    assert!(finding.message.contains("side"), "{finding:?}");
}

#[test]
fn a_public_schema_that_differs_from_its_runtime_parameters_is_found() {
    let found = findings_with(
        |text| text.to_owned(),
        |record| {
            let schema = record["tools"][0]["input_schema"].as_object_mut().unwrap();
            schema.insert("additionalProperties".into(), Json::Bool(true));
        },
    );
    let finding = only(&found, "tool_schema_drift");
    assert_eq!(finding.path.as_deref(), Some("$.tools[0].input_schema"));
    assert!(finding.message.contains("additionalProperties"), "{finding:?}");
}

#[test]
fn a_tool_without_parameters_still_declares_its_empty_properties() {
    let found = findings_with(
        |text| text.to_owned(),
        |record| {
            record["tools"][0]["input_schema"].as_object_mut().unwrap().remove("properties");
        },
    );
    let finding = only(&found, "tool_schema_drift");
    assert!(finding.message.ends_with("in properties"), "{finding:?}");
}

#[test]
fn the_input_schema_keeps_authored_keys_and_the_last_of_a_twice_declared_input() {
    let tool = as_runtime(&serde_json::json!({"parameters": [
        {"name": "side", "type": "string", "description": "first", "required": false},
        {"name": "side", "type": "integer"},
        {"name": "held", "type": "string", "from_state": "coin"},
    ]}));
    let existing =
        serde_json::json!({"title": "kept", "properties": {"side": {"examples": [1]}, "gone": {}}});
    assert_eq!(
        input_schema(&tool, &existing),
        serde_json::json!({
            "title": "kept",
            "properties": {"side": {"examples": [1], "type": "integer"}},
            "type": "object",
            "required": ["side"],
            "additionalProperties": false,
        })
    );
    let bare = as_runtime(&serde_json::json!({"parameters": []}));
    assert_eq!(input_schema(&bare, &Json::Null)["properties"], serde_json::json!({}));
}

#[test]
fn a_character_building_section_that_declares_nothing_is_found() {
    let found =
        findings_with(|text| format!("{text}character_building:\n  participant_kind: hero\n"), |_| {});
    let finding = only(&found, "character_building_empty");
    assert_eq!(finding.path.as_deref(), Some("$.character_building"));
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RUNTIME_PATH));
}

/// The package's record with one more required engine feature.
fn requiring(feature: &str) -> impl FnOnce(&mut JsonMap) + '_ {
    move |record| {
        record["compatibility"]["requires"].as_array_mut().expect("the features").push(feature.into());
    }
}

/// A package with a `character_building` section that doesn't require the feature is found, with
/// what to add. The one that requires it isn't, and neither is a package without the section.
#[test]
fn a_character_building_section_without_its_engine_feature_is_found() {
    let section = |text: &str| format!("{text}character_building:\n  participant_kind: hero\n");
    let finding = only(&findings_with(section, |_| {}), "character_building_feature");
    assert_eq!(finding.path.as_deref(), Some("$.character_building"));
    assert_eq!(finding.line, Some(line_of(section, "character_building:")));
    assert_eq!(
        finding.message,
        "The Ruleset builds characters by its rules, but the package doesn't require \
         'character_building.v1'. A Sylvia too old to read this section would play the Ruleset \
         without it and say nothing."
    );
    assert_eq!(
        finding.guidance.as_deref(),
        Some("Add \"character_building.v1\" to the package's compatibility.requires.")
    );
    let named = |found: Vec<RulesetDiagnostic>| {
        found.iter().filter(|finding| finding.code == "character_building_feature").count()
    };
    assert_eq!(named(findings_with(section, requiring("character_building.v1"))), 0);
    assert_eq!(named(findings_with(|text| text.to_owned(), |_| {})), 0);
}

/// A runtime with a `character_building` section is admitted and checks clean, its apply tool
/// reading the answers the engine passes it.
#[test]
fn a_character_building_section_with_its_apply_tool_has_no_findings() {
    let section = "character_building:\n  participant_kind: hero\n  creation:\n    choices:\n    - id: side\n      label: Lucky side\n      pick: one\n      options: {from: definitions.sides, label: option.name}\n    apply: apply_creation\n";
    let [character, state] = sylvia_engine::ruleset::character_building::APPLY_PARAMETERS;
    let tool = format!("tools:\n  apply_creation:\n    parameters:\n    - name: {character}\n      resolve: participant\n    - name: {state}\n      resolve: entity\n      kind: hero\n    effects:\n    - set:\n        field: '{{_{state}_id}}.lucky_side'\n        value: picks.side\n    - set:\n        field: _side_label\n        value: chosen.side.name\n");
    let kinds =
        "state_kinds:\n  hero:\n    type: object\n    properties:\n      lucky_side: {type: string}\n";
    let edit =
        guaranteed(move |text: &str| format!("{}{section}{kinds}", runtime_edit("tools:\n", &tool)(text)));
    let found = findings_with(edit, requiring("character_building.v1"));
    assert_eq!(found, Vec::new());
}

/// A tool reading a field its holder's kind doesn't declare is found where it reads it.
#[test]
fn a_field_its_kind_does_not_declare_is_found_where_it_is_read() {
    let tool = "tools:\n  polish:\n    parameters:\n    - name: coin\n      resolve: entity\n      kind: token\n    effects:\n    - set:\n        field: coin.shine\n        value: '1'\n    - require:\n        condition: coin.shine > 0 and coin.dents == 0\n";
    let kinds = "state_kinds:\n  token:\n    type: object\n    properties:\n      shine: {type: integer}\n";
    let edit = guaranteed(move |text: &str| format!("{}{kinds}", runtime_edit("tools:\n", tool)(text)));
    let found = findings_with(edit, |_| {});
    let finding = only(&found, "state_field_undeclared");
    assert_eq!(finding.path.as_deref(), Some("$.tools.polish.effects[1].require.condition"));
    assert!(finding.message.contains("dents"), "{finding:?}");
    assert_eq!(found.len(), 1, "{found:#?}");
}

/// A participant artifact's schema that allows what the kind it names doesn't, a type or a value
/// outside its limits, is found in the record, where the schema is.
#[test]
fn an_artifacts_schema_outside_its_entity_kind_is_found_in_the_record() {
    let artifact = "participant_artifacts:
- kind: hero
  schema_id: example.hero
  schema: {'$id': example.hero, type: object, properties: {}, additionalProperties: false}
  entity_kind: hero
  entity_state_schema:
    type: object
    properties: {luck: {type: LUCK}}
    required: [luck]
    additionalProperties: false
  initial_state_calculations: []
";
    let kinds =
        "state_kinds:\n  hero:\n    type: object\n    properties:\n      luck: {type: integer, minimum: 0}\n";
    for (luck, outside) in [("string", "type"), ("integer", "minimum")] {
        let artifact = artifact.replace("LUCK", luck);
        let source = format!("{}{kinds}", SOURCE.replace("participant_artifacts: []\n", &artifact));
        let compiled =
            compile_ruleset_source(source.as_bytes()).expect("the coin ruleset with a hero compiles");
        let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
        let found = check_package(&admit_package_archive(&archive.archive).expect("it admits"));
        let finding = only(&found, "state_kind_schema_outside_kind");
        assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
        let path = format!("$.participant_artifacts[0].entity_state_schema.properties.luck.{outside}");
        assert_eq!(finding.path, Some(path));
        assert!(finding.message.contains("'luck'"), "{finding:?}");
    }
}

/// A participant artifact that declares its entity's state and names no kind is found in the record
/// once the runtime declares kinds; one that declares no entity state has nothing to name.
#[test]
fn an_artifact_that_names_no_kind_for_its_entity_is_found_in_the_record() {
    let artifact = "participant_artifacts:
- kind: hero
  schema_id: example.hero
  schema: {'$id': example.hero, type: object, properties: {}, additionalProperties: false}
";
    let state = "  entity_state_schema: {type: object, properties: {}, additionalProperties: false}
  initial_state_calculations: []
";
    let kinds = "state_kinds:\n  hero: {type: object, additionalProperties: false}\n";
    let found = |artifact: &str, kinds: &str| {
        let source = format!("{}{kinds}", SOURCE.replace("participant_artifacts: []\n", artifact));
        let compiled =
            compile_ruleset_source(source.as_bytes()).expect("the coin ruleset with a hero compiles");
        let archive = materialize_package_archive(&[compiled.draft]).expect("it archives");
        let mut found = check_package(&admit_package_archive(&archive.archive).expect("it admits"));
        found.retain(|finding| finding.code == "state_participant_kind_missing");
        found
    };
    let unnamed = found(&format!("{artifact}{state}"), kinds);
    let finding = only(&unnamed, "state_participant_kind_missing");
    assert_eq!(finding.file.as_deref(), Some(PACKAGE_RECORD_PATH));
    assert_eq!(finding.path.as_deref(), Some("$.participant_artifacts[0].entity_kind"));
    assert!(finding.message.contains("'hero'"), "{finding:?}");
    assert_eq!(found(&format!("{artifact}  entity_kind: hero\n{state}"), kinds), []);
    assert_eq!(found(artifact, kinds), [], "no entity state declared");
    assert_eq!(found(&format!("{artifact}{state}"), ""), [], "no kinds declared to name one of");
}

#[test]
fn every_rule_is_listed_once() {
    let mut codes: Vec<&str> = RULES.iter().map(|rule| rule.code).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), RULES.len());
}

/// A runtime's `tools` section written as JSON, read as the runtime's YAML data.
fn as_runtime(tools: &Json) -> sylvia_base::yaml::Data {
    let text = serde_json::to_string(tools).unwrap();
    sylvia_base::yaml::safe_load(&text).unwrap().to_data().unwrap().unwrap()
}

/// The runtime's tools by name, as the rules take them.
fn tools_of(tools: &sylvia_base::yaml::Data) -> Vec<(String, &sylvia_base::yaml::Data)> {
    let sylvia_base::yaml::Data::Dict(pairs) = tools else { panic!("a mapping") };
    pairs
        .iter()
        .map(|(name, tool)| (name.to_loaded().to_json().unwrap().as_str().unwrap().to_owned(), tool))
        .collect()
}

/// The card rule on its own: rows that show an id or a position, by path or by label.
#[test]
fn result_card_rows_that_show_ids_or_positions_are_found() {
    let tools = serde_json::json!({"t": {"metadata": {"result_card": {
        "summary": [
            {"label": "Creature", "value": {"path": "context.actor_state.name"}},
            {"label": "Actor", "value": {"path": "context._actor_state_id"}},
            {"label": "Summon ID", "value": {"path": "context.summon_state.name"}}],
        "details": [{"label": "Where", "value": {"path": "context._scene_actor_position"}}]}}}});
    let tools = as_runtime(&tools);
    let found = rules::card_engine_fields("p", &tools_of(&tools));
    let paths: Vec<&str> = found.iter().filter_map(|finding| finding.path.as_deref()).collect();
    assert_eq!(
        paths,
        [
            "$.tools.t.metadata.result_card.summary[1]",
            "$.tools.t.metadata.result_card.summary[2]",
            "$.tools.t.metadata.result_card.details[0]",
        ]
    );
}

/// Refusals anywhere in a tool's conditions and effects are read, and only unknown inputs found.
#[test]
fn refusals_name_only_their_tools_inputs() {
    let tools = serde_json::json!({"t": {
        "pre_conditions": [{"condition": "x", "error": "Too far. Check input 'distance'."}],
        "effects": [{"condition": "y", "on_true": [
            {"require": {"condition": "z", "error": "Missing input 'distnace'."}}]}]}});
    let declaration = sylvia_domain::package_library::ToolDeclaration {
        name: "t".into(),
        capability: "c".into(),
        input_schema: serde_json::json!({"properties": {"distance": {"type": "number"}}})
            .as_object()
            .unwrap()
            .clone(),
        state_predicates: Vec::new(),
        turn_statuses: Vec::new(),
        writers: Vec::new(),
    };
    let tools = as_runtime(&tools);
    let found = rules::refusal_inputs("p", &[declaration], &tools_of(&tools));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path.as_deref(), Some("$.tools.t.effects[0].on_true[0].require.error"));
}

/// With two runtime packages in an archive, admission names no package for its diagnostic; the
/// rule's copy of the same finding does. The finding is listed once, under its package.
#[test]
fn a_finding_admission_names_no_package_for_is_listed_once_under_its_package() {
    let rule = RulesetDiagnostic {
        code: "runtime_effect_field_invalid".into(),
        phase: "runtime".into(),
        message: "a field the effect doesn't define".into(),
        file: Some(PACKAGE_RUNTIME_PATH.into()),
        path: Some("$.tools.t.effects[0].dice.sides".into()),
        line: Some(7),
        package_id: Some("example.second".into()),
        ..Default::default()
    };
    let admission = RulesetDiagnostic { package_id: None, line: None, ..rule.clone() };
    let kept = dedupe(vec![admission, rule]);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].package_id.as_deref(), Some("example.second"));
    assert_eq!(kept[0].line, Some(7));
}

/// The coin ruleset with `file` as its lines for the player.
fn with_player_changes(file: &[u8]) -> Vec<RulesetDiagnostic> {
    with_files(SOURCE, &[(PLAYER_CHANGES_PATH, file)])
}

/// The ruleset `source` makes, with more `files`, in path order.
fn with_files(source: &str, files: &[(&str, &[u8])]) -> Vec<RulesetDiagnostic> {
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the ruleset compiles").draft;
    let declarations = "content/content-declarations.json";
    let (_, declared) = draft.payloads.iter_mut().find(|(path, _)| path == declarations).unwrap();
    let mut value: Json = serde_json::from_slice(declared).unwrap();
    let linked = value["inclusions"][0]["links"]["artifacts"].as_array_mut().unwrap();
    linked.extend(files.iter().map(|(path, _)| Json::from(*path)));
    linked.sort_by_key(|item| item.as_str().unwrap().to_owned());
    *declared = sylvia_domain::package_library::canonical_json_bytes(&value);
    draft.payloads.extend(files.iter().map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec())));
    let archive = materialize_package_archive(&[draft]).expect("the edited ruleset archives");
    check_package(&admit_package_archive(&archive.archive).expect("the archive admits"))
}

#[test]
fn lines_for_the_player_past_their_limits_are_found() {
    let none = |file: &[u8]| {
        let found = with_player_changes(file);
        assert!(!found.iter().any(|finding| finding.code == "player_changes_invalid"), "{found:#?}");
    };
    none(br#"[{"version": "1.0.0", "lines": ["Heads wins."]}]"#);
    none(b"[]");
    let long = format!(r#"[{{"version": "1.0.0", "lines": ["{}"]}}]"#, "x".repeat(201));
    let finding = only(&with_player_changes(long.as_bytes()), "player_changes_invalid");
    assert_eq!(finding.file.as_deref(), Some(PLAYER_CHANGES_PATH));
    assert_eq!(finding.path.as_deref(), Some("$[0].lines[0]"));
    let late = br#"[{"version": "0.9.0", "lines": ["Tails."]}, {"version": "1.0.0", "lines": ["Heads."]}]"#;
    let finding = only(&with_player_changes(late), "player_changes_invalid");
    assert_eq!(finding.path.as_deref(), Some("$[1].version"));
    only(&with_player_changes(b"Heads wins."), "player_changes_invalid");
}

/// Corrections name a Plan's heroes and fields they have, with values they can hold, in versions the
/// player is told about. A finished package's file is held to that whether or not a source made it.
#[test]
fn corrections_a_hero_cant_take_are_found() {
    let heroes = "participant_artifacts:
- kind: hero
  schema_id: example.coin-rules.hero.v1
  schema:
    $id: example.coin-rules.hero.v1
    type: object
    properties:
      coins: {type: integer, minimum: 0}
    additionalProperties: false
  entity_kind: hero
  entity_state_schema:
    type: object
    properties:
      luck: {type: integer, minimum: 0}
    required: [luck]
    additionalProperties: false
  initial_state_calculations: []
state_kinds:
  hero:
    type: object
    properties:
      luck: {type: integer, minimum: 0}
      cursed: {type: boolean}
      charm: {type: string}
";
    let source = SOURCE.replace("participant_artifacts: []\n", heroes);
    let found_on = |character: &str, values: Json, told: &str| {
        let lines = format!(r#"[{{"version": "{told}", "lines": ["Heroes have more luck."]}}]"#);
        let corrections = serde_json::json!([{"version": "1.0.0", "corrections": [
            {"characters": [character], "reason": "The gambler starts with two coins.", "values": values}]}]);
        let file = serde_json::to_vec(&corrections).unwrap();
        let files = [(CHARACTER_CORRECTIONS_PATH, &file[..]), (PLAYER_CHANGES_PATH, lines.as_bytes())];
        let mut found = with_files(&source, &files);
        found.retain(|finding| finding.code == "character_corrections_invalid");
        found
    };
    let found = |values, told| found_on("first-night/gambler", values, told);
    let value = |place: &str, field: &str, now: Json| serde_json::json!({"in": place, "field": field, "was": 1, "now": now});
    let mut while_cursed = value("state", "luck", 2.into());
    while_cursed["while"] = serde_json::json!({"cursed": null});
    let mut kept =
        serde_json::json!({"in": "state", "field": "luck", "keep": true, "while": {"cursed": true}});
    let add = |field: &str, more: Json| serde_json::json!({"in": "state", "field": field, "add": more});
    let good =
        serde_json::json!([value("sheet", "coins", 2.into()), while_cursed, kept, add("luck", 2.into())]);
    assert_eq!(found(good.clone(), "1.0.0"), Vec::new());
    let unnamed = found_on("gambler", good.clone(), "1.0.0");
    assert_eq!(unnamed.len(), 1, "{unnamed:#?}");
    assert_eq!(unnamed[0].path.as_deref(), Some("$[0].corrections[0].characters[0]"));
    kept["field"] = "fate".into();
    while_cursed["while"] = serde_json::json!({"blessed": true});
    for (values, told, path) in [
        (good, "0.9.0", "version"),
        (serde_json::json!([value("sheet", "luck", 2.into())]), "1.0.0", "corrections[0].values[0].field"),
        (serde_json::json!([value("state", "luck", (-1).into())]), "1.0.0", "corrections[0].values[0].now"),
        (serde_json::json!([value("sheet", "coins", "two".into())]), "1.0.0", "corrections[0].values[0].now"),
        (serde_json::json!([add("charm", 2.into())]), "1.0.0", "corrections[0].values[0].add"),
        (
            serde_json::json!([value("sheet", "coins", 2.into()), kept]),
            "1.0.0",
            "corrections[0].values[1].field",
        ),
        (
            serde_json::json!([value("sheet", "coins", 2.into()), while_cursed]),
            "1.0.0",
            "corrections[0].values[1].while.blessed",
        ),
    ] {
        let found = found(values, told);
        let paths: Vec<_> = found.iter().filter_map(|finding| finding.path.as_deref()).collect();
        assert_eq!(paths, [format!("$[0].{path}")], "{found:#?}");
        assert_eq!(found[0].file.as_deref(), Some(CHARACTER_CORRECTIONS_PATH));
    }
}
