//! Compare sylvia-provider's base types, errors and retry timing with the frozen Python source.
//!
//! Regenerate with `tests/vectors/generate_base_vectors.py` (needs the snapshot's Python).

use serde_json::Value;
use sylvia_base::text::casefold;
use sylvia_provider::error::{is_context_rejection, ErrorKind, ProviderError};
use sylvia_provider::reply::{provider_error_reply, CONNECTION_MESSAGE, LOCAL_CONNECTION_MESSAGE};
use sylvia_provider::retry::{build_delay_with, retry_after_seconds_at};
use sylvia_provider::tool_delta::parse_tool_call_delta;
use sylvia_provider::types::{CacheUsage, ModelInfo, RetryConfig};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/base_vectors.json")).expect("vector file is valid JSON")
}

fn kind(name: &str) -> ErrorKind {
    ErrorKind::ALL
        .into_iter()
        .find(|kind| kind.class_name() == name)
        .unwrap_or_else(|| panic!("Python has an error class Rust does not: {name}"))
}

fn optional_float(value: &Value) -> Option<f64> {
    match value {
        Value::Null => None,
        Value::String(text) if text == "nan" => Some(f64::NAN),
        Value::String(text) if text == "inf" => Some(f64::INFINITY),
        Value::String(text) if text == "-inf" => Some(f64::NEG_INFINITY),
        other => Some(other.as_f64().expect("float")),
    }
}

#[test]
fn error_classes_match_python() {
    let vectors = vectors();
    let hierarchy = vectors["errors"]["hierarchy"].as_array().unwrap();
    assert_eq!(hierarchy.len(), ErrorKind::ALL.len(), "same set of classes");
    for row in hierarchy {
        let kind = kind(row["class"].as_str().unwrap());
        assert_eq!(kind.category().as_str(), row["category"], "{kind:?} category");
        let bases: Vec<&str> = row["bases"].as_array().unwrap().iter().map(|b| b.as_str().unwrap()).collect();
        for other in ErrorKind::ALL {
            let expected = other == kind || bases.contains(&other.class_name());
            assert_eq!(kind.is_a(other), expected, "issubclass({kind:?}, {other:?})");
        }
    }
    assert_eq!(
        ProviderError::token_limit_rejection().message,
        vectors["errors"]["token_limit_rejection"].as_str().unwrap()
    );
}

#[test]
fn owner_replies_match_python() {
    let vectors = vectors();
    let replies = vectors["errors"]["replies"].as_array().unwrap();
    assert!(replies.len() > 150);
    for case in replies {
        let kind = kind(case["class"].as_str().unwrap());
        let message = case["message"].as_str().unwrap();
        let mut error = if kind == ErrorKind::ContinuationRequired {
            ProviderError::continuation_required(message, "secret-token", serde_json::json!([{"type": "x"}]))
        } else {
            ProviderError::new(kind, message)
        };
        if let Some(delay) = case.get("retry_after") {
            error.retry_after = optional_float(delay);
        }
        if let Some(accepted) = case["accepted_message_id"].as_str() {
            error = error.with_accepted_message_id(accepted);
        }
        let submitted = if case["method"] == "submit_session_input" {
            case["submitted_message_id"].as_str()
        } else {
            None
        };
        let reply = provider_error_reply(&error, submitted);
        let expected = &case["reply"]["error"];
        assert_eq!(reply.code, expected["code"], "{case}");
        let python = expected["message"].as_str().unwrap();
        if error.is(ErrorKind::Connection) {
            // Differences row 59 (#261): Python's sentence only for a local model server; a
            // hosted provider gets the sentence without the local-server advice.
            assert!(python.contains(LOCAL_CONNECTION_MESSAGE), "{case}");
            let local = provider_error_reply(&error.clone().at_local_server(), submitted);
            assert_eq!(local.message, python, "{case}");
            assert_eq!(reply.message, python.replace(LOCAL_CONNECTION_MESSAGE, CONNECTION_MESSAGE), "{case}");
        } else if error.retry_after.is_some_and(|delay| delay < 1e-4) && reply.message != python {
            // Differences row T7 (#629): a delay below 0.0001 s is written out (`0.00001`), where
            // Python's `:g` wrote `1e-05`.
            let (sentence, _) = python.split_once(" Retry delay: ").expect("Python's text has the delay");
            let (ours, delay) = reply.message.split_once(" Retry delay: ").expect("the delay is shown");
            assert_eq!(ours, sentence, "{case}");
            let shown: f64 = delay.trim_end_matches(" seconds.").parse().unwrap();
            let delay = error.retry_after.unwrap();
            assert!((shown - delay).abs() <= delay * 5e-6, "{case}: {shown}"); // six significant digits
        } else {
            assert_eq!(reply.message, python, "{case}");
        }
        assert_eq!(expected["diagnostics"], serde_json::json!([]));
    }
}

#[test]
fn context_rejection_matches_python() {
    for pair in vectors()["context_rejection"].as_array().unwrap() {
        let text = pair[0].as_str().unwrap();
        assert_eq!(
            is_context_rejection(text),
            pair[1].as_bool().unwrap(),
            "{text:?} folds to {:?}",
            casefold(text)
        );
    }
}

