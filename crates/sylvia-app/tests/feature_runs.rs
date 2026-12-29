//! What characters have, speaking when the rules raise a moment (`sylvia_engine::exec::moments`),
//! played through the package mechanic on Lantern Post (`tests/lantern_post`), a small made-up
//! ruleset. Its tools and runtime are read from the archive its author's source compiles to, as
//! the app reads an installed Ruleset's.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::package_mechanic::{
    materialize_package_mechanic, materialize_player_action_checker, MechanicFailure, PlayerDecision, Seen,
    PART_NOT_WORKED_OUT, VALUE_NOT_WORKED_OUT,
};
use sylvia_app::package_runtime::PACKAGE_RUNTIME_PATH;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_engine::ruleset::character_features::{self, CharacterFeatures, Pick};

const NAMESPACE: &str = "example.lantern-post";
const SOURCE: &str = include_str!("lantern_post/ruleset-source.yaml");

struct Installed {
    tools: Vec<ToolDeclaration>,
    runtime: Vec<u8>,
}

fn installed() -> &'static Installed {
    static INSTALLED: OnceLock<Installed> = OnceLock::new();
    INSTALLED.get_or_init(|| install(SOURCE))
}

fn install(source: &str) -> Installed {
    let draft = compile_ruleset_source(source.as_bytes()).expect("Lantern Post compiles").draft;
    let archive = materialize_package_archive(&[draft]).expect("Lantern Post archives");
    let admitted = admit_package_archive(&archive.archive).expect("the archive admits");
    let file = admitted
        .files
        .iter()
        .find(|file| file.member_name.ends_with(PACKAGE_RUNTIME_PATH))
        .expect("the archive holds a runtime");
    Installed {
        tools: admitted.manifests[0].tools.clone(),
        runtime: admitted.read_file(file).expect("the runtime reads"),
    }
}

/// The campaign: its state, its couriers and their sheets.
#[derive(Debug, Clone, PartialEq)]
struct Night {
    state: Json,
    entities: Json,
    sheets: Json,
    /// Whether couriers are taking turns, and whose it is.
    combat: Json,
}

impl Night {
    /// One courier, Ann, with these trades and knacks and three measures of oil.
    fn of(trades: &Json, knacks: &Json) -> Self {
        Self {
            state: json!({"dark": true}),
            entities: json!({"ann": {"oil": 3, "knacks": knacks}, "crate": {}}),
            sheets: json!({"ann": {"name": "Ann", "trades": trades}}),
            combat: json!({}),
        }
    }

    /// The same night after it is saved, closed and opened again.
    fn reopened(&self) -> Self {
        let again = |value: &Json| serde_json::from_str(&value.to_string()).expect("it reads back");
        Self {
            state: again(&self.state),
            entities: again(&self.entities),
            sheets: again(&self.sheets),
            combat: again(&self.combat),
        }
    }

    /// The night after Ann uses a feature of hers.
    fn uses(&self, feature: &str) -> Self {
        self.after("use_knack", &json!({"courier": "ann", "feature": feature}))
    }

    /// Why Ann can't use a feature: what the Game Master is told, then what the player's own check
    /// says.
    fn refusal(&self, feature: &str) -> String {
        let inputs = json!({"courier": "ann", "feature": feature});
        let player = self.check("use_knack", &inputs).reason.expect("the player's check refuses too");
        match self.call("use_knack", &inputs) {
            Err(MechanicFailure::Rejected(refused)) => format!("{refused:?} / {player}"),
            other => panic!("Ann can't use {feature}: {other:?}"),
        }
    }

    fn passes(&self, inputs: &Json) -> Self {
        let mut inputs = inputs.clone();
        inputs["courier"] = json!("ann");
        self.after("pass_time", &inputs)
    }

    /// Whether a courier's features say `label` on an errand.
    fn says(&self, courier: &str, label: &str) -> bool {
        let errand = self.after("run_errand", &json!({"courier": courier, "errand": "sneak"}));
        errand.state["errand"]["because"].as_array().unwrap().contains(&json!(label))
    }

    /// The night on a courier's turn, or between turns that are still being taken.
    fn on_turn_of(&self, courier: Option<&str>) -> Self {
        let mut night = self.clone();
        night.combat = json!({"turns_running": true, "walking": courier});
        night
    }

    fn by_day(mut self) -> Self {
        self.state["dark"] = json!(false);
        self
    }

    fn roots(&self) -> JsonMap {
        let mut roots = JsonMap::new();
        roots.insert(format!("{NAMESPACE}.state"), self.state.clone());
        roots.insert(format!("{NAMESPACE}.entities"), self.entities.clone());
        roots.insert(format!("{NAMESPACE}.combat"), self.combat.clone());
        roots
    }

    fn participants(&self) -> JsonMap {
        let sheets = self.sheets.as_object().expect("sheets");
        sheets
            .iter()
            .map(|(id, sheet)| (id.clone(), json!({"participant_id": id, "kind": "courier", "data": sheet})))
            .collect()
    }

    fn call(&self, tool: &str, parameters: &Json) -> Result<MechanicOutcome, MechanicFailure> {
        self.call_in(installed(), tool, parameters)
    }

    fn call_in(
        &self,
        installed: &Installed,
        tool: &str,
        parameters: &Json,
    ) -> Result<MechanicOutcome, MechanicFailure> {
        let declaration = installed.tools.iter().find(|declared| declared.name == tool).expect("a tool");
        materialize_package_mechanic(
            NAMESPACE,
            "1.0.0",
            &"a".repeat(64),
            declaration,
            &installed.runtime,
            &[],
        )
        .unwrap_or_else(|error| panic!("{tool} materializes: {error:?}"))
        .execute(&MechanicContext {
            campaign_id: "campaign".into(),
            campaign_revision: 1,
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: self.roots(),
            parameters: parameters.as_object().expect("inputs").clone(),
            participants: self.participants(),
            choice_resolution: None,
            by_player: false,
        })
    }

