//! "Test model" when the service never lets the model answer: the report says what happened, its
//! checks agree with it, and it says nothing of the model.

use serde_json::{json, Value as J};
use std::path::Path;
use std::sync::Arc;
use sylvia_provider::config::discovery::ClientFor;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::Seal;
use sylvia_provider::config::provider_settings::ConfigSources;
use sylvia_provider::config::validation::{validate_provider_model, Validate};
use sylvia_provider::config::{reply_json, ConfigFailure, Data};
use sylvia_provider::http::{HttpTransport, Piece, ScriptedReply, ScriptedTransport, TransportError};

struct NoSeal;

impl Seal for NoSeal {
    fn seal(&self, value: &[u8], _decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        Ok(value.to_vec())
    }
}

fn answers(status: u16, body: &str) -> ScriptedReply {
    ScriptedReply::Respond {
        status,
        headers: Vec::new(),
        pieces: vec![Piece::Bytes(body.as_bytes().to_vec())],
    }
}

fn models() -> ScriptedReply {
    answers(200, r#"{"data": [{"id": "a-model"}]}"#)
}

/// The report of a test of `transport`, with or without a key, on a service that gives `replies`.
async fn tested(transport: &str, key: Option<&str>, replies: Vec<ScriptedReply>) -> J {
    let env = Environment::default();
    let default_config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml");
    let sources = ConfigSources { default_config: &default_config, seal: &NoSeal, env: &env };
    let request = Validate {
        preset_id: Data::Str("custom".into()),
        base_url: Data::Str("https://service.example.test/v1".into()),
        credential: key.map_or(Data::None, |key| Data::Str(key.into())),
        model_id: Data::Str("a-model".into()),
        transport: Data::Str(transport.into()),
        ..Validate::default()
    };
    let scripted = ScriptedTransport::new(replies);
    let client_for: Arc<ClientFor> =
        Arc::new(move |_| Ok(Arc::new(scripted.clone()) as Arc<dyn HttpTransport>));
    let missing = Path::new("no-settings-file.yaml");
    let report = validate_provider_model(sources, missing, &request, client_for.as_ref()).await.unwrap();
    reply_json(&report).unwrap()
}

/// The checks as the page lists them.
fn checks(report: &J) -> [&str; 6] {
    ["reachability", "authentication", "model_discovery", "transport", "streaming", "tool_calling"]
        .map(|key| report[key].as_str().unwrap())
}

const TRANSPORTS: [&str; 4] =
    ["chat_completions", "responses", "anthropic_messages", "gemini_generate_content"];

const LIMIT: &str = "The service says its usage limit is reached. This model wasn’t tested. Try again \
    later, or check your allowance with the service.";
const ERROR: &str = "The service answered with an error of its own. This model wasn’t tested. Try again \
    later. If you run the server yourself, check it.";
const KEY: &str = "The service refused this connection’s key. This model wasn’t tested. Enter a new key, \
    then test again.";

#[tokio::test]
async fn a_service_that_refuses_the_test_says_nothing_of_the_model() {
    for transport in TRANSPORTS {
        for (status, title, says, key, format) in [
            (429, "Usage limit reached", LIMIT, "passed", "unverified"),
            (500, "The service had an error", ERROR, "passed", "unverified"),
            (503, "The service had an error", ERROR, "passed", "unverified"),
            (529, "The service had an error", ERROR, "passed", "unverified"),
            (401, "Key refused", KEY, "failed", "unverified"),
        ] {
            let report = tested(transport, Some("a-key"), vec![models(), answers(status, "{}")]).await;
            let label = format!("{transport} {status}: {report}");
            assert_eq!(report["untested"], json!({"title": title, "says": says}), "{label}");
            assert_eq!(report["agent_ready"], false, "{label}");
            assert_eq!(
                checks(&report),
                ["passed", key, "passed", format, "unverified", "unverified"],
                "{label}"
            );
        }
    }
}

/// A request the service refuses while the key is good is told by the kind of reason it gave, and no check
/// blames the key.
#[tokio::test]
async fn a_refused_test_is_not_told_as_a_refused_key() {
    for (body, because) in [
        (
            r#"{"error": {"type": "permission_error"}}"#,
            "this connection’s sign-in or key isn’t allowed to use",
        ),
        (r#"{"error": {"metadata": {"limit_source": "key"}}}"#, "its spending limit is reached"),
        (r#"{"error": {"message": "words the service wrote"}}"#, "it gave no reason that Sylvia knows"),
    ] {
        for transport in TRANSPORTS {
            let report = tested(transport, Some("a-key"), vec![models(), answers(403, body)]).await;
            let says = report["untested"]["says"].as_str().unwrap();
            assert_eq!(report["untested"]["title"], "Test refused", "{transport}: {report}");
            assert!(says.contains(because) && !says.contains("wrote"), "{transport}: {says}");
            assert_eq!(checks(&report)[1..4], ["passed", "passed", "unverified"], "{transport}: {report}");
        }
    }
}

/// A short pause for money is a limit to wait for, not credits that are used up.
#[tokio::test]
async fn a_pause_for_money_is_told_as_a_limit() {
    let body = r#"{"error": {"code": 402, "metadata": {"limit_source": "openrouter_in_flight_budget"}}}"#;
    let report = tested("chat_completions", Some("a-key"), vec![models(), answers(402, body)]).await;
    assert_eq!(report["untested"]["says"], LIMIT);
}

/// A key that may not list the models is still tested with the model.
#[tokio::test]
async fn a_refused_list_of_models_does_not_end_the_test() {
    let words = answers(200, "data: {\"choices\": [{\"delta\": {\"content\": \"Hello\"}}]}\n\n");
    let report = tested("chat_completions", Some("a-key"), vec![answers(403, "{}"), words]).await;
    assert_eq!(report.get("untested"), None, "{report}");
    assert_eq!(checks(&report)[..5], ["passed", "passed", "unverified", "passed", "passed"]);
}

/// The list of models can already get the answer that ends the test.
#[tokio::test]
async fn an_error_from_the_list_of_models_is_the_services_own() {
    let report = tested("chat_completions", Some("a-key"), vec![answers(500, "{}")]).await;
    assert_eq!(report["untested"]["says"], ERROR);
    assert_eq!(checks(&report)[..2], ["passed", "unverified"], "the server answered, so it was found");
    let report = tested("chat_completions", Some("a-key"), vec![answers(401, "{}")]).await;
    assert_eq!(report["untested"]["says"], KEY);
}

#[tokio::test]
async fn a_service_that_wants_a_key_is_not_told_to_have_refused_one() {
    let report = tested("chat_completions", None, vec![answers(401, "{}")]).await;
    assert_eq!(report["untested"]["title"], "Key needed");
    assert_eq!(checks(&report)[..2], ["passed", "needed"]);
}

/// A refusal of the request itself, and a model or address the service doesn't have.
#[tokio::test]
async fn a_refused_request_is_told_as_one() {
    for (status, title) in [(400, "Test refused"), (422, "Test refused"), (404, "Model not found")] {
        let report = tested("chat_completions", None, vec![models(), answers(status, "{}")]).await;
        assert_eq!(report["untested"]["title"], title, "{status}");
        assert_eq!(report["transport"], "failed", "{status}");
    }
}

/// The same refusals inside an answer that began well, and an answer that breaks off.
#[tokio::test]
async fn an_answer_that_turns_into_an_error_is_no_verdict_on_the_model() {
    let begun = |body: &str| answers(200, &format!("data: {body}\n\n"));
    for (reply, title) in [
        (begun(r#"{"error": {"code": 429, "message": "slow down"}}"#), "Usage limit reached"),
        (begun(r#"{"error": {"code": 502, "message": "bad gateway"}}"#), "The service had an error"),
        (begun(r#"{"error": {"code": "odd", "message": "?"}}"#), "Test not finished"),
        (begun(r#"{"type": "response.failed"}"#), "Test not finished"),
        (ScriptedReply::Fail(TransportError::Connection("reset".into())), "Test not finished"),
    ] {
        let report = tested("chat_completions", Some("a-key"), vec![models(), reply]).await;
        assert_eq!(report["untested"]["title"], title, "{report}");
    }
}

/// A model that did answer, without the tool call asked for, still gets the verdict on itself.
#[tokio::test]
async fn a_model_that_answered_is_judged() {
    let words = answers(200, "data: {\"choices\": [{\"delta\": {\"content\": \"Hello\"}}]}\n\n");
    let report = tested("chat_completions", Some("a-key"), vec![models(), words]).await;
    assert_eq!(report.get("untested"), None);
    assert_eq!(checks(&report)[3..], ["passed", "passed", "failed"]);
}