#[test]
fn tool_deltas_match_python() {
    for case in vectors()["tool_deltas"].as_array().unwrap() {
        let parsed = parse_tool_call_delta(&case["delta"]);
        let expected = &case["parsed"];
        // Python returns `True` itself as the index; it indexes as 1.
        let index = sylvia_provider::tool_delta::python_int(&expected[0]).unwrap();
        assert_eq!(parsed.index as i128, index, "{case}");
        assert_eq!(parsed.call_id, expected[1].as_str().unwrap(), "{case}");
        assert_eq!(parsed.name, expected[2].as_str().unwrap(), "{case}");
        assert_eq!(parsed.arguments, expected[3].as_str().unwrap(), "{case}");
    }
}

/// `Retry-After` values whose reading departs from 0.4.1's (ledger row 94): Sylvia reads RFC 9110's
/// forms only (seconds, or an IMF, RFC 850 or asctime date in GMT), not Python's other float
/// spellings and email date forms.
const RETRY_AFTER_DEPARTURES: [(&str, Option<f64>); 24] = [
    ("Sat Nov 21 13:00:00 2026", Some(1784.75)),
    ("1_000", None),
    ("Sat, 21 Nov 2026 12:31:00 +0000", None),
    ("Sat, 21 Nov 2026 13:00 EST", None),
    ("Sat, 21 Nov 2026 13:00:00 PDT", None),
    ("Sat,21 Nov 2026 13:00:00 GMT", None),
    ("21 November 2026 13:00:00 UT", None),
    ("Nov 21 2026 13:00:00 GMT", None),
    ("Sat, 21 Nov 26 13.00 GMT", None),
    ("Sat, 21 Nov 2026 13.00.30 GMT", None),
    ("Sat, 21 Nov 68 13:00:00 GMT", None),
    ("Mon, 29 Feb 2028 13:00:00 GMT", None),
    ("21 Nov 2026 13:00:00-0130", None),
    ("21 Nov 2026 13:00:00 GMT extra", None),
    ("Sat, 21 Nov 2026 1_3:00:00 GMT", None),
    ("Sat, 21 Nov 2026 +13:00:00 GMT", None),
    ("Sat 21 Nov 2026 13:00:00 GMT", None),
    ("21 Nov 2026 13:00:00 z", None),
    ("٥", None),
    ("١٠", None),
    ("１２", None),
    ("०.१", None),
    ("Sat, ٢١ Nov 2026 13:00:00 GMT", None),
    ("21 Nov 2026 1٣:00:00 GMT", None),
];

#[test]
fn retry_after_matches_python() {
    let vectors = vectors();
    let now = vectors["now_micros"].as_i64().unwrap();
    let mut differing = Vec::new();
    for pair in vectors["retry_after"].as_array().unwrap() {
        let value = pair[0].as_str();
        let actual = retry_after_seconds_at(value, now);
        let expected = match RETRY_AFTER_DEPARTURES.iter().find(|(departing, _)| Some(*departing) == value) {
            Some((_, ours)) => *ours,
            None => optional_float(&pair[1]),
        };
        if actual != expected {
            differing.push(format!("{value:?}: {actual:?}, not {expected:?}"));
        }
    }
    assert!(differing.is_empty(), "{differing:#?}");
}

