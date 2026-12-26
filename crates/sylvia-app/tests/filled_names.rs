//! A package that requires `whole_filled_names.v1` has each value filled into a written field's path
//! kept as one name; any other package has it divided at its full stops.

use serde_json::json;
use sylvia_app::package_mechanic::{filled_names_of, materialize_package_mechanic};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::{
    ToolDeclaration, ENGINE_FEATURE_WHOLE_FILLED_NAMES, SUPPORTED_ENGINE_FEATURES,
};

const NAMESPACE: &str = "test.stores";

const RUNTIME: &str = "
sylvia_gm_runtime: {format: 1, state_namespace: test.stores}
tools:
  store_goods:
    description: Write down a count.
    parameters:
    - {name: goods, type: string, required: true}
    effects:
    - set: {field: 'state.hold.{goods}', value: 5}
    - increment: {field: 'state.hold.{goods}', amount: 2}
    metadata: {visible_to_player: true}
";

/// What `state` holds after a package that requires `features` stores `goods`.
fn stored(features: &[&str], goods: &str) -> Json {
    let compatibility = json!({"host_contract": 1, "runtime_format": 1, "requires": features});
    let declaration = ToolDeclaration {
        name: "store_goods".into(),
        capability: NAMESPACE.into(),
        input_schema: json!({
            "type": "object", "properties": {"goods": {"type": "string"}}, "required": ["goods"],
            "additionalProperties": false,
        })
        .as_object()
        .unwrap()
        .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &declaration,
        filled_names_of(compatibility.as_object().unwrap()),
        RUNTIME.as_bytes(),
    )
    .unwrap_or_else(|error| panic!("the tool materializes: {error:?}"));
    let state = ["state", "entities", "combat"].map(|key| (format!("{NAMESPACE}.{key}"), json!({})));
    let outcome = mechanic.execute(&MechanicContext {
        campaign_id: "campaign".into(),
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: JsonMap::from_iter(state),
        parameters: json!({"goods": goods}).as_object().unwrap().clone(),
        participants: JsonMap::new(),
        choice_resolution: None,
    });
    let outcome = outcome.expect("the goods are stored");
    let saved = outcome.mutations.iter().find(|change| change.key == "state").expect("a saved count");
    json!(saved.value)
}

#[test]
fn only_a_package_that_asks_keeps_a_filled_in_value_whole() {
    assert!(SUPPORTED_ENGINE_FEATURES.contains(&ENGINE_FEATURE_WHOLE_FILLED_NAMES));
    let asks = ["runtime_require.v1", ENGINE_FEATURE_WHOLE_FILLED_NAMES];
    assert_eq!(stored(&asks, "St. Elm's candle"), json!({"hold": {"St. Elm's candle": 7}}));
    assert_eq!(stored(&asks, "stores.rope"), json!({"hold": {"stores.rope": 7}}));
    for without in [&[][..], &["runtime_require.v1"]] {
        assert_eq!(stored(without, "stores.rope"), json!({"hold": {"stores": {"rope": 7}}}));
        assert_eq!(stored(without, "rope"), json!({"hold": {"rope": 7}}));
    }
}
