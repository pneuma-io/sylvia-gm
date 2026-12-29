//! The rules about what characters have, each against Lantern Post (`tests/lantern_post`), a
//! small made-up ruleset, with one mistake in it.

use super::*;
use crate::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use crate::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::{admit_package_archive, AdmittedPackageArchive};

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
    findings_lacking(source, None)
}

/// [`findings`], with the package not saying that it needs the engine feature `lacks`.
fn findings_lacking(source: &str, lacks: Option<&str>) -> Vec<RulesetDiagnostic> {
    let mut found = check_package(&admitted_lacking(source, lacks));
    let record = serde_json::to_string_pretty(&draft_lacking(source, lacks).record).expect("a record");
    locate_record_lines(&mut found, PACKAGE, &record);
    found
}

fn draft_lacking(source: &str, lacks: Option<&str>) -> NormalizedPackageDraft {
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("Lantern Post compiles").draft;
    let needs = draft.record["compatibility"]["requires"].as_array_mut().expect("what it needs");
    needs.retain(|feature| feature.as_str() != lacks);
    draft
}

fn admitted_lacking(source: &str, lacks: Option<&str>) -> AdmittedPackageArchive {
    let archive =
        materialize_package_archive(&[draft_lacking(source, lacks)]).expect("Lantern Post archives");
    admit_package_archive(&archive.archive).expect("the archive admits")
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

/// Installing it is refused, with the check's own finding.
#[test]
fn a_ruleset_with_features_says_it_needs_an_engine_that_knows_them() {
    let word = Some("character_features.v1");
    let unsaid = findings_lacking(SOURCE, word);
    only(&unsaid, SECTION_INVALID, "$.compatibility.requires", &["'character_features.v1'"]);
    let install = |lacks: Option<&str>| {
        crate::package_library::validate_admitted_package_runtimes(&admitted_lacking(SOURCE, lacks))
    };
    assert!(install(None).is_ok());
    let refused = install(word).expect_err("it isn't installed");
    let [why] = refused.diagnostics() else { panic!("one reason: {refused:?}") };
    assert_eq!((&why.code, &why.message), (&unsaid[0].code, &unsaid[0].message));
}

/// The same for a Ruleset that works out a value its characters' makers write.
#[test]
fn a_ruleset_that_replaces_a_written_value_says_so_too() {
    let source = SOURCE.replacen(
        "  initial_state_calculations: []\n",
        "  initial_state_calculations: []
  initial_state_validation:
    description: A courier starts with a full lamp.
    definitions: {lamp: 6}
    effects:
    - {set: {field: _oil, value: definitions.lamp}}
    replaces:
    - {set: {field: oil, value: rules._oil}, from: \"'a full lamp'\"}
",
        1,
    );
    let install = |lacks: Option<&str>| {
        crate::package_library::validate_admitted_package_runtimes(&admitted_lacking(&source, lacks))
    };
    install(None).expect("compiling it says what it needs");
    let refused = install(Some("character_replaces.v1")).expect_err("it isn't installed");
    let [why] = refused.diagnostics() else { panic!("one reason: {refused:?}") };
    assert!(why.message.contains("'character_replaces.v1'"), "{why:?}");
    assert_eq!(why.path.as_deref(), Some("$.compatibility.requires"));
}

/// The least a mistake in one feature costs is that feature, and the check says which it is.
#[test]
fn a_feature_that_cant_be_read_is_named() {
    let held = "held_by: {trade: lampwright, level: 3}";
    let at = "$.character_features.features.night_eyes.held_by";
    for (written, path, problem) in [
        (
            "{trade: lampwright, knack: light_feet}",
            at.to_owned(),
            "names 2 sources in one entry: knack, trade",
        ),
        ("{level: 3}", at.to_owned(), "says a level and no source"),
        ("[{trade: runner}, {level: 3}]", format!("{at}[1]"), "says a level and no source"),
    ] {
        let found = findings_with(held, &format!("held_by: {written}"));
        only(&found, FEATURE_INVALID, &path, &["night_eyes: held_by", problem]);
    }
}

#[test]
fn a_section_that_cant_be_read_is_said_to_be_so() {
    let raw = sylvia_base::yaml::safe_load("{character_features: {kind: courier}}")
        .expect("YAML")
        .to_data()
        .expect("data")
        .expect("a value");
    let admitted = admitted_lacking(SOURCE, None);
    let found = rules_features::features(&admitted.manifests[0], &raw, None, &[]);
    let [finding] = &found[..] else { panic!("{found:#?}") };
    assert_eq!(finding.path.as_deref(), Some("$.character_features"));
    assert!(finding.message.contains("can't be read"), "{finding:?}");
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
fn a_source_reads_a_list_of_rows_each_with_an_id_and_a_level() {
    let knack = "$.character_features.sources.knack";
    let trade = "$.character_features.sources.trade";
    for (find, replace, at, says) in [
        ("from: actor_state.knacks", "from: actor_state.oil", format!("{knack}.from"), "is a number"),
        ("from: actor_state.knacks", "from: len(actor_state.knacks)", format!("{knack}.from"), "is a number"),
        ("id: row, names: knacks", "id: len(row), names: knacks", format!("{knack}.id"), "is a number"),
        ("id: row.id, level: row.rank", "id: row.id, level: row.id", format!("{trade}.level"), "a text"),
        ("id: row, names: knacks", "id: row, level: row, names: knacks", format!("{knack}.level"), "a text"),
    ] {
        only(&findings_with(find, replace), SECTION_INVALID, &at, &[says]);
    }
    // A level that is what the row's id says is told as that.
    let guild = "id: 'actor.data.guilds[row.id]', level: ";
    only(
        &findings_with(&format!("{guild}row.rank"), &format!("{guild}'actor.data.guilds[row.id]'")),
        SECTION_INVALID,
        "$.character_features.sources.guild.level",
        &["the row's id"],
    );
}

#[test]
fn a_source_isnt_called_what_says_the_least_level() {
    let found = findings_with("    knack: {from", "    level: {from");
    let at = Some("$.character_features.sources.level");
    let named = |finding: &&RulesetDiagnostic| finding.path.as_deref() == at;
    let finding = found.iter().find(named).unwrap_or_else(|| panic!("{found:#?}"));
    assert_eq!(finding.code, SECTION_INVALID);
    assert!(finding.message.contains("can't be called 'level'"), "{finding:?}");
}

#[test]
fn a_change_isnt_called_what_lists_who_spoke() {
    only(
        &findings_with("        help: list\n", "        help: list\n        said: list\n"),
        SECTION_INVALID,
        "$.character_features.moments.errand_roll.changes.said",
        &["a change called 'said'"],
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

/// An answer reads the campaign's state and the fight as far as they are declared.
#[test]
fn an_answer_reads_only_declared_state() {
    let when = "$.character_features.features.night_eyes.answers.when";
    for read in ["state.drak", "combat.lanterns"] {
        let found = findings_with("when: after_dark, changes", &format!("when: {read}, changes"));
        only(&found, "state_field_undeclared", when, &[read]);
    }
    assert_eq!(findings_with("when: after_dark, changes", "when: state.dark, changes"), Vec::new());
}

/// Each kind of change with something it never takes, and what fits it.
#[test]
fn a_change_is_what_its_moment_takes() {
    let changes = "$.character_features.features.night_eyes.answers.changes";
    let with =
        |written: &str| findings_with("changes: {bonus: level // 3}", &format!("changes: {{{written}}}"));
    for (change, written, says) in [
        ("reroll_ones", "1", ["takes true or false", "a number"]),
        ("reroll_ones", "level", ["takes true or false", "a number"]),
        ("reroll_ones", "'if(after_dark, true, 1)'", ["takes true or false", "a number"]),
        ("bonus", "true", ["takes a number", "true or false"]),
        ("bonus", "after_dark", ["takes a number", "true or false"]),
        ("bonus", "\"'two'\"", ["takes a number", "a text"]),
        ("bonus", "errand", ["takes a number", "a text"]),
        ("least", "[1, 2]", ["takes a number", "a list"]),
        ("oil", "actor_state.knacks", ["takes a number", "a list"]),
    ] {
        let found = with(&format!("{change}: {written}"));
        only(&found, FEATURE_INVALID, &format!("{changes}.{change}"), &["night_eyes", says[0], says[1]]);
    }
    for fits in
        ["reroll_ones: level > 3", "bonus: 'if(after_dark, 1, null)'", "least: actor_state.oil", "help: 1"]
    {
        assert_eq!(with(fits), Vec::new(), "{fits}");
    }
}

/// A change is text when it reads no name the answer has, as in any rule, and the author is asked to
/// say so with quotes.
#[test]
fn a_text_that_isnt_quoted_is_found() {
    let help = "$.character_features.features.light_feet.answers[1].changes.help";
    for (text, names) in [("lantern", "'lantern'"), ("fire-bolt", "'bolt'")] {
        let found = findings_with("help: \"'A short cut'\"", &format!("help: {text}"));
        let words = found.iter().filter(|finding| finding.path.as_deref() == Some(help));
        let words: Vec<_> = words.filter(|finding| finding.message.contains(names)).collect();
        let [finding] = &words[..] else { panic!("one finding naming {names}: {found:#?}") };
        assert!(finding.guidance.as_deref().is_some_and(|advice| advice.contains("quote it")), "{finding:?}");
    }
    let subtracted = findings_with("changes: {bonus: level // 3}", "changes: {bonus: level-errand}");
    only(
        &subtracted,
        FEATURE_INVALID,
        "$.character_features.features.night_eyes.answers.changes.bonus",
        &["is a subtraction"],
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

/// A feature that asks for a value the moment declares would not speak where a step gives another.
#[test]
fn a_step_gives_only_what_its_moment_says_the_value_can_be() {
    let gives = "$.tools.run_errand.effects[0].moment.gives";
    let with = |errand: &str, dark: &str| {
        let raised = RAISED.replace("errand: errand", &format!("errand: {errand}"));
        findings_with(RAISED, &raised.replace("state.dark", dark))
    };
    for (errand, says) in [
        ("\"'sneek'\"", ["the text 'sneek'", "Did you mean 'sneak'?"]),
        ("\"if(state.dark, 'sneek', 'search')\"", ["the text 'sneek'", "deliver, search, sneak"]),
        ("3", ["a number", "declares a text"]),
    ] {
        only(&with(errand, "state.dark"), STEP_INVALID, &format!("{gives}.errand"), &says);
    }
    for (dark, is) in [("1", "a number"), ("errand", "a text"), ("courier.oil", "a number")] {
        only(&with("errand", dark), STEP_INVALID, &format!("{gives}.after_dark"), &[is, "true or false"]);
    }
    let more = findings_with("enum_values: [deliver, search, sneak]", "enum_values: [deliver, search, nap]");
    only(&more, STEP_INVALID, &format!("{gives}.errand"), &["an input that can be 'nap'"]);
    for (errand, dark) in [("null", "null"), ("\"'search'\"", "state.dark and true")] {
        assert_eq!(with(errand, dark), Vec::new(), "{errand}, {dark}");
    }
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
            && finding
                .message
                .contains("flare, hooded_lamp, quick_step, deep_breath, dash, share_oil, shine, moth_shape")),
        "{found:#?}"
    );
}

#[test]
fn the_tool_that_uses_features_lists_exactly_those_with_a_use() {
    only(
        &findings_with(
            "[flare, hooded_lamp, quick_step, deep_breath, dash, share_oil, shine, moth_shape]",
            "[flare, hooded_lamp, night_eyes, deep_breath, dash, share_oil, shine, moth_shape]",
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
    let most = "max: actor_state.oil}";
    only(
        &findings_with(most, "max: value}"),
        USE_INVALID,
        &format!("{picks}.measures.range.max"),
        &["'value'"],
    );
    let labelled = |label: &str| of(USE_INVALID, findings_with(most, &format!("{most}, label: {label}")));
    assert_eq!(labelled("text(value) + ' measures'"), []);
    only(&labelled("oil + value"), USE_INVALID, &format!("{picks}.measures.label"), &["'oil'"]);
    only(
        &of(USE_INVALID, findings_with("range: {min: '1', max", "label: value, text: {max")),
        USE_INVALID,
        &format!("{picks}.measures"),
        &["no label with text"],
    );
}

#[test]
fn what_the_panel_gives_a_use_is_an_optional_input_some_panel_binds() {
    let shine = "$.character_features.features.shine.use";
    let chosen = "chosen: {friend: Choose who to shine it at first.}";
    let with = |changed: &str| of(USE_INVALID, findings_with(chosen, changed));
    only(
        &with("chosen: {freind: Choose who first.}"),
        USE_INVALID,
        &format!("{shine}.chosen.freind"),
        &["'freind'", "may be left out"],
    );
    only(
        &with(&format!("{chosen}\n        picks: {{friend: {{from: definitions.trades.runner.streets}}}}")),
        USE_INVALID,
        &format!("{shine}.chosen.friend"),
        &["both picked and chosen"],
    );
    // With no control that gives what is chosen, and with none for the features that take nothing.
    let aims = "bindings: {courier: actor, friend: target}\n    per_feature: true\n";
    let uses = "  - id: use\n    label: Use a feature\n    intent: use_knack\n    params: {}\n    \
                bindings: {courier: actor}\n    per_feature: true\n";
    for (control, instead, name, says) in [
        (
            aims,
            "bindings: {courier: actor}\n    per_feature: true\n",
            "shine",
            "'friend' to what the player chose",
        ),
        (uses, "", "flare", "only the character"),
    ] {
        let found = of("control_per_feature_invalid", findings_with(control, instead));
        let at = format!("$.character_features.features.{name}.use");
        let finding = found.iter().find(|finding| finding.path.as_deref() == Some(&at)).expect("it is found");
        assert!(finding.message.contains("no button") && finding.message.contains(says), "{finding:#?}");
    }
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
    let no_minute = "clock: {now: state.ticks, turns: turns, turn_of: combat.walking}";
    let mut of_lamp = findings_with(clock, no_minute);
    of_lamp.retain(|finding| finding.path.as_deref() == Some(&format!("{LAMP}.lasts")));
    only(&of_lamp, USE_INVALID, &format!("{LAMP}.lasts"), &["now and minute"]);
    let lasts = |clock_with: &str| -> Vec<String> {
        let found = findings_with(clock, clock_with);
        assert!(found.iter().all(|finding| finding.message.contains("so nothing says when this ends")));
        let features = "$.character_features.features.";
        let named = found.iter().map(|finding| finding.path.as_deref().unwrap().replace(features, ""));
        named.collect()
    };
    // An effect with no use of its own needs the clock as much as a use.
    assert_eq!(lasts(no_minute), ["dazzled.lasts", "hooded_lamp.use.lasts", "moth_shape.use.lasts"]);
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
fn a_use_remembers_only_what_it_was_given_for_as_long_as_it_lasts() {
    let at = "$.character_features.features.moth_shape";
    let keeps = "        keeps: moth\n";
    let wrong = |find: &str, replace: &str, says: &str| {
        // A use that lasts no time and takes no steps is told of for that as well.
        let mut found = of(USE_INVALID, findings_with(find, replace));
        found.retain(|finding| finding.path.as_deref() != Some(&format!("{at}.use")));
        only(&found, USE_INVALID, &format!("{at}.use.keeps"), &[says]);
    };
    wrong(
        keeps,
        "        keeps: mouth\n",
        "'mouth' is nothing this use picks or is given. Did you mean 'moth'?",
    );
    wrong(&format!("        lasts: {{minutes: 10}}\n{keeps}"), keeps, "it lasts no time");
    // The kind's own rows, which come before the entity's in the source.
    wrong("            kept: {type: object}\n", "", "declare no 'kept'");
    // An answer reads what the use keeps, by its name.
    let says = "'kept.moht' is read, and 'kept', which has moth, doesn't declare 'moht'";
    let mistyped = findings_with("quiet[kept.moth]", "quiet[kept.moht]");
    only(&mistyped, "state_field_undeclared", &format!("{at}.answers.changes.bonus"), &[says]);
    let unkept = findings_with(keeps, "");
    only(&unkept, "feature_invalid", &format!("{at}.answers.changes.bonus"), &["reads 'kept'"]);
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
        &["'flare' is never in effect", "These last: dazzled, hooded_lamp, quick_step, deep_breath, dash"],
    );
}

#[test]
fn an_effect_nothing_starts_is_found() {
    // Shine a Light's own step and the errand that does the same.
    let start = "{action: start, holder: friend, from: courier, feature: dazzled}";
    assert_eq!(SOURCE.matches(start).count(), 2);
    let at = "$.character_features.features.dazzled";
    only(
        &findings(&SOURCE.replace(start, "{action: end, holder: friend, from: courier, feature: dazzled}")),
        USE_INVALID,
        &format!("{at}.lasts"),
        &["no step starts it", "never in effect"],
    );
    // How long a use lasts is said in the use.
    let lasts = "      lasts: {minutes: 5 * level}\n";
    only(
        &findings_with(lasts, &format!("{lasts}      use: {{steps: [{{log: {{message: Light}}}}]}}\n"))
            .into_iter()
            .filter(|finding| finding.path.as_deref() == Some(&format!("{at}.lasts")))
            .collect::<Vec<_>>(),
        FEATURE_INVALID,
        &format!("{at}.lasts"),
        &["said there"],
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

#[test]
fn a_control_may_ask_for_an_answer_some_feature_gives() {
    let asking = |moment: &str, change: &str| {
        let asked = format!("    granted_when: {{answers: {{{moment}: {change}}}}}\n");
        findings_with("    granted_when: 'true'\n", &asked)
    };
    assert_eq!(asking("errand_roll", "oil"), []);
    let at = "$.ui_surfaces[0].actions[0].granted_when.answers";
    only(&asking("nightfall", "oil"), "control_granted_when_invalid", at, &["'nightfall'"]);
    only(&asking("errand_roll", "luck"), "control_granted_when_invalid", at, &["'luck'"]);
}

#[test]
fn a_use_stands_in_for_an_older_control_beside_the_ones_for_each_feature() {
    let named = |older: &str, source: &str| {
        let lamp = "      use:\n        limit: {times: 1 + level // 3, per: night}\n";
        assert_eq!(source.matches(lamp).count(), 1);
        let naming = lamp.replace("      use:\n", &format!("      use:\n        replaces: {older}\n"));
        findings(&source.replace(lamp, &naming))
    };
    let at = "$.character_features.features.hooded_lamp.use.replaces";
    assert_eq!(named("climb", SOURCE), []);
    only(&named("clamber", SOURCE), USE_INVALID, at, &["'clamber'", "no panel has a control"]);
    // The one for every feature is no older control.
    only(&named("use", SOURCE), USE_INVALID, at, &["'use'", "stands for others itself"]);
    let alone = SOURCE.replace("    per_feature: true\n", "    granted_when: 'true'\n");
    let found = named("climb", &alone);
    let found: Vec<_> = found.into_iter().filter(|finding| finding.path.as_deref() == Some(at)).collect();
    only(&found, USE_INVALID, at, &["'climb'", "none for each feature"]);
    // One nobody is chosen for stays beside the feature's own.
    let climb = SOURCE.find("  - id: climb\n").unwrap();
    let nobodys = SOURCE[climb..].replacen("courier: actor", "courier: party", 1);
    let found = named("climb", &format!("{}{nobodys}", &SOURCE[..climb]));
    let found: Vec<_> = found.into_iter().filter(|finding| finding.path.as_deref() == Some(at)).collect();
    only(&found, USE_INVALID, at, &["'climb'", "isn't used for a character"]);
}