    /// The night after a call that succeeds.
    fn after(&self, tool: &str, parameters: &Json) -> Self {
        let outcome = self.call(tool, parameters).unwrap_or_else(|error| panic!("{tool} runs: {error:?}"));
        let mut next = self.clone();
        for mutation in outcome.mutations {
            match mutation.key.as_str() {
                "state" => next.state = mutation.value,
                "entities" => next.entities = mutation.value,
                "combat" => next.combat = mutation.value,
                other => panic!("unexpected root {other}"),
            }
        }
        next
    }

    /// What Ann's features did for an errand.
    fn errand(&self, errand: &str) -> Json {
        self.after("run_errand", &json!({"courier": "ann", "errand": errand})).state["errand"].clone()
    }

    /// The player's check of an action, before they take it.
    fn check(&self, tool: &str, parameters: &Json) -> PlayerDecision {
        let installed = installed();
        let declaration = installed.tools.iter().find(|declared| declared.name == tool).expect("a tool");
        materialize_player_action_checker(NAMESPACE, declaration, &installed.runtime)
            .unwrap_or_else(|error| panic!("{tool}'s check materializes: {error:?}"))
            .decide(
                parameters.as_object().expect("inputs"),
                &Seen { state: self.roots(), participants: self.participants() },
                &BTreeSet::new(),
            )
    }
}

/// Lantern Post's features, as its runtime declares them.
fn declared() -> CharacterFeatures {
    let runtime = std::str::from_utf8(&installed().runtime).expect("text");
    let runtime =
        sylvia_base::yaml::safe_load(runtime).expect("YAML").to_data().expect("data").expect("a value");
    character_features::declared(&runtime).expect("Lantern Post declares features")
}

/// The first value a pick offers: Lantern Post's lists are all written in its definitions.
fn first(pick: &Pick) -> Json {
    let Some(from) = &pick.from else { return json!(1) };
    let options = sylvia_base::yaml::Options::default();
    let source = sylvia_base::yaml::load(SOURCE, options).expect("the source reads").to_json().unwrap();
    let listed = source.pointer(&format!("/{}", from.replace('.', "/")));
    listed.and_then(|list| list.get(0)).unwrap_or_else(|| panic!("{from} lists something")).clone()
}

fn lampwright(rank: i64) -> Json {
    json!([{"id": "lampwright", "rank": rank}])
}

fn runner(rank: i64) -> Json {
    json!([{"id": "runner", "rank": rank}])
}

#[test]
fn a_feature_speaks_from_the_level_that_gives_it_and_reads_that_level() {
    let bonus = |rank: i64| {
        let errand = Night::of(&lampwright(rank), &json!([])).errand("search");
        (errand["bonus"].clone(), errand["because"].clone())
    };
    assert_eq!(bonus(2), (json!(0), json!([])));
    assert_eq!(bonus(3), (json!(1), json!(["Night Eyes"])));
    assert_eq!(bonus(6), (json!(2), json!(["Night Eyes", "Old Hand"])));
}

#[test]
fn a_feature_is_silent_when_its_condition_does_not_hold() {
    let night = Night::of(&lampwright(3), &json!([]));
    assert_eq!(night.errand("search")["bonus"], 1);
    assert_eq!(night.by_day().errand("search")["bonus"], 0);
}

#[test]
fn a_moment_no_feature_speaks_at_changes_nothing() {
    let errand = Night::of(&json!([]), &json!([])).errand("deliver");
    assert_eq!(errand["total"], errand["roll"]);
    let result = |key: &str| errand[key].clone();
    assert_eq!(
        ["bonus", "reroll_ones", "least", "oil", "help", "because"].map(result),
        [json!(0), json!(false), json!(null), json!(null), json!([]), json!([])]
    );
}

#[test]
fn any_of_several_holders_gives_a_feature_once() {
    let by_trade = Night::of(&runner(2), &json!([])).errand("sneak");
    let by_knack = Night::of(&json!([]), &json!(["light_feet"])).errand("sneak");
    let by_both = Night::of(&runner(2), &json!(["light_feet"])).errand("sneak");
    for errand in [&by_trade, &by_knack, &by_both] {
        assert_eq!((&errand["bonus"], &errand["reroll_ones"]), (&json!(1), &json!(true)), "{errand}");
    }
    let too_new = Night::of(&runner(1), &json!([])).errand("sneak");
    assert_eq!((&too_new["bonus"], &too_new["reroll_ones"]), (&json!(0), &json!(false)));
}

/// A trade's guild is looked up by the trade. A courier of another trade, of no guild, or whose
/// sheet is older than guilds, has none, and every errand still runs.
#[test]
fn a_lookup_that_finds_nothing_is_a_feature_not_held() {
    let because = |guilds: Option<Json>| {
        let mut night = Night::of(&lampwright(4), &json!([])).by_day();
        if let Some(guilds) = guilds {
            night.sheets["ann"]["guilds"] = guilds;
        }
        night.errand("search")["because"].clone()
    };
    assert_eq!(because(Some(json!({"lampwright": "night_watch"}))), json!(["The Watch's Ear"]));
    for guilds in [None, Some(json!(null)), Some(json!({})), Some(json!({"runner": "night_watch"}))] {
        assert_eq!(because(guilds.clone()), json!([]), "{guilds:?}");
    }
}

