//! Python test audit (lane 4): `subscription_model_facts` against Python's over the catalogues of
//! `test_chatgpt_model_defaults.py` (`vectors/generate_audit_chatgpt_facts_vectors.py`): the
//! runtime's own catalogue shape, and a stale catalogue or invalid figures that must not give a
//! context window. Compared as lane 5's `chatgpt_vectors.rs` compares its facts cases.

use std::collections::BTreeSet;
use sylvia_base::pyjson::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::chatgpt_account::subscription_model_facts;
use sylvia_provider::codex_rpc::python_resolve;
use sylvia_provider::pydatetime;

#[test]
fn subscription_catalogue_facts_match_python() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/audit_chatgpt_facts_vectors.json")).unwrap();
    let now = pydatetime::fromisoformat(vectors["now"].as_str().unwrap()).unwrap().utc_micros().unwrap();
    let root = std::env::temp_dir().join(format!("sylvia-audit-chatgpt-facts-{}", std::process::id()));
    for case in vectors["facts"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let home = root.join(name);
        std::fs::create_dir_all(&home).unwrap();
        let home = python_resolve(&home);
        std::fs::write(home.join("models_cache.json"), case["content"].as_str().unwrap()).unwrap();
        let ids: BTreeSet<String> =
            case["ids"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect();
        let found = subscription_model_facts(&home, &ids, now);
        let ours: JsonMap = found.into_iter().map(|(key, value)| (key, Json::Object(value))).collect();
        assert_eq!(
            pyjson::dumps(&Json::Object(ours), Dump::DEFAULT),
            pyjson::dumps(&case["facts"], Dump::DEFAULT),
            "facts {name}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