/// One of the policies Python's vectors were recorded with (its default and its per-provider
/// ones). Sylvia now has one policy; these still check the backoff arithmetic.
fn config(name: &str) -> RetryConfig {
    let configs = &vectors()["retry_configs"];
    let fields = if name == "default" {
        configs["default"].clone()
    } else {
        let providers = configs["providers"].as_array().unwrap();
        providers.iter().find(|pair| pair[0] == name).unwrap_or_else(|| panic!("no policy {name}"))[1].clone()
    };
    RetryConfig {
        max_retries: fields["max_retries"].as_u64().unwrap() as u32,
        base_delay: fields["base_delay"].as_f64().unwrap(),
        max_delay: fields["max_delay"].as_f64().unwrap(),
        backoff_multiplier: fields["backoff_multiplier"].as_f64().unwrap(),
        retryable_statuses: fields["retryable_statuses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_u64().unwrap() as u16)
            .collect(),
    }
}

#[test]
fn retry_delays_match_python() {
    let vectors = vectors();
    for case in vectors["delays"].as_array().unwrap() {
        let config = config(case["config"].as_str().unwrap());
        let delay = build_delay_with(
            case["attempt"].as_u64().unwrap() as u32,
            &config,
            optional_float(&case["retry_after"]),
            case["unit"].as_f64().unwrap(),
        );
        assert_eq!(delay, case["delay"].as_f64().unwrap(), "{case}");
    }
}

#[test]
fn model_info_matches_python() {
    for case in vectors()["model_info"].as_array().unwrap() {
        let fields = &case["fields"];
        let mut info = ModelInfo::new(fields["id"].as_str().unwrap(), "N", "P", "k", "byok");
        if let Some(wire) = fields["provider_model_id"].as_str() {
            info.provider_model_id = wire.into();
        }
        info.context_window = fields["context_window"].as_i64();
        info.declared_context_window = fields["declared_context_window"].as_i64();
        if let Some(source) = fields["context_window_source"].as_str() {
            info.context_window_source = source.into();
        }
        let info = info.post_init();
        assert_eq!(info.wire_model_id(), case["wire_model_id"].as_str().unwrap(), "{case}");
        assert_eq!(info.context_window_source, case["context_window_source"].as_str().unwrap(), "{case}");
        assert_eq!(info.max_output_tokens, case["max_output_tokens"].as_i64());
        assert_eq!(info.builder_output_tokens, case["builder_output_tokens"].as_i64().unwrap());
    }
}

#[test]
fn cache_usage_matches_python() {
    for case in vectors()["cache_usage"].as_array().unwrap() {
        let usage = CacheUsage {
            cache_read_tokens: case["read"].as_i64(),
            total_prompt_tokens: case["total"].as_i64().unwrap(),
            ..CacheUsage::default()
        };
        assert_eq!(usage.hit_ratio(), case["hit_ratio"].as_f64(), "{case}");
        assert_eq!(usage.savings_pct(), case["savings_pct"].as_f64(), "{case}");
    }
}

#[tokio::test]
async fn retry_with_backoff_matches_python() {
    use std::cell::RefCell;
    use sylvia_provider::retry::retry_with_backoff_sleeping;
    let vectors = vectors();
    let cases = vectors["backoff"].as_array().unwrap();
    assert!(cases.len() >= 60);
    for case in cases {
        let config = config(case["config"].as_str().unwrap());
        let scenario: Vec<Option<&str>> =
            case["scenario"].as_array().unwrap().iter().map(Value::as_str).collect();
        let calls = RefCell::new(0usize);
        let sleeps = RefCell::new(Vec::new());
        let outcome = retry_with_backoff_sleeping(
            &config,
            || {
                let position = *calls.borrow();
                *calls.borrow_mut() += 1;
                let step = scenario[position.min(scenario.len() - 1)];
                async move {
                    match step {
                        None => Ok("ok"),
                        Some(name) => {
                            let kind = kind(name);
                            let mut error = ProviderError::new(kind, name);
                            if kind.has_retry_after() {
                                error.retry_after = Some(0.25 * (position + 1) as f64);
                            }
                            Err(error)
                        }
                    }
                }
            },
            |delay| {
                sleeps.borrow_mut().push(delay);
                async {}
            },
        )
        .await;
        let outcome = match outcome {
            Ok(text) => text.to_owned(),
            Err(error) => format!("{}: {}", error.kind.class_name(), error.message),
        };
        assert_eq!(outcome, case["outcome"].as_str().unwrap(), "{case}");
        assert_eq!(*calls.borrow() as u64, case["calls"].as_u64().unwrap(), "{case}");
        let sleeps = sleeps.borrow();
        assert_eq!(sleeps.len() as u64, case["sleeps"].as_u64().unwrap(), "{case}");
        let server: Vec<f64> =
            sleeps.iter().copied().filter(|delay| (1..10).any(|n| *delay == 0.25 * f64::from(n))).collect();
        let expected: Vec<f64> =
            case["server_sleeps"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert_eq!(server, expected, "{case}");
    }
}

#[tokio::test]
async fn fake_provider_follows_python() {
    use futures_util::StreamExt;
    use sylvia_provider::{FakeProvider, Provider, ProviderRequest, ProviderResponse, ProviderStreamChunk};
    let fake = FakeProvider::new(
        vec![ProviderResponse { content: Some("You strike the goblin!".into()), ..Default::default() }],
        Vec::new(),
    );
    let chunks: Vec<_> = fake.generate_stream(ProviderRequest::new(Vec::new())).collect().await;
    let chunks: Vec<ProviderStreamChunk> = chunks.into_iter().map(Result::unwrap).collect();
    assert_eq!(
        chunks,
        vec![ProviderStreamChunk::content("You strike the goblin!"), ProviderStreamChunk::finish("stop")]
    );
    let response = fake.generate(ProviderRequest::new(Vec::new())).await.unwrap();
    assert_eq!(response.content.as_deref(), Some("I don't know what to do next."));
    assert_eq!(fake.calls().len(), 2);
    // A stream that is never polled records nothing, like an un-iterated Python generator.
    drop(fake.generate_stream(ProviderRequest::new(Vec::new())));
    assert_eq!(fake.calls().len(), 2);
}

#[test]
fn internal_error_reply_matches_python() {
    let vectors = vectors();
    let expected = &vectors["errors"]["internal_reply"]["error"];
    let reply =
        provider_error_reply(&ProviderError::new(ErrorKind::Internal, "unexpected keyword"), Some("m-1"));
    assert_eq!(reply.code, expected["code"].as_str().unwrap());
    assert_eq!(reply.message, expected["message"].as_str().unwrap());
    assert!(expected.get("diagnostics").is_none(), "Python's internal reply has no diagnostics member");
    assert!(!ErrorKind::Internal.is_a(ErrorKind::Provider));
}