#[test]
fn several_features_changes_combine_as_the_moment_declares() {
    let mut night = Night::of(
        &json!([{"id": "lampwright", "rank": 6}, {"id": "runner", "rank": 2}]),
        &json!(["steady_hand"]),
    );
    night.entities["ann"]["oil"] = json!(6);
    let sneaking = night.errand("sneak");
    assert_eq!(sneaking["bonus"], 3, "2 from Night Eyes and 1 from Light Feet");
    assert_eq!(sneaking["least"], 3, "the highest of 2 and 3");
    assert_eq!(sneaking["oil"], 1, "the lowest of 2 and 1");
    let (roll, total) = (sneaking["roll"].as_i64().unwrap(), sneaking["total"].as_i64().unwrap());
    assert_eq!(total, roll.max(3) + 3);
    // In the order the author wrote them, whatever order the holder got them in.
    let delivering = night.errand("deliver");
    assert_eq!(delivering["help"], json!(["A short cut", "The baker", "The ferryman"]));
    assert_eq!(
        delivering["because"],
        json!(["Night Eyes", "Light Feet", "Steady Hand", "Old Hand", "Friends in Town"])
    );
    // Old Hand's oil depends on Ann's own state, and says nothing when it gives null.
    night.entities["ann"]["oil"] = json!(3);
    assert_eq!(night.errand("sneak")["oil"], 2);
}

#[test]
fn a_tool_whose_holder_is_nobody_hears_from_nobody() {
    let night = Night::of(&json!([]), &json!(["light_feet"]));
    let alone = night.after("go_together", &json!({"courier": "ann"})).state["errand"].clone();
    assert_eq!(alone, json!({"bonus": 9, "because": []}));
    let helped = night.after("go_together", &json!({"courier": "crate", "helper": "ann"}));
    assert_eq!(helped.state["errand"], json!({"bonus": 10, "because": ["Light Feet"]}));
}

#[test]
fn a_creature_without_a_record_or_the_lists_has_no_features() {
    let night = Night::of(&runner(5), &json!(["light_feet"]));
    let errand = night.after("run_errand", &json!({"courier": "crate", "errand": "sneak"}));
    assert_eq!(errand.state["errand"]["because"], json!([]));
}

#[test]
fn the_players_check_knows_what_the_features_decide() {
    let climb = json!({"courier": "ann"});
    let light = Night::of(&json!([]), &json!(["light_feet"]));
    assert_eq!(light.check("climb_wall", &climb).reason, None);
    assert_eq!(light.after("climb_wall", &climb).state["over_the_wall"], "ann");

    let heavy = Night::of(&json!([]), &json!([]));
    let refused = heavy.check("climb_wall", &climb).reason.expect("Ann can't climb");
    assert!(refused.contains("Only a light-footed courier can climb the wall."), "{refused}");
    assert!(matches!(heavy.call("climb_wall", &climb), Err(MechanicFailure::Rejected(_))));
}

#[test]
fn features_come_from_the_saved_state_alone() {
    let night = Night::of(&lampwright(3), &json!(["light_feet"]));
    let played = night.after("run_errand", &json!({"courier": "ann", "errand": "sneak"}));
    assert_eq!(played.entities, night.entities, "raising a moment writes nothing on the holder");
    let reopened = played.reopened();
    assert_eq!(reopened.errand("sneak")["because"], json!(["Night Eyes", "Light Feet"]));
    // A knack learned in play speaks at the next moment, with nothing else to update.
    let learned = reopened.after("learn_knack", &json!({"courier": "ann", "knack": "steady_hand"}));
    assert_eq!(learned.errand("sneak")["because"], json!(["Night Eyes", "Light Feet", "Steady Hand"]));
}

/// Night Eyes, answering as the ruleset doesn't.
fn night_eyes(answer: &str) -> String {
    let declared = "when: after_dark, changes: {bonus: level // 3}";
    assert!(SOURCE.contains(declared));
    SOURCE.replacen(declared, answer, 1)
}

/// Ann, who has Night Eyes and Old Hand, on an errand by `source`'s rules.
fn searching(source: &str) -> Result<MechanicOutcome, MechanicFailure> {
    let night = Night::of(&lampwright(6), &json!([]));
    night.call_in(&install(source), "run_errand", &json!({"courier": "ann", "errand": "search"}))
}

fn errand_of(outcome: &MechanicOutcome) -> &Json {
    &outcome.mutations.iter().find(|mutation| mutation.key == "state").expect("the night's state").value
        ["errand"]
}

/// The one value the action's record says couldn't be worked out, of those the player is told of.
fn gap(outcome: &MechanicOutcome) -> &JsonMap {
    assert!(outcome.result.contains_key(PART_NOT_WORKED_OUT), "the player and the GM are told");
    let kept: Vec<_> =
        outcome.consequences.iter().filter(|kept| kept["kind"] == VALUE_NOT_WORKED_OUT).collect();
    let [gap] = kept[..] else { panic!("one gap: {kept:?}") };
    assert_eq!(gap["player_told"], true);
    gap
}

/// A feature whose answer can't be worked out, or isn't what the moment takes, says nothing: not
/// even the part of it that is right. The other features speak, the action goes ahead, and the
/// record names the feature.
#[test]
fn a_feature_that_cant_be_worked_out_says_nothing_and_is_told() {
    let right = searching(SOURCE).expect("the errand runs");
    assert_eq!(errand_of(&right)["because"], json!(["Night Eyes", "Old Hand"]));
    assert!(!right.result.contains_key(PART_NOT_WORKED_OUT));
    for (answer, value) in [
        ("changes: {bonus: \"'three'\"}", "'three'"),
        ("changes: {bonus: 'definitions.rates[level]'}", "definitions.rates[level]"),
        ("changes: {bonus: 2, help: 'definitions.rates[level]'}", "definitions.rates[level]"),
        ("when: 'definitions.rates[level] > 1', changes: {bonus: 2}", "definitions.rates[level] > 1"),
        ("changes: {bonus: 2, luck: 1}", "1"),
    ] {
        let outcome = searching(&night_eyes(answer)).unwrap_or_else(|error| panic!("{answer}: {error:?}"));
        let errand = errand_of(&outcome);
        assert_eq!((&errand["bonus"], &errand["help"]), (&json!(0), &json!([])), "{answer}");
        assert_eq!(errand["because"], json!(["Old Hand"]), "{answer}");
        let gap = gap(&outcome);
        assert_eq!(gap["value"], value);
        assert!(gap["rule"].as_str().unwrap().ends_with("feature night_eyes"), "{gap:?}");
    }
}

