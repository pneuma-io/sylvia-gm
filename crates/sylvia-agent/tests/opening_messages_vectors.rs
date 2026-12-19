//! Compare the GM opening request (`_messages`) with two real Python openings.
//!
//! Regenerate with `tests/vectors/generate_opening_messages_vectors.py`. Each vector holds the
//! adapter's inputs, the provider input, every owner read the Python assembly made (arguments
//! and full result, in order) and the messages it returned with their ledger tags, once on the
//! route's own (legacy) mode and once with the ledger mode forced. Departure D43: GM play is
//! always on the ledger, so only the ledger opening is compared. The fake reads below answer
//! from those results and check that Rust makes the same reads with the same arguments, in the
//! same order; the messages must then be Python's, byte for byte, with Python's tags. Domain
//! records are built from the recorded values by the shared `tests/common` helpers.

mod common;

use common::{model, opt, session_context, session_record, text, Recorded};
use futures_util::FutureExt;
use serde_json::Value as J;
use std::sync::Arc;
use sylvia_agent::campaign_memory::KnowledgeReference;
use sylvia_agent::owner_port::OpeningReads;
use sylvia_agent::provider_session::context::{ProviderSessionAdapter, SessionProviderInput};
use sylvia_agent::session_loop::ProviderControl;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_provider::config::env::Environment;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/opening_messages_vectors.json"))
        .expect("vector file is valid JSON")
}

/// The stand-in provider: only its model is read by the assembly.
struct ModelOnly(ModelInfo);

impl Provider for ModelOnly {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.0)
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("the assembly sends nothing")
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!("the assembly sends nothing")
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// The openings have no facts, so the ranking only ever sees an empty reference list.
fn no_facts(_query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    assert!(references.is_empty(), "the recorded openings have no campaign facts");
    Ok(Vec::new())
}

/// Assemble one case's request in one mode and compare the reads, the messages and the tags.
fn check(case: &J, recorded: &J, environment: &Environment) {
    let name = format!("{} (ledger)", case["name"].as_str().unwrap());
    let (actual, tags) = assemble(case, recorded, environment, &name);
    for (what, ours, theirs) in
        [("message", &actual, &recorded["messages"]), ("tags of message", &tags, &recorded["tags"])]
    {
        if text(ours) == text(theirs) {
            continue;
        }
        let rows = |value: &J| value.as_array().unwrap().iter().map(text).collect::<Vec<_>>();
        let (ours, theirs) = (rows(ours), rows(theirs));
        for index in 0..ours.len().max(theirs.len()) {
            let (a, b) = (ours.get(index), theirs.get(index));
            if a != b {
                panic!(
                    "{name}: {what} {index} differs
  expected {}
  got      {}",
                    b.map_or("<none>", |text| &text[..text.len().min(1500)]),
                    a.map_or("<none>", |text| &text[..text.len().min(1500)])
                );
            }
        }
    }
}

/// One case's request messages and their tags, with the reads checked against the recording.
fn assemble(case: &J, recorded: &J, environment: &Environment, name: &str) -> (J, J) {
    let reads = Arc::new(Recorded::from_reads(recorded["reads"].as_array().unwrap().clone()));
    let adapter_args = &case["adapter"];
    let adapter = ProviderSessionAdapter::new(
        Arc::clone(&reads) as Arc<dyn OpeningReads>,
        Arc::new(ModelOnly(model(&case["model"]))),
        adapter_args["owner_id"].as_str().unwrap(),
        opt(&adapter_args["gm_system_prompt"]),
        120.0,
        opt(&adapter_args["campaign_plan_text"]),
        adapter_args["campaign_plan"].as_object().cloned(),
        adapter_args["campaign_knowledge"].as_object().cloned(),
        environment,
    )
    .expect("the recorded adapter inputs are valid");
    let input = &case["input"];
    let mut provider_input = SessionProviderInput::new(
        session_record(&input["session"]),
        session_context(&input["history"]),
        Vec::new(),
        Arc::new(ProviderControl::new()),
    );
    provider_input.basis_message_id = opt(&input["basis_message_id"]);
    provider_input.recovery_kind = opt(&input["recovery_kind"]);
    assert_eq!(
        input["has_reference_reader"],
        J::Bool(false),
        "{name}: the openings have no reference reader"
    );
    // Every recorded read is ready, so the assembly completes on its first poll.
    let messages = adapter
        .messages(&provider_input, &no_facts)
        .now_or_never()
        .expect("the assembly needs no waiting")
        .expect("the assembly succeeds");
    let failures = reads.failures.lock().unwrap().clone();
    assert!(
        failures.is_empty(),
        "{name}: {}",
        failures.join(
            "
"
        )
    );
    assert!(reads.reads.lock().unwrap().is_empty(), "{name}: Rust made fewer reads than Python");
    let tags = J::Array(messages.iter().map(|message| J::Object(message.tags.clone())).collect());
    let actual = J::Array(messages.into_iter().map(|message| J::Object(message.message)).collect());
    (actual, tags)
}

