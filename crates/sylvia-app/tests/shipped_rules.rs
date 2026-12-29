//! The gaps in rules already published: a campaign that stays on them isn't told of the listed ones,
//! and the list is for those exact packages only.

use serde_json::{json, Value as Json};
use std::path::Path;
use sylvia_app::package_mechanic::{materialize_package_mechanic, PART_NOT_WORKED_OUT, VALUE_NOT_WORKED_OUT};
use sylvia_app::shipped_rules::{gaps, packages, stand_as};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::package_library::ToolDeclaration;

/// The rule `rule` of the package `(id, version, content_sha256)`, whose one step saves `name`, which
/// nothing ever sets.
fn saves_nothing(package: (&str, &str, &str), rule: &str, name: &str) -> MechanicOutcome {
    let saves =
        json!({"set": {"field": "state.kept", "value": name}, "condition": format!("{name} == null")});
    plays(package, rule, json!([saves]))
}

fn plays((id, version, sha256): (&str, &str, &str), rule: &str, effects: Json) -> MechanicOutcome {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": id},
        "tools": {rule: {
            "parameters": [],
            "effects": effects,
        }},
    });
    let declaration = ToolDeclaration {
        name: rule.into(),
        capability: id.into(),
        input_schema:
            json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false})
                .as_object()
                .unwrap()
                .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    let mechanic =
        materialize_package_mechanic(id, version, sha256, &declaration, runtime.to_string().as_bytes(), &[])
            .expect("the rule is ready");
    let state = ["state", "entities", "combat"].map(|key| (format!("{id}.{key}"), json!({})));
    let context = MechanicContext {
        campaign_id: "campaign".into(),
        campaign_revision: 1,
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: JsonMap::from_iter(state),
        parameters: JsonMap::new(),
        participants: JsonMap::new(),
        choice_resolution: None,
        by_player: false,
    };
    mechanic.execute(&context).expect("the action goes ahead")
}

/// Whether the player and the Game Master are told; the private record is there either way.
fn is_told(outcome: &MechanicOutcome) -> bool {
    let records: Vec<&JsonMap> =
        outcome.consequences.iter().filter(|record| record["kind"] == VALUE_NOT_WORKED_OUT).collect();
    let [record] = &records[..] else { panic!("one record, not {records:?}") };
    let told = outcome.result.contains_key(PART_NOT_WORKED_OUT);
    assert_eq!(record["player_told"], told);
    told
}

#[test]
fn only_a_listed_gap_of_an_exact_shipped_package_is_not_told() {
    let (rule, name) = gaps()
        .iter()
        .flat_map(|(rule, values)| values.iter().map(move |value| (rule, value)))
        .find(|(_, value)| value.starts_with('_') && value.chars().all(|c| c == '_' || c.is_alphanumeric()))
        .expect("a listed name that is never set");
    for package in packages() {
        let shipped = (package.id.as_str(), package.version.as_str(), package.content_sha256.as_str());
        let (id, version, sha256) = shipped;
        assert!(!is_told(&saves_nothing(shipped, rule, name)), "Sylvia {}", package.release);
        assert!(is_told(&saves_nothing(shipped, rule, "_another_name")));
        assert!(is_told(&saves_nothing(shipped, "another_rule", name)));
        assert!(is_told(&saves_nothing((id, version, &"a".repeat(64)), rule, name)));
        assert!(is_told(&saves_nothing(("example.ferry", version, sha256), rule, name)));
    }
}

/// A creature that has a feeling about somebody else, and none about the one it is fighting, keeps the
/// Opportunity Attack the published rules give it. Any other package gets an empty value.
#[test]
fn one_listed_gap_stands_as_yes_in_the_shipped_packages_only() {
    let listed: Vec<(&String, &String, &bool)> = stand_as()
        .iter()
        .flat_map(|(rule, values)| values.iter().map(move |(value, answer)| (rule, value, answer)))
        .collect();
    let [(rule, value, true)] = listed[..] else { panic!("one value that stands as yes, not {listed:?}") };
    assert!(gaps()[rule].contains(value));
    let kept = |package| {
        let reactor = json!({"attitudes": {"somebody_else": "friendly"}, "fighting_actor_ids": ["mover"]});
        let effects = json!([
            {"set": {"field": "_reactors", "value": [reactor]}},
            {"set": {"field": "_mover_state_id", "value": "mover"}},
            {"for_each": {"collection": "_reactors", "as": "reactor_state", "do": [
                {"set": {"field": "state.kept", "value": value}},
            ]}},
        ]);
        let outcome = plays(package, rule, effects);
        let saved = outcome.mutations.iter().find(|change| change.key.ends_with("state"));
        saved.expect("the rule saves its value").value["kept"].clone()
    };
    let edited = "a".repeat(64);
    for package in packages() {
        let (id, version) = (package.id.as_str(), package.version.as_str());
        assert_eq!(kept((id, version, &package.content_sha256)), true, "Sylvia {}", package.release);
        assert_eq!(kept((id, version, &edited)), Json::Null);
    }
}

/// Published rules never change, so neither does this list. A gap found in rules Sylvia still
/// ships is corrected there.
#[test]
fn the_list_is_for_two_published_packages_and_does_not_grow() {
    let releases: Vec<&str> = packages().iter().map(|package| package.release.as_str()).collect();
    assert_eq!(releases, ["0.4.1", "0.4.2"]);
    assert_eq!(gaps().values().map(|values| values.len()).sum::<usize>(), 69);
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for package in packages() {
        let kept = repository.join(format!("tests/fixtures/shipped-{}", package.release));
        let root = if kept.is_dir() { kept } else { repository.clone() };
        let record = std::fs::read(root.join("rulesets/srd-lite/package-record.json")).expect("the record");
        let record: Json = serde_json::from_slice(&record).expect("a record");
        assert_eq!(
            [&record["id"], &record["version"], &record["content_sha256"]],
            [&package.id, &package.version, &package.content_sha256].map(|text| text.as_str()),
            "Sylvia {}",
            package.release
        );
    }
}