/// So does a source that can't be read, for the features held through it.
#[test]
fn a_source_that_cant_be_worked_out_gives_nothing_and_is_told() {
    let declared = "from: actor_state.knacks";
    let broken = SOURCE.replacen(declared, "from: definitions.trades", 1);
    assert_ne!(broken, SOURCE);
    let outcome = searching(&broken).expect("the errand runs");
    assert_eq!(errand_of(&outcome)["because"], json!(["Night Eyes", "Old Hand"]));
    let gap = gap(&outcome);
    assert!(gap["rule"].as_str().unwrap().ends_with("source knack"), "{gap:?}");
}

/// Every mistake in a declaration the check would name, played as if nobody had run the check: the
/// feature with the mistake says nothing, the others speak, and the errand is run. Told where the
/// mistake is met in play; a feature that can't be read at all has no holder to tell of.
#[test]
fn a_mistaken_declaration_never_stops_an_errand() {
    let held = "held_by: {trade: lampwright, level: 3}";
    let bonus = "changes: {bonus: level // 3}";
    for (find, replace, because, told) in [
        (bonus, "changes: {reroll_ones: 1}", vec!["Old Hand"], true),
        (bonus, "changes: {bonus: true}", vec!["Old Hand"], true),
        (bonus, "changes: {least: [1, 2]}", vec!["Old Hand"], true),
        (held, "held_by: {trade: lampwright, knack: light_feet}", vec!["Old Hand"], false),
        (held, "held_by: {level: 3}", vec!["Old Hand"], false),
        ("from: actor_state.knacks", "from: actor_state.oil", vec!["Night Eyes", "Old Hand"], true),
        ("level: row.rank, names: trades", "level: row.id, names: trades", vec![], true),
        ("when: after_dark, changes", "when: errand == 'serch', changes", vec!["Old Hand"], false),
    ] {
        let broken = SOURCE.replacen(find, replace, 1);
        assert_ne!(broken, SOURCE);
        let outcome = searching(&broken).unwrap_or_else(|error| panic!("{replace}: {error:?}"));
        let errand = errand_of(&outcome);
        assert_eq!(errand["because"], json!(because), "{replace}");
        assert!(errand["total"].is_i64(), "{replace}: the errand is run");
        assert_eq!(outcome.result.contains_key(PART_NOT_WORKED_OUT), told, "{replace}");
        if told {
            gap(&outcome);
        }
    }
}

/// A creature has no sheet. A feature that adds to what a sheet says is nothing to it, and one that
/// only compares speaks as it does for anyone.
#[test]
fn a_creature_without_a_sheet_acts_whatever_its_features_read() {
    let mut night = Night::of(&json!([]), &json!([]));
    night.entities["crate"] = json!({"knacks": ["steady_hand"]});
    let sneaks = |changes: &str| {
        let source = SOURCE.replacen("changes: {least: 2, oil: 2}", changes, 1);
        assert_ne!(source, SOURCE);
        night
            .call_in(&install(&source), "run_errand", &json!({"courier": "crate", "errand": "sneak"}))
            .unwrap_or_else(|error| panic!("{changes}: {error:?}"))
    };
    for changes in ["changes: {bonus: actor.data.bearing + 1}", "changes: {bonus: len(actor.data.trades)}"] {
        let outcome = sneaks(changes);
        assert_eq!(errand_of(&outcome)["because"], json!([]), "{changes}");
        assert!(gap(&outcome)["rule"].as_str().unwrap().ends_with("feature steady_hand"), "{changes}");
    }
    let compared = sneaks("when: actor == null, changes: {least: 2}");
    assert_eq!(errand_of(&compared)["because"], json!(["Steady Hand"]));
    assert!(!compared.result.contains_key(PART_NOT_WORKED_OUT));
}

/// A tool that has nothing to give says null, and a feature that adds to it says nothing.
#[test]
fn a_moment_given_nothing_is_reached_by_the_features_that_dont_need_it() {
    let source = night_eyes("changes: {bonus: after_dark // 5}").replacen("state.dark}}", "null}}", 1);
    let outcome = searching(&source).expect("the errand runs");
    assert_eq!(errand_of(&outcome)["because"], json!(["Old Hand"]));
    assert_eq!(gap(&outcome)["value"], "after_dark // 5");
}

/// A sheet saved by hand may hold a rank as 3.0, which is rank 3.
#[test]
fn a_rank_saved_with_a_point_counts() {
    let because = |rank: f64| {
        let trades = json!([{"id": "lampwright", "rank": rank}]);
        Night::of(&trades, &json!([])).errand("search")["because"].clone()
    };
    assert_eq!(because(3.0), json!(["Night Eyes"]));
    assert_eq!(because(2.0), json!([]));
}

/// A value the tool can't give is nothing to the features, and is told like any of its values.
#[test]
fn a_moment_given_what_cant_be_worked_out_is_still_reached() {
    let broken = SOURCE.replacen("after_dark: state.dark", "after_dark: 'definitions.rates[errand]'", 1);
    assert_ne!(broken, SOURCE);
    let outcome = searching(&broken).expect("the errand runs");
    assert_eq!(errand_of(&outcome)["because"], json!(["Old Hand"]));
    assert_eq!(gap(&outcome)["value"], "definitions.rates[errand]");
}

