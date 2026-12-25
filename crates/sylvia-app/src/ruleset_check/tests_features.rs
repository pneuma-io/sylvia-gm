//! The rules about what characters have, each against Lantern Post (`tests/lantern_post`), a
//! small made-up ruleset, with one mistake in it.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::admit_package_archive;

const PACKAGE: &str = "example.lantern-post";
const SOURCE: &str = include_str!("../../tests/lantern_post/ruleset-source.yaml");

const SECTION_INVALID: &str = "character_features_invalid";
const FEATURE_INVALID: &str = "feature_invalid";
const STEP_INVALID: &str = "moment_step_invalid";
const NEVER_RAISED: &str = "moment_never_raised";
const USE_INVALID: &str = "feature_use_invalid";

/// Lantern Post's findings with `find` replaced once by `replace`.
fn findings_with(find: &str, replace: &str) -> Vec<RulesetDiagnostic> {
    assert!(SOURCE.contains(find), "Lantern Post holds {find:?}");
    findings(&SOURCE.replacen(find, replace, 1))
}

fn findings(source: &str) -> Vec<RulesetDiagnostic> {
    findings_lacking(source, "")
}

/// [`findings`], with the package not saying that it needs the engine feature `lacks`.
fn findings_lacking(source: &str, lacks: &str) -> Vec<RulesetDiagnostic> {
    let compile = || {
        let mut draft = compile_ruleset_source(source.as_bytes()).expect("Lantern Post compiles").draft;
        let needs = draft.record["compatibility"]["requires"].as_array_mut().expect("what it needs");
        needs.retain(|feature| feature != lacks);
        draft
    };
    let archive = materialize_package_archive(&[compile()]).expect("Lantern Post archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    let mut found = check_package(&admitted);
    let record = serde_json::to_string_pretty(&compile().record).expect("a record");
    locate_record_lines(&mut found, PACKAGE, &record);
    found
}

/// The one finding, of rule `code` at `path`, whose message holds each of `says`.
fn only(found: &[RulesetDiagnostic], code: &str, path: &str, says: &[&str]) {
    let [finding] = found else { panic!("one finding in {found:#?}") };
    assert_eq!((finding.code.as_str(), finding.path.as_deref()), (code, Some(path)), "{finding:#?}");
    assert!(finding.file.is_some() && finding.line.is_some(), "it says where: {finding:#?}");
    assert!(finding.guidance.as_deref().is_some_and(|text| !text.is_empty()), "{finding:#?}");
    for part in says {
        assert!(finding.message.contains(part), "{part:?} in {:?}", finding.message);
    }
}

/// The findings of rule `code` alone, where a mistake has others follow from it.
fn of(code: &str, mut found: Vec<RulesetDiagnostic>) -> Vec<RulesetDiagnostic> {
    found.retain(|finding| finding.code == code);
    found
}

#[test]
fn a_ruleset_whose_features_are_declared_in_full_has_no_findings() {
    assert_eq!(findings(SOURCE), Vec::new());
}

#[test]
fn a_ruleset_with_features_says_it_needs_an_engine_that_knows_them() {
    only(
        &findings_lacking(SOURCE, "character_features.v1"),
        SECTION_INVALID,
        "$.compatibility.requires",
        &["'character_features.v1'"],
    );
}

#[test]
fn features_are_held_by_a_declared_entity_kind() {
    let found = findings_with("character_features:\n  kind: courier", "character_features:\n  kind: gull");
    assert!(
        found.iter().any(|finding| finding.code == SECTION_INVALID
            && finding.path.as_deref() == Some("$.character_features.kind")
            && finding.message.contains("'gull'")),
        "{found:#?}"
    );
}

#[test]
fn a_source_reads_the_holder_and_its_own_row() {
    only(
        &findings_with("level: row.rank", "level: rwo.rank"),
        SECTION_INVALID,
        "$.character_features.sources.trade.level",
        &["'rwo'", "Did you mean 'row'?"],
    );
    only(
        &findings_with("from: actor_state.knacks", "from: actor_state.nacks"),
        "state_field_undeclared",
        "$.character_features.sources.knack.from",
        &["actor_state.nacks"],
    );
}

#[test]
fn a_sources_ids_come_from_a_table_that_exists() {
    only(
        &findings_with("id: row, names: knacks", "id: row, names: tricks"),
        SECTION_INVALID,
        "$.character_features.sources.knack.names",
        &["'tricks'"],
    );
}

#[test]
fn a_moment_gives_nothing_by_a_name_that_is_taken() {
    let taken = SOURCE.replace("after_dark", "level");
    let found = findings(&taken);
    assert!(
        found.iter().any(|finding| finding.code == SECTION_INVALID
            && finding.path.as_deref() == Some("$.character_features.moments.errand_roll.gives.level")),
        "{found:#?}"
    );
}

#[test]
fn a_feature_is_held_through_a_source_and_an_id_that_exist() {
    let night_eyes = "$.character_features.features.night_eyes.held_by";
    let held = "held_by: {trade: lampwright, level: 3}";
    only(
        &findings_with(held, "held_by: {trad: lampwright, level: 3}"),
        FEATURE_INVALID,
        night_eyes,
        &["'trad'", "Did you mean 'trade'?", "knack, trade"],
    );
    only(
        &findings_with(held, "held_by: {trade: lampwrigt, level: 3}"),
        FEATURE_INVALID,
        &format!("{night_eyes}.trade"),
        &["'lampwrigt'", "Did you mean 'lampwright'?"],
    );
    only(
        &findings_with(held, "held_by: {knack: steady_hand, level: 3}"),
        FEATURE_INVALID,
        &format!("{night_eyes}.level"),
        &["declares no level"],
    );
}

#[test]
fn an_answer_names_a_moment_and_a_change_that_exist() {
    let answer = "$.character_features.features.night_eyes.answers";
    only(
        &findings_with("{at: errand_roll, when: after_dark", "{at: errand_rol, when: after_dark"),
        FEATURE_INVALID,
        &format!("{answer}.at"),
        &["'errand_rol'", "Did you mean 'errand_roll'?"],
    );
    only(
        &findings_with("changes: {bonus: level // 3}", "changes: {bonsu: level // 3}"),
        FEATURE_INVALID,
        &format!("{answer}.changes.bonsu"),
        &["Did you mean 'bonus'?", "bonus (sum)", "reroll_ones (any)", "help (list)"],
    );
}

#[test]
fn an_answer_reads_only_what_it_is_given() {
    only(
        &findings_with("when: after_dark, changes", "when: after_drak, changes"),
        FEATURE_INVALID,
        "$.character_features.features.night_eyes.answers.when",
        &["'after_drak'", "Did you mean 'after_dark'?"],
    );
    only(
        &findings_with("if(actor_state.oil > 5", "if(actor_state.oyl > 5"),
        "state_field_undeclared",
        "$.character_features.features.old_hand.answers.changes.oil",
        &["actor_state.oyl"],
    );
    only(
        &findings_with("changes: {bonus: level // 3}", "changes: {bonus: level // }"),
        FEATURE_INVALID,
        "$.character_features.features.night_eyes.answers.changes.bonus",
        &["doesn't parse"],
    );
}

#[test]
fn a_comparison_that_can_never_be_true_is_found() {
    only(
        &findings_with("when: errand == 'sneak'", "when: errand == 'sneek'"),
        FEATURE_INVALID,
        "$.character_features.features.light_feet.answers[0].when",
        &["never 'sneek'", "Did you mean 'sneak'?", "deliver, search, sneak"],
    );
    only(
        &findings_with("when: after_dark, changes", "when: after_dark == 'yes', changes"),
        FEATURE_INVALID,
        "$.character_features.features.night_eyes.answers.when",
        &["true or false value"],
    );
}

/// The first `moment` step of the tests' tools, `run_errand`'s.
const RAISED: &str = "{name: errand_roll, holder: courier, gives: {errand: errand, after_dark: state.dark}}";

#[test]
fn a_step_raises_a_declared_moment_for_an_input_that_holds_features() {
    let step = "$.tools.run_errand.effects[0].moment";
    only(
        &findings_with(RAISED, &RAISED.replace("errand_roll", "errand_rol")),
        STEP_INVALID,
        &format!("{step}.name"),
        &["Did you mean 'errand_roll'?"],
    );
    only(
        &findings_with(RAISED, &RAISED.replace("holder: courier", "holder: errand")),
        STEP_INVALID,
        &format!("{step}.holder"),
        &["isn't an entity of kind 'courier'"],
    );
    only(
        &findings_with(RAISED, &RAISED.replace("holder: courier", "holder: runner")),
        STEP_INVALID,
        &format!("{step}.holder"),
        &["isn't an input of the tool"],
    );
}

#[test]
fn a_step_gives_exactly_what_its_moment_declares() {
    let gives = "$.tools.run_errand.effects[0].moment.gives";
    only(
        &findings_with(RAISED, &RAISED.replace(", after_dark: state.dark", "")),
        STEP_INVALID,
        gives,
        &["leaves out 'after_dark'"],
    );
    only(
        &findings_with(RAISED, &RAISED.replace("state.dark", "state.dark, weather: 1")),
        STEP_INVALID,
        &format!("{gives}.weather"),
        &["gives no 'weather'"],
    );
}

#[test]
fn a_moment_nothing_raises_names_the_features_it_silences() {
    let source = SOURCE
        .replacen("        help: list\n", "        help: list\n    dawn: {changes: {bonus: sum}}\n", 1)
        .replacen(
            "    night_eyes:\n",
            "    early_riser:\n      label: Early Riser\n      text: You start well.\n      held_by: {trade: runner}\n      \
             answers: {at: dawn, changes: {bonus: 1}}\n    night_eyes:\n",
            1,
        );
    only(
        &findings(&source),
        NEVER_RAISED,
        "$.character_features.moments.dawn",
        &["no tool raises moment 'dawn'", "early_riser"],
    );
}

#[test]
fn a_moment_raised_with_no_features_declared_is_found() {
    let (before, rest) = SOURCE.split_once("character_features:\n").expect("the section");
    let (_, after) = rest.split_once("mechanic_families:\n").expect("the families");
    let found = findings(&format!("{before}mechanic_families:\n{after}"));
    let steps: Vec<&RulesetDiagnostic> =
        found.iter().filter(|finding| finding.code == STEP_INVALID).collect();
    assert_eq!(steps.len(), 3, "one for each step: {found:#?}");
}

#[test]
fn a_misspelt_read_of_a_moments_result_is_found() {
    only(
        &findings_with("bonus: _features.bonus", "bonus: _features.bonsu"),
        "runtime_expression_name_unknown",
        "$.tools.run_errand.effects[2].set.value.bonus",
        &["'_features.bonsu'", "gives back no 'bonsu'", "reroll_ones"],
    );
}

/// Lantern Post's hooded lamp: what limits it and how long it lasts.
const LIMITED: &str = "limit: {times: 1 + level // 3, per: night}";
const LASTING: &str = "lasts: {minutes: 10 * level}";
const LAMP: &str = "$.character_features.features.hooded_lamp.use";

#[test]
fn features_are_used_by_a_tool_that_takes_who_and_which() {
    let uses = "uses: {tool: use_knack, holder: courier, feature: feature}";
    let at = "$.character_features.uses";
    let wrong = |replace: &str, path: &str, says: &[&str]| {
        only(&of(USE_INVALID, findings_with(uses, replace)), USE_INVALID, path, says);
    };
    wrong(
        "uses: {tool: use_knak, holder: courier, feature: feature}",
        &format!("{at}.tool"),
        &["Did you mean 'use_knack'?"],
    );
    wrong(
        "uses: {tool: use_knack, holder: feature, feature: feature}",
        &format!("{at}.holder"),
        &["'feature'", "of kind 'courier'"],
    );
    let found = findings_with(&format!("  {uses}\n"), "");
    assert!(
        found.iter().any(|finding| finding.code == USE_INVALID
            && finding.message.contains("no tool uses features")
            && finding.message.contains("flare, hooded_lamp, quick_step, deep_breath, dash, share_oil")),
        "{found:#?}"
    );
}

#[test]
fn the_tool_that_uses_features_lists_exactly_those_with_a_use() {
    only(
        &findings_with(
            "[flare, hooded_lamp, quick_step, deep_breath, dash, share_oil]",
            "[flare, hooded_lamp, night_eyes, deep_breath, dash, share_oil]",
        ),
        USE_INVALID,
        "$.tools.use_knack.parameters",
        &["leaves out: quick_step", "have none: night_eyes"],
    );
}

#[test]
fn a_pick_is_an_optional_input_with_values_the_campaign_can_give() {
    let picks = "$.character_features.features.share_oil.use.picks";
    let street = "from: definitions.trades.runner.streets, label: \"'The ' + value\"";
    let with = |changed: &str| findings_with(street, changed);
    only(
        &of(
            USE_INVALID,
            findings_with(
                "street, type: string, source: choice, required: false",
                "street, type: string, source: choice",
            ),
        ),
        USE_INVALID,
        &format!("{picks}.street"),
        &["'street'", "may be left out"],
    );
    only(&with("from: courier.streets"), USE_INVALID, &format!("{picks}.street.from"), &["'courier'"]);
    only(
        &with("from: actor_state.streets"),
        "state_field_undeclared",
        &format!("{picks}.street.from"),
        &["streets"],
    );
    only(&with("label: value"), USE_INVALID, &format!("{picks}.street"), &["one of from, range and text"]);
    only(
        &findings_with("max: actor_state.oil}", "max: value}"),
        USE_INVALID,
        &format!("{picks}.measures.range.max"),
        &["'value'"],
    );
}

#[test]
fn a_limit_names_a_period_that_begins() {
    only(
        &findings_with(LIMITED, "limit: {times: 1, per: nigth}"),
        USE_INVALID,
        &format!("{LAMP}.limit.per"),
        &["Did you mean 'night'?", "bell, night"],
    );
    only(
        &findings_with(LIMITED, "limit: {times: 1 + levle // 3, per: night}"),
        USE_INVALID,
        &format!("{LAMP}.limit.times"),
        &["'levle'", "Did you mean 'level'?"],
    );
    let found =
        findings_with("- period: {name: night, holder: courier}", "- period: {name: bell, holder: courier}");
    only(&found, USE_INVALID, "$.character_features.periods.night", &["no step begins the period 'night'"]);
}

#[test]
fn what_lasts_needs_a_clock_that_tells_its_time() {
    let clock = "clock: {now: state.ticks, minute: 2, round: 1, turns: turns, turn_of: combat.walking}";
    only(
        &findings_with(clock, "clock: {now: state.ticks, turns: turns, turn_of: combat.walking}"),
        USE_INVALID,
        &format!("{LAMP}.lasts"),
        &["now and minute"],
    );
    let lasts = |clock_with: &str| -> Vec<String> {
        let found = findings_with(clock, clock_with);
        assert!(found.iter().all(|finding| finding.message.contains("so nothing says when this ends")));
        let features = "$.character_features.features.";
        let named = found.iter().map(|finding| finding.path.as_deref().unwrap().replace(features, ""));
        named.collect()
    };
    // Counting turns tells when one starts; when one ends takes knowing whose it is.
    assert_eq!(
        lasts("clock: {now: state.ticks, minute: 2, turns: turns}"),
        ["deep_breath.use.lasts", "dash.use.lasts"]
    );
    only(
        &findings_with(
            clock,
            "clock: {now: state.ticks, minute: 2, turns: strides, turn_of: combat.walking}",
        ),
        USE_INVALID,
        "$.character_features.clock.turns",
        &["'strides'"],
    );
    only(
        &findings_with(clock, "clock: {now: state.tiks, minute: 2, turns: turns, turn_of: combat.walking}"),
        "state_field_undeclared",
        "$.character_features.clock.now",
        &["state.tiks"],
    );
}

#[test]
fn a_feature_that_does_nothing_is_found() {
    only(
        &findings_with(&format!("        {LASTING}\n"), "")
            .into_iter()
            .filter(|finding| finding.path.as_deref() == Some(LAMP))
            .collect::<Vec<_>>(),
        USE_INVALID,
        LAMP,
        &["takes no steps and lasts no time"],
    );
}

#[test]
fn a_feature_held_during_another_names_one_that_lasts() {
    only(
        &findings_with("held_by: {while: hooded_lamp}", "held_by: {while: flare}"),
        USE_INVALID,
        "$.character_features.features.lamplight.held_by",
        &["'flare' is never in effect", "These last: hooded_lamp, quick_step, deep_breath, dash"],
    );
}

#[test]
fn the_holders_kind_declares_what_the_engine_saves() {
    only(
        &of(USE_INVALID, findings_with(
            "      turns: {type: integer}\n      feature_uses: {type: object, additionalProperties: {type: integer}}\n",
            "      turns: {type: integer}\n",
        )),
        USE_INVALID,
        "$.state_kinds.courier",
        &["declares no 'feature_uses'"],
    );
}

#[test]
fn a_step_about_a_feature_names_one() {
    only(
        &findings_with(
            "{action: end, holder: courier, feature: hooded_lamp}",
            "{action: end, holder: courier, feature: hooded_lmap}",
        ),
        USE_INVALID,
        "$.tools.tend_lamp.effects[1].on_true[0].feature.feature",
        &["Did you mean 'hooded_lamp'?"],
    );
}

/// What a use takes and does is checked as the tool's own, and a finding in it is given at the
/// feature, where its author wrote it.
#[test]
fn a_mistake_in_a_use_is_found_where_it_was_written() {
    let flare = "$.character_features.features.flare.use";
    let at = |find: &str, replace: &str, path: &str| {
        let found = findings_with(find, replace);
        assert!(
            found.iter().any(|finding| finding.path.as_deref() == Some(path) && finding.line.is_some()),
            "{path} in {found:#?}"
        );
        assert!(
            found.iter().all(|finding| !finding.path.as_deref().unwrap_or("").contains("use_knack")),
            "{found:#?}"
        );
    };
    at(
        "needs: {condition: state.dark,",
        "needs: {condition: state.drak,",
        &format!("{flare}.needs.condition"),
    );
    at("spends: [{resource: oil,", "spends: [{resource: oyl,", &format!("{flare}.spends[0].resource"));
    at(
        "field: state.lit_by, value: _courier_id",
        "field: state.lit_yb, value: _courier_id",
        &format!("{flare}.steps[0].set.field"),
    );
}

#[test]
fn every_feature_says_what_it_does() {
    only(
        &findings_with("      text: Run for the rest of this turn, burning no oil.\n", ""),
        "feature_text_missing",
        "$.character_features.features.dash",
        &["dash", "no text"],
    );
}

#[test]
fn a_control_for_every_feature_runs_the_tool_that_uses_them() {
    let control =
        "    intent: use_knack\n    params: {}\n    bindings: {courier: actor}\n    per_feature: true\n";
    let at = |path: &str| format!("$.ui_surfaces[0].actions[1]{path}");
    let with = |changed: &str| {
        of(
            "control_per_feature_invalid",
            findings_with(control, &changed.replace("PER", "per_feature: true")),
        )
    };
    only(
        &with("    intent: climb_wall\n    params: {}\n    bindings: {courier: actor}\n    PER\n"),
        "control_per_feature_invalid",
        &at(".intent"),
        &["'use_knack'"],
    );
    only(
        &with("    intent: use_knack\n    params: {courier: ann}\n    PER\n"),
        "control_per_feature_invalid",
        &at(".bindings"),
        &["'courier'"],
    );
    only(
        &with(
            "    intent: use_knack\n    params: {feature: dash}\n    bindings: {courier: actor}\n    PER\n",
        ),
        "control_per_feature_invalid",
        &at(""),
        &["'feature'"],
    );
    only(
        &with(
            "    intent: use_knack\n    params: {}\n    bindings: {courier: actor}\n    granted_when: 'true'\n    PER\n",
        ),
        "control_per_feature_invalid",
        &at(".granted_when"),
        &["held_by"],
    );
}
