//! Python test audit (lane 4): `test_provider_cache.py`'s
//! `test_context_identity_tracks_owner_and_compatibility_without_private_labels`, ported. The
//! request context id follows its owner and the model's compatibility, carries no private label,
//! and is the same string Python computes (the expected ids were read from Python's
//! `inference_context_id` with the test's owner and model).

use serde_json::json;
use sylvia_agent::inference_identity::inference_context_id;
use sylvia_base::JsonMap;
use sylvia_provider::types::ModelInfo;

fn owner() -> JsonMap {
    json!({"kind": "participant", "campaign_id": "campaign", "session_id": "session",
           "package_sha256": "package-one", "actor_id": "a"})
    .as_object()
    .unwrap()
    .clone()
}

fn model() -> ModelInfo {
    ModelInfo::new("test/model", "Test", "OpenRouter", "openrouter", "byok")
}

#[test]
fn context_identity_tracks_owner_and_compatibility_without_private_labels() {
    let baseline = inference_context_id(&owner(), Some(&model()));
    assert_eq!(baseline, "sylvia-aced84c5dea70033e429950944a85df6554e97d2d7be5dd038bef17cb4c20b38");
    assert_eq!(baseline.len(), 71);
    assert!(!baseline.contains("campaign") && !baseline.contains("package"));
    for (key, value, python) in [
        ("kind", "gm", "4a83e9a1038c875d53c0b7957f2ef688635a57d425d8e2deee2e13a6907577cb"),
        ("campaign_id", "other", "2c1235ced6acc3bb7644f8ea92b4bb06178b7d1bed8028173cac3517717249a1"),
        ("session_id", "other", "e89e6cec1b5f1e36139f9de8c8d685f8c3b72433bfeac70c6b9045150c2950a6"),
        ("package_sha256", "package-two", "74424a381fa3c8a9a8da496ae8703ac62ca2f7c6354d4a8f43128bb5fbf2b86a"),
        ("actor_id", "b", "5a9eac820c7f7abe53ab731d246174377b6482a4ae9a17c3ab824c440f4db512"),
    ] {
        let mut variant = owner();
        variant.insert(key.into(), json!(value));
        assert_eq!(inference_context_id(&variant, Some(&model())), format!("sylvia-{python}"), "{key}");
    }
    let mut other_id = model();
    other_id.id = "test/other".into();
    assert_eq!(
        inference_context_id(&owner(), Some(&other_id)),
        "sylvia-89f10b95cc06ac94be90d3b3115e488f551a58e58949c2f611f3510f651dbb81"
    );
    let mut other_key = model();
    other_key.provider_key = "other".into();
    assert_eq!(
        inference_context_id(&owner(), Some(&other_key)),
        "sylvia-b22f27fd964ce76fbcbf41946499e314162ee683a5afbc032e7fe65cf64fed37"
    );
    assert_eq!(
        inference_context_id(&owner(), None),
        "sylvia-609a48d62ea4043497e562dc42d8dabb62643f6d219d2391a4585a26d9901ce7"
    );
}