/// A tool that must be right or not happen is refused for a feature's gap as for its own.
#[test]
fn a_tool_that_refuses_gaps_refuses_a_features() {
    let refuses = |source: String| {
        let family = "\n  errand:\n    parameters:";
        assert!(source.contains(family));
        searching(&source.replace(family, "\n  errand:\n    failed_values: refuse\n    parameters:"))
    };
    assert!(refuses(SOURCE.to_owned()).is_ok());
    let refused = refuses(night_eyes("changes: {bonus: 'definitions.rates[level]'}"));
    let Err(MechanicFailure::NotWorkedOut(gaps)) = refused else { panic!("refused whole: {refused:?}") };
    assert!(gaps[0].rule.ends_with("feature night_eyes"), "{gaps:?}");
}

/// It is refused for what it reads. One that raises the moment and never looks at the result goes on,
/// and the gap is told.
#[test]
fn a_tool_that_refuses_gaps_goes_on_when_it_reads_none() {
    let bad = "changes: {bonus: 'definitions.rates[1]'}";
    let source = SOURCE.replacen("changes: {least: 2, oil: 2}", bad, 1).replacen(
        "\n  pair:\n    parameters:",
        "\n  pair:\n    failed_values: refuse\n    parameters:",
        1,
    );
    let reads = "value: {bonus: _helped.bonus + _level, because: _helped.said}";
    assert!(source.contains(bad) && source.contains("refuse") && source.contains(reads));
    let night = Night::of(&json!([]), &json!(["steady_hand"]));
    let go = |source: &str| {
        night.call_in(&install(source), "go_together", &json!({"courier": "crate", "helper": "ann"}))
    };
    assert!(matches!(go(&source), Err(MechanicFailure::NotWorkedOut(_))));
    // Nothing of the result read, and a part of it that no feature's gap is in.
    for others in ["value: {bonus: _level, because: []}", "value: {bonus: _level, because: _helped.said}"] {
        let unread =
            go(&source.replacen(reads, others, 1)).unwrap_or_else(|error| panic!("{others}: {error:?}"));
        assert!(gap(&unread)["rule"].as_str().unwrap().ends_with("feature steady_hand"), "{others}");
    }
}

/// What the tool gives a moment and can't work out counts once a feature the holder has reads it.
#[test]
fn a_tool_that_refuses_gaps_goes_on_when_no_feature_reads_what_it_gives() {
    let family = "\n  errand:\n    parameters:";
    let given = "after_dark: state.dark";
    let errand = |source: String| {
        assert!(source.contains(family) && source.contains(given));
        searching(
            &source.replace(family, "\n  errand:\n    failed_values: refuse\n    parameters:").replacen(
                given,
                "after_dark: 'definitions.rates[errand]'",
                1,
            ),
        )
    };
    assert!(matches!(errand(SOURCE.to_owned()), Err(MechanicFailure::NotWorkedOut(_))));
    let unread = errand(night_eyes("changes: {bonus: level // 3}")).expect("it goes on");
    assert_eq!(errand_of(&unread)["because"], json!(["Night Eyes", "Old Hand"]));
    assert_eq!(gap(&unread)["value"], "definitions.rates[errand]");
}

/// A change's text is a formula when it reads a name the answer has, and is the text itself
/// otherwise, as in every rule. The tool's own names aren't the answer's.
#[test]
fn a_changes_text_is_a_formula_when_it_reads_a_name_the_answer_has() {
    for (text, given) in [
        ("errand", "search"),
        ("\"'errand'\"", "errand"),
        ("by lamplight", "by lamplight"),
        ("fire-bolt", "fire-bolt"),
        ("lantern", "lantern"),
        ("courier", "courier"),
        ("ann", "ann"),
    ] {
        let outcome = searching(&night_eyes(&format!("changes: {{help: {text}}}"))).expect("it runs");
        assert_eq!(errand_of(&outcome)["help"], json!([given]), "{text}");
        assert!(!outcome.result.contains_key(PART_NOT_WORKED_OUT), "{text}");
    }
}

/// Every feature the ruleset declares speaks at least once in play, found from the declarations:
/// a feature added to the ruleset is played by this test without a line written for it.
#[test]
fn every_declared_feature_speaks_when_its_holder_reaches_its_moment() {
    let declared = declared();
    assert!(!declared.features.is_empty());
    for (name, feature) in declared.features.iter().filter(|(_, feature)| !feature.answers.is_empty()) {
        for held in &feature.held_by {
            // One held only while another is in effect is its holder's who uses that one.
            let during = held.during.as_ref().map(|during| &declared.features[during]);
            let by = held
                .row
                .as_ref()
                .or(during.and_then(|during| during.held_by[0].row.as_ref()))
                .expect("a row");
            let (trades, knacks) = match by.source.as_str() {
                "trade" => (json!([{"id": by.id, "rank": by.level.unwrap_or(1)}]), json!([])),
                "knack" => (json!([]), json!([by.id])),
                "guild" => (lampwright(by.level.unwrap_or(1)), json!([])),
                other => panic!("no holder is made through '{other}'"),
            };
            let mut night = Night::of(&trades, &knacks);
            night.sheets["ann"]["guilds"] = json!({"lampwright": by.id});
            night = night.on_turn_of(Some("ann"));
            if let Some(during) = &held.during {
                night = night.uses(during);
            }
            if feature.used.as_ref().is_some_and(|used| used.lasts.is_some()) {
                let mut inputs = json!({"courier": "ann", "feature": name});
                for (input, pick) in feature.used.iter().flat_map(|used| &used.picks) {
                    inputs[input] = first(pick);
                }
                night = night.after("use_knack", &inputs);
            } else if feature.lasts().is_some() {
                let on_ann = json!({"courier": "ann", "friend": "ann", "does": "dazzle"});
                night = night.after("tend_lamp", &on_ann);
            }
            let heard = ["deliver", "search", "sneak"].iter().any(|errand| {
                let because = night.errand(errand)["because"].clone();
                because.as_array().unwrap().contains(&json!(feature.label))
            });
            assert!(heard, "{name} speaks when held by {by:?}");
        }
    }
}

