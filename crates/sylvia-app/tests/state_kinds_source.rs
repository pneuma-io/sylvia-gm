//! A Builder Ruleset's `state_kinds` section and a parameter's `kind` reach the compiled runtime,
//! where the Ruleset check reads them; an empty kind name is refused with the source's shape.

use serde_json::json;
use sylvia_app::package_runtime::PACKAGE_RUNTIME_PATH;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;

const VECTORS: &str = include_str!("vectors/package_library_vectors.json");

/// The package library vectors' small Ruleset, made installable, its entity list parameter given
/// a kind and the kind declared.
fn source(kind: &str) -> Json {
    let vectors = json::loads(VECTORS).unwrap();
    let mut source = vectors["small"].clone();
    for edit in vectors["installable"].as_array().unwrap() {
        let path: Vec<String> = edit[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| match part {
                Json::String(key) => key.clone(),
                index => index.to_string(),
            })
            .collect();
        *source.pointer_mut(&format!("/{}", path.join("/"))).unwrap() = edit[2].clone();
    }
    source["mechanic_families"]["pick"]["parameters"][2]["kind"] = json!(kind);
    source["state_kinds"] =
        json!({"token": {"type": "object", "properties": {"shine": {"type": "integer"}}}});
    source
}

#[test]
fn state_kinds_and_a_parameter_kind_reach_the_runtime() {
    let compiled = compile_ruleset_source(json::dumps(&source("token"), Dump::DEFAULT).as_bytes()).unwrap();
    let (_, bytes) =
        compiled.draft.payloads.iter().find(|(path, _)| path == PACKAGE_RUNTIME_PATH).expect("a runtime");
    let runtime = sylvia_base::yaml::safe_load(&String::from_utf8_lossy(bytes)).unwrap().to_json().unwrap();
    assert_eq!(runtime["state_kinds"]["token"]["properties"]["shine"]["type"], "integer");
    let kinds: Vec<&Json> = runtime["tools"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|tool| tool["parameters"].as_array().into_iter().flatten())
        .filter_map(|parameter| parameter.get("kind"))
        .collect();
    assert_eq!(kinds, [&json!("token")]);
}

#[test]
fn an_empty_kind_name_is_refused() {
    assert!(compile_ruleset_source(json::dumps(&source(""), Dump::DEFAULT).as_bytes()).is_err());
}