#[test]
fn opening_messages_match_python() {
    common::use_041_gm_texts();
    let vectors = vectors();
    for case in vectors["cases"].as_array().unwrap() {
        check(case, &case["ledger"], &Environment::default());
    }
}

/// The level-up card's choices sent with the start reach the GM in the opening's application
/// event, and nowhere as player speech; every other message and tag is the recorded opening's.
#[test]
fn starting_level_choices_ride_the_opening_event_not_player_speech() {
    common::use_041_gm_texts();
    let vectors = vectors();
    let request = "Level-up choices for Wren, character level 2:\n- Class: Ranger 2";
    for case in vectors["cases"].as_array().unwrap() {
        let mut case = case.clone();
        let start = case["input"]["history"]["messages"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|message| message["content"]["kind"] == "campaign_start")
            .expect("each opening has its start event");
        let content = start["content"].as_object_mut().unwrap();
        content.insert("level_up_choice".into(), serde_json::json!({"character": "wren", "level": 2}));
        content.insert("starting_level_text".into(), J::String(request.into()));
        let recorded = &case["ledger"];
        let name = format!("{} with starting level choices", case["name"].as_str().unwrap());
        let (actual, tags) = assemble(&case, recorded, &Environment::default(), &name);
        assert_eq!(text(&tags), text(&recorded["tags"]), "{name}: tags");
        let (ours, theirs) = (actual.as_array().unwrap(), recorded["messages"].as_array().unwrap());
        assert_eq!(ours.len(), theirs.len(), "{name}: message count");
        let mut events = 0;
        for (index, (ours, theirs)) in ours.iter().zip(theirs).enumerate() {
            let said = ours["content"].as_str().unwrap_or_default();
            if ours["role"] == "user" {
                assert!(
                    !said.contains("Level-up choices"),
                    "{name}: message {index} gives the choices as speech"
                );
            }
            if ours == theirs {
                continue;
            }
            let prefix = "SYLVIA_GM_LIFECYCLE_EVENT (application-owned, not player speech):\n";
            let event = |message: &J| -> J {
                let body = message["content"].as_str().and_then(|text| text.strip_prefix(prefix));
                serde_json::from_str(body.unwrap_or_else(|| panic!("{name}: message {index} changed")))
                    .unwrap()
            };
            let (mut ours, theirs) = (event(ours), event(theirs));
            assert_eq!(
                ours.as_object_mut().unwrap().remove("player_starting_level_choices"),
                Some(J::String(request.into())),
                "{name}: the event carries the choices"
            );
            assert_eq!(
                ours.as_object_mut().unwrap().remove("player_starting_level_choices_note"),
                Some(J::String(
                    "The player chose these on the level-up card before the start. They answer that \
                     level-up's required choices: apply exactly these, and don't ask the player for \
                     them again."
                        .into()
                )),
                "{name}: the event says what the choices are to the GM"
            );
            assert_eq!(ours, theirs, "{name}: the event is otherwise the recorded one");
            events += 1;
        }
        assert_eq!(events, 1, "{name}: only the start event changes");
    }
}