#[test]
fn a_use_does_what_it_says_and_costs_what_it_says() {
    let night = Night::of(&lampwright(2), &json!([]));
    let lit = night.uses("flare");
    assert_eq!((&lit.state["lit_by"], &lit.entities["ann"]["oil"]), (&json!("ann"), &json!(2)));
    // It has no limit but what it costs, and leaves nothing behind on Ann.
    assert_eq!(lit.entities["ann"].get("feature_uses"), None);

    let mut dry = night.clone();
    dry.entities["ann"]["oil"] = json!(0);
    assert!(dry.refusal("flare").contains("Oil"), "{}", dry.refusal("flare"));
    assert!(night.by_day().refusal("flare").contains("It isn't dark yet."));
}

#[test]
fn a_use_that_needs_a_pick_is_paid_and_done_by_what_was_picked() {
    let night = Night::of(&runner(1), &json!([]));
    let share = |picks: Json| {
        let mut inputs = json!({"courier": "ann", "feature": "share_oil"});
        inputs.as_object_mut().unwrap().extend(picks.as_object().unwrap().clone());
        inputs
    };
    let shared = night.after("use_knack", &share(json!({"street": "quay", "measures": 2})));
    assert_eq!((&shared.state["lit_by"], &shared.entities["ann"]["oil"]), (&json!("quay"), &json!(1)));
    for short in [json!({}), json!({"street": "quay"}), json!({"measures": 1})] {
        let refused = night.check("use_knack", &share(short.clone())).reason;
        assert_eq!(refused.as_deref(), Some("Make your pick first."), "{short}");
        assert!(night.call("use_knack", &share(short)).is_err());
    }
    let more = night.check("use_knack", &share(json!({"street": "quay", "measures": 4}))).reason;
    assert!(more.expect("Ann has 3").contains("Oil"));
    // Nobody is asked for the picks of a feature they aren't using.
    night.uses("quick_step");
}

#[test]
fn only_one_who_has_a_feature_can_use_it() {
    let refused = Night::of(&lampwright(1), &json!([])).refusal("flare");
    assert!(refused.contains("doesn't have Flare") && refused.contains("You don't have Flare."), "{refused}");
    assert!(Night::of(&runner(9), &json!([])).refusal("flare").contains("doesn't have Flare"));
}

#[test]
fn a_limited_use_is_spent_until_its_own_period_begins() {
    // Rank 3 lights the lamp twice a night.
    let night = Night::of(&lampwright(3), &json!([]));
    let twice = night.uses("hooded_lamp").reopened().uses("hooded_lamp").reopened();
    assert_eq!(twice.entities["ann"]["feature_uses"], json!({"hooded_lamp": 2}));
    let refused = twice.refusal("hooded_lamp");
    assert!(
        refused.contains("Every use of Hooded Lamp is spent. They come back when the next night falls."),
        "{refused}"
    );
    // Another period brings nothing back.
    let belled = twice.passes(&json!({"bell": true}));
    assert_eq!(belled.entities["ann"]["feature_uses"], json!({"hooded_lamp": 2}));
    let again = twice.passes(&json!({"nightfall": true}));
    assert_eq!(again.entities["ann"]["feature_uses"], json!({}));
    again.uses("hooded_lamp");
    // One use given back is one use, and only one that was spent can be.
    let refilled = twice.after("tend_lamp", &json!({"courier": "ann", "does": "refill"}));
    assert_eq!(refilled.entities["ann"]["feature_uses"], json!({"hooded_lamp": 1}));
    assert!(night.call("tend_lamp", &json!({"courier": "ann", "does": "refill"})).is_err());
}

#[test]
fn a_lasting_use_is_in_effect_until_its_time_is_up() {
    // Ten minutes for each rank, two ticks a minute.
    let lit = Night::of(&lampwright(3), &json!([])).uses("hooded_lamp").reopened();
    assert_eq!(
        lit.entities["ann"]["features_in_effect"],
        json!([{"feature": "hooded_lamp", "from": "ann", "until": 60}])
    );
    assert!(lit.says("ann", "Lamplight"));
    assert!(lit.passes(&json!({"ticks": 59})).reopened().says("ann", "Lamplight"));
    let out = lit.passes(&json!({"ticks": 60}));
    assert!(!out.says("ann", "Lamplight"));
    // Lighting it again replaces the row that is over.
    let relit = out.uses("hooded_lamp");
    assert_eq!(
        relit.entities["ann"]["features_in_effect"],
        json!([{"feature": "hooded_lamp", "from": "ann", "until": 120}])
    );
    // It can be ended early.
    let doused = lit.after("tend_lamp", &json!({"courier": "ann", "does": "put_out"}));
    assert_eq!(doused.entities["ann"]["features_in_effect"], json!([]));
    assert!(!doused.says("ann", "Lamplight"));
}

