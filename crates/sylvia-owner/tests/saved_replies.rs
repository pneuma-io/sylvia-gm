//! Building a request reads the database as often late in a long chat as early in it: once for the
//! saved replies its earlier exchanges refer to, however many there are, and once for the chat's
//! model context.
//!
//! The owner's own reads over a stored campaign. `read_meter` names every store call that opened a
//! connection; the count is process-wide, so this file holds one test.

use flate2::read::GzDecoder;
use serde_json::{json, Value as J};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_agent::session_loop::{ProviderControl, SessionProviderInput};
use sylvia_base::JsonMap;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_provider::config::env::Environment;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};
use sylvia_store::{read_meter, AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";

/// The saved replies of the whole chat; a request refers to the first few or to many of them.
const SAVED: usize = 60;

/// A provider that only carries a model.
struct ModelOnly(ModelInfo);

impl Provider for ModelOnly {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.0)
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!()
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!()
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn blocks(exchange: usize) -> J {
    json!([
        {"type": "thinking", "thinking": format!("Thought {exchange}."), "signature": "s"},
        {"type": "tool_use", "id": format!("call-{exchange}"), "name": "roll", "input": {}}
    ])
}

/// One earlier exchange as the request's messages hold it.
fn exchange(exchange: usize) -> Vec<JsonMap> {
    let call = json!({"id": format!("call-{exchange}"), "type": "function",
                      "function": {"name": "roll", "arguments": "{}"}});
    let messages = json!([
        {"role": "assistant", "content": null, "tool_calls": [call],
         "_native_reference": {"response_id": format!("response-{exchange}")}},
        {"role": "tool", "tool_call_id": format!("call-{exchange}"), "content": "{}"}
    ]);
    messages.as_array().unwrap().iter().map(|message| message.as_object().unwrap().clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_requests_earlier_exchanges_take_the_same_reads_however_many_there_are() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-owner").join("saved-replies");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let base = include_bytes!("../../sylvia-app/tests/vectors/sequence_owner/base.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(base.as_slice()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();

    let owner = scenario_owner(store.clone(), "owner");
    let chat = owner.session_context(GM).await.unwrap();
    let mut context_owner = owner.model_context_owner(CAMPAIGN).await.unwrap();
    if let Some(context_owner) = &mut context_owner {
        context_owner.insert("session_id".into(), GM.into());
    }
    let (provider_id, model_id) =
        (chat.session.fields().provider_id.clone(), chat.session.fields().model_id.clone());
    for number in 0..SAVED {
        let payload = json!({"context_owner": context_owner, "anthropic_content": blocks(number)});
        store
            .append_private_provider_record(&ProviderPrivateRecord {
                session_id: GM.into(),
                attempt_id: format!("attempt-{number}"),
                response_id: format!("response-{number}"),
                turn_id: "turn".into(),
                basis_message_id: "message".into(),
                source_order: 0,
                provider_id: provider_id.clone(),
                model_id: model_id.clone(),
                kind: "continuation".into(),
                payload: payload.to_string(),
            })
            .await
            .unwrap();
    }

    for transport in ["claude_code", "anthropic_messages"] {
        let mut model = ModelInfo::new("route/model", "Model", "Route", "route", "byok");
        model.transport = transport.into();
        model.provider_model_id = "model".into();
        let adapter = ProviderSessionAdapter::new(
            Arc::clone(&owner) as Arc<dyn sylvia_agent::owner_port::OpeningReads>,
            Arc::new(ModelOnly(model)),
            "owner",
            None,
            120.0,
            None,
            None,
            None,
            &Environment::default(),
        )
        .unwrap()
        .with_turn_owner(Arc::clone(&owner), Arc::new(|_, _| Ok(Vec::new())));
        let input = SessionProviderInput::new(
            chat.session.clone(),
            chat.clone(),
            Vec::new(),
            Arc::new(ProviderControl::new()),
        );
        let mut counted = Vec::new();
        for exchanges in [5, 50] {
            let messages = (0..exchanges).flat_map(exchange).collect();
            read_meter::start();
            let sent = adapter.attach_native_continuation(messages, &input, true).await.unwrap();
            let steps: u64 = read_meter::finish().values().sum();
            let reads = read_meter::reads();
            println!("{transport}, {exchanges} earlier exchanges: {steps} steps in {reads:?}");
            for (number, message) in sent.iter().step_by(2).enumerate() {
                assert_eq!(message.get("anthropic_content"), Some(&blocks(number)), "{transport} {number}");
            }
            counted.push(reads);
        }
        assert_eq!(counted[0], counted[1], "{transport}: more earlier exchanges take more reads");
    }

    drop(owner);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}