/// Which moth it is counts for as long as the shape lasts.
#[test]
fn a_lasting_use_remembers_what_was_picked() {
    let night = Night::of(&lampwright(3), &json!([]));
    let becomes = |night: &Night, moth: &str| {
        night.after("use_knack", &json!({"courier": "ann", "feature": "moth_shape", "moth": moth})).reopened()
    };
    let bonus = |night: &Night| night.errand("sneak")["bonus"].clone();
    let before = bonus(&night).as_i64().expect("a bonus");
    let dusk = becomes(&night, "dusk");
    assert_eq!(
        dusk.entities["ann"]["features_in_effect"],
        json!([{"feature": "moth_shape", "from": "ann", "until": 20, "kept": {"moth": "dusk"}}])
    );
    assert_eq!(bonus(&dusk), json!(before + 3));
    // Another shape takes the first one's place.
    let hawk = becomes(&dusk, "hawk");
    assert_eq!(bonus(&hawk), json!(before + 1));
    let over = hawk.passes(&json!({"ticks": 20}));
    assert_eq!(bonus(&over), json!(before));
    // A feature that keeps nothing saves nothing more than it did.
    let lit = night.uses("hooded_lamp");
    assert_eq!(lit.entities["ann"]["features_in_effect"][0].get("kept"), None);
}

#[test]
fn a_feature_can_be_in_effect_on_another() {
    let mut night = Night::of(&lampwright(3), &json!([]));
    night.entities["ben"] = json!({"oil": 0, "knacks": []});
    night.sheets["ben"] = json!({"name": "Ben", "trades": []});
    assert!(!night.says("ben", "Lamplight"));
    let shared = night.after("tend_lamp", &json!({"courier": "ann", "friend": "ben", "does": "share"}));
    // As long as Ann's would last, and hers, not his.
    assert_eq!(
        shared.entities["ben"]["features_in_effect"],
        json!([{"feature": "hooded_lamp", "from": "ann", "until": 60}])
    );
    assert!(shared.says("ben", "Lamplight") && !shared.says("ann", "Lamplight"));
}

/// What a courier does to another: nobody uses it, its time is the one's who did it, and it ends
/// whoever's it is.
#[test]
fn an_effect_with_no_use_is_started_on_another_and_ended_by_them() {
    let mut night = Night::of(&lampwright(3), &json!([]));
    night.entities["ben"] = json!({"oil": 0, "knacks": []});
    night.sheets["ben"] = json!({"name": "Ben", "trades": []});
    let dazzled = night.after("tend_lamp", &json!({"courier": "ann", "friend": "ben", "does": "dazzle"}));
    assert_eq!(
        dazzled.entities["ben"]["features_in_effect"],
        json!([{"feature": "dazzled", "from": "ann", "until": 30}])
    );
    let dazzled = dazzled.reopened();
    assert!(dazzled.says("ben", "Dazzled") && !dazzled.says("ann", "Dazzled"));
    assert!(!dazzled.passes(&json!({"ticks": 30})).says("ben", "Dazzled"));
    let better = dazzled.after("tend_lamp", &json!({"courier": "ben", "does": "rub_eyes"}));
    assert_eq!(better.entities["ben"]["features_in_effect"], json!([]));
    // It is no use of a feature, so nobody can ask for it.
    // It is no feature to use: the tool's list of them hasn't it.
    let used = night.call("use_knack", &json!({"courier": "ann", "feature": "dazzled"}));
    assert!(format!("{used:?}").contains("'feature' must be one of"), "{used:?}");
}

#[test]
fn a_use_that_lasts_turns_ends_with_them() {
    let mut night = Night::of(&runner(3), &json!([])).on_turn_of(Some("ann"));
    night.entities["ann"]["turns"] = json!(4);
    let quick = night.uses("quick_step").reopened();
    assert_eq!(
        quick.entities["ann"]["features_in_effect"],
        json!([{"feature": "quick_step", "from": "ann", "turn_of": "ann", "until_turn": 5}])
    );
    assert_eq!(quick.errand("search")["bonus"], 2);
    let next_turn = quick.passes(&json!({"new_turn": true}));
    assert_eq!(next_turn.errand("search")["bonus"], 0, "her next turn has started");
    let mut over = quick.clone();
    over.combat = json!({});
    assert_eq!(over.errand("search")["bonus"], 0, "nobody is taking turns");
    // A feature held only during another still asks for its own level.
    let new = Night::of(&runner(2), &json!([])).on_turn_of(Some("ann"));
    assert_eq!(new.uses("quick_step").errand("search")["bonus"], 0);
}

#[test]
fn a_use_can_last_to_the_end_of_a_turn() {
    let mut night = Night::of(&runner(2), &json!([])).on_turn_of(Some("ann"));
    night.entities["ann"]["turns"] = json!(4);
    // To the end of her next turn: through her own, the others' and her next.
    let deep = night.uses("deep_breath").reopened();
    assert_eq!(
        deep.entities["ann"]["features_in_effect"],
        json!([{"feature": "deep_breath", "from": "ann", "turn_of": "ann", "until_turn": 5, "through": true}])
    );
    let after = |night: &Night, walking: &str, turns: i64| {
        let mut later = night.on_turn_of(Some(walking));
        later.entities["ann"]["turns"] = json!(turns);
        later
    };
    for (walking, turns, held) in [("ann", 4, true), ("ben", 4, true), ("ann", 5, true), ("ben", 5, false)] {
        assert_eq!(after(&deep, walking, turns).says("ann", "Deep Breath"), held, "{walking} {turns}");
    }
    // To the end of this turn.
    let dashing = night.uses("dash");
    assert!(dashing.says("ann", "Dash"));
    assert!(!after(&dashing, "ben", 4).says("ann", "Dash"));
    // Another's turn is this turn too, when she acts in it.
    night.entities["ben"] = json!({"turns": 7});
    let answering = night.on_turn_of(Some("ben")).uses("dash");
    assert!(answering.says("ann", "Dash"));
    assert!(!after(&answering, "ann", 5).says("ann", "Dash"));
}

/// The night's end stops the turns, and what was to last some of them isn't back with the next night's,
/// whose count goes on from the same number. What lasts by the clock goes on.
#[test]
fn a_use_that_lasts_turns_is_not_back_when_turns_start_again() {
    let ends_the_night = "action_guarantees:\n  format: 1\n  boundaries: {fight_end: [light_or_douse]}\n";
    let source = SOURCE.replacen("action_guarantees:\n  format: 1\n", ends_the_night, 1);
    assert_ne!(source, SOURCE);
    let ending = install(&source);
    let mut night = Night::of(&runner(3), &json!([])).on_turn_of(Some("ann"));
    night.entities["ann"]["turns"] = json!(4);
    let by_the_clock = json!({"feature": "deep_breath", "from": "ben", "until": 900});
    for feature in ["quick_step", "deep_breath", "dash"] {
        let mut used = night.uses(feature);
        let rows = used.entities["ann"]["features_in_effect"].as_array_mut().unwrap();
        assert_eq!(rows.len(), 1, "{feature}");
        rows.push(by_the_clock.clone());
        let ended = used.call_in(&ending, "light_or_douse", &json!({"dark": true})).unwrap();
        let left = ended.mutations.iter().find(|mutation| mutation.key == "entities").expect(feature);
        assert_eq!(left.value["ann"]["features_in_effect"], json!([by_the_clock]), "{feature}");
    }
}

#[test]
fn a_use_that_lasts_turns_is_timed_by_the_clock_when_nobody_takes_them() {
    let mut night = Night::of(&runner(2), &json!([]));
    night.combat = json!({});
    night.state["ticks"] = json!(6);
    for (feature, label) in [("quick_step", None), ("deep_breath", Some("Deep Breath"))] {
        let used = night.uses(feature).reopened();
        assert_eq!(
            used.entities["ann"]["features_in_effect"],
            json!([{"feature": feature, "from": "ann", "until": 7}]),
            "a round is one tick"
        );
        if let Some(label) = label {
            assert!(!night.says("ann", label), "not before it is used");
            assert!(used.says("ann", label));
            assert!(!used.passes(&json!({"ticks": 1})).says("ann", label));
        }
    }
}

/// Every feature with a use is used once by one who has it, found from the declarations.
#[test]
fn every_declared_use_can_be_used() {
    let declared = declared();
    let used: Vec<_> = declared.features.iter().filter(|(_, feature)| feature.used.is_some()).collect();
    assert!(!used.is_empty());
    for (name, feature) in used {
        let by = feature.held_by[0].row.as_ref().expect("a row");
        let mut night = Night::of(&json!([{"id": by.id, "rank": by.level.unwrap_or(1)}]), &json!([]))
            .on_turn_of(Some("ann"));
        night.entities["ben"] = json!({"oil": 0, "knacks": []});
        night.sheets["ben"] = json!({"name": "Ben", "trades": []});
        let mut inputs = json!({"courier": "ann", "feature": name});
        let used = feature.used.as_ref().expect("a use");
        for (input, words) in &used.chosen {
            assert_eq!(night.check("use_knack", &inputs).reason.as_ref(), Some(words), "{name}");
            inputs[input] = json!("ben");
        }
        let picks = &used.picks;
        if !picks.is_empty() {
            let unpicked = night.check("use_knack", &inputs).reason;
            assert_eq!(unpicked.as_deref(), Some("Make your pick first."), "{name}");
        }
        for (input, pick) in picks {
            inputs[input] = first(pick);
        }
        assert_eq!(night.check("use_knack", &inputs).reason, None, "{name} is offered");
        let after = night.after("use_knack", &inputs);
        assert_ne!(after, night, "{name} does something");
    }
}

/// What one raised moment costs, printed: 200 features answering at one moment, for a courier who
/// has them all, one who has none, and the same tool without the step. It is run by hand, with
/// `--ignored --nocapture` after the test's name.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_raised_moment_costs() {
    let features: String = (0..200)
        .map(|index| {
            format!(
                "    trait_{index}:\n      label: Trait {index}\n      held_by: {{trade: lampwright, level: {}}}\n      \
                 answers: {{at: errand_roll, when: errand == 'sneak' and actor_state.oil > 0, changes: {{bonus: 1}}}}\n",
                index % 20 + 1
            )
        })
        .collect();
    let many = SOURCE.replacen("  features:\n", &format!("  features:\n{features}"), 1);
    let (before, rest) =
        many.split_once("    - moment: {name: errand_roll, holder: courier, gives: {errand: errand").unwrap();
    let (_, after) = rest.split_once("store_as: _features\n").unwrap();
    let silent = "    - set: {field: _features, value: {bonus: 0, reroll_ones: false, least: null, oil: null, help: null, said: null}}\n";
    let without = format!("{before}{silent}{after}");
    let inputs = json!({"courier": "ann", "errand": "sneak"});
    let time = |source: &str, night: &Night| {
        let installed = install(source);
        let declaration = installed.tools.iter().find(|tool| tool.name == "run_errand").unwrap();
        let mechanic = materialize_package_mechanic(
            NAMESPACE,
            "1.0.0",
            &"a".repeat(64),
            declaration,
            &installed.runtime,
            &[],
        )
        .unwrap();
        let context = MechanicContext {
            campaign_id: "campaign".into(),
            campaign_revision: 1,
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: night.roots(),
            parameters: inputs.as_object().unwrap().clone(),
            participants: night.participants(),
            choice_resolution: None,
            by_player: false,
        };
        let runs = 500;
        let started = std::time::Instant::now();
        for _ in 0..runs {
            mechanic.execute(&context).expect("the errand runs");
        }
        started.elapsed().as_secs_f64() * 1e6 / f64::from(runs)
    };
    let all = Night::of(&lampwright(20), &json!([]));
    let none = Night::of(&runner(1), &json!([]));
    println!(
        "one errand, in microseconds: without the step {:.0}, holding none of 200 features {:.0}, holding all {:.0}",
        time(&without, &all),
        time(&many, &none),
        time(&many, &all)
    );
}
