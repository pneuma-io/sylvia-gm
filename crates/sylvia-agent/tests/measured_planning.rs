//! Compaction is planned from the server's measured usage, not only from the byte estimate.
//!
//! The working context records the size of each request it sends; when the server reports that
//! request's prompt tokens, the estimate learns how far off it was, and later plans scale by that
//! (with 5% headroom, as Codex compacts at 95% of the window on reported usage, and as OpenCode
//! plans on the last request's measured tokens). Before the first report the estimate stands.
//! Nothing is refused on an estimate: a server's overflow compacts and retries.

use futures_util::StreamExt;
use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_agent::working_context::{WorkingContextOptions, WorkingContextProvider};
use sylvia_base::JsonMap;
use sylvia_provider::error::ProviderError;
use sylvia_provider::hooks::{HookContext, HookManager, ProviderHook};
use sylvia_provider::token_estimate::token_estimator;
use sylvia_provider::types::{ModelInfo, ProviderResponse, ProviderStreamChunk, TokenUsage};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

/// A model server that answers each stream from a script and counts what it was sent.
struct Server {
    model: ModelInfo,
    hooks: HookManager,
    streams: Mutex<Vec<Result<String, ProviderError>>>,
    sent: Mutex<Vec<usize>>,
}

impl Provider for Server {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async {
            Ok(ProviderResponse {
                content: Some("A short note of what happened.".into()),
                ..ProviderResponse::default()
            })
        })
    }
    fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
        self.sent.lock().unwrap().push(request.messages.len());
        let next = self.streams.lock().unwrap().remove(0);
        Box::pin(futures_util::stream::once(async move {
            next.map(|content| ProviderStreamChunk { content, ..ProviderStreamChunk::default() })
        }))
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn hooks(&self) -> Option<&HookManager> {
        Some(&self.hooks)
    }
}

fn server(window: i64, streams: Vec<Result<String, ProviderError>>) -> Arc<Server> {
    let mut model = ModelInfo::new("local/m", "m", "Local", "local", "local");
    model.context_window = Some(window);
    model.max_output_tokens = Some(512);
    Arc::new(Server {
        model: model.post_init(),
        hooks: HookManager::new(),
        streams: Mutex::new(streams),
        sent: Mutex::default(),
    })
}

fn working(server: &Arc<Server>) -> WorkingContextProvider {
    let mut options = WorkingContextOptions::new(Arc::new(|_| Box::pin(async { Ok(()) })));
    options.pin_first_user = false;
    WorkingContextProvider::new(Arc::clone(server) as Arc<dyn Provider>, options)
}

/// A system message and `turns` exchanges of about `size` bytes each, then the player's message.
fn conversation(turns: usize, size: usize) -> Vec<JsonMap> {
    let mut messages = vec![json!({"role": "system", "content": "You are the Game Master."})];
    for turn in 0..turns {
        messages.push(json!({"role": "user", "content": format!("Turn {turn}. {}", "u".repeat(size))}));
        messages
            .push(json!({"role": "assistant", "content": format!("Answer {turn}. {}", "a".repeat(size))}));
    }
    messages.push(json!({"role": "user", "content": "What now?"}));
    messages.into_iter().map(|message| message.as_object().cloned().unwrap()).collect()
}

/// The server reports `tokens` prompt tokens for `messages`, sent as the planner last recorded.
async fn report(server: &Arc<Server>, messages: &[JsonMap], tokens: i64) {
    let sent: Vec<J> = messages.iter().cloned().map(J::Object).collect();
    let context = HookContext {
        provider_key: server.model.provider_key.clone(),
        model_id: server.model.id.clone(),
        request_json: json!({"model": "m", "messages": sent}).as_object().cloned(),
        response: Some(ProviderResponse {
            usage: TokenUsage::from_ints(tokens, 1, tokens + 1, None),
            usage_reported: Some(true),
            ..ProviderResponse::default()
        }),
        ..HookContext::default()
    };
    token_estimator(server.as_ref()).hook().on_response(&context).await.unwrap();
}

/// The planner's measure of a request: its messages and tools, canonical bytes.
fn size(messages: &[JsonMap]) -> usize {
    let planned = J::Array(vec![J::Array(messages.iter().cloned().map(J::Object).collect()), J::Null]);
    sylvia_base::json::dump_bytes(&planned, sylvia_base::json::Dump::CANONICAL).len()
}

#[tokio::test]
async fn compaction_is_planned_from_measured_usage() {
    let server = server(8_000, Vec::new());
    let context = working(&server);
    let messages = conversation(6, 1_800);
    let before = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    // By the byte estimate the history is past the point where compaction starts.
    assert!(before.history_tokens >= before.threshold, "{} < {}", before.history_tokens, before.threshold);
    // The server counts this request at six bytes a token, where the estimate counts three. The
    // estimate learns the ratio, the planner learns how far its estimate was from the count, and
    // plans come to the measured count with 5% headroom: this history does not need compacting.
    let tokens = (size(&messages) / 6) as i64;
    token_estimator(server.as_ref()).hook().record_planned(size(&messages), &server.model);
    report(&server, &messages, tokens).await;
    let after = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    assert!(after.history_tokens < after.threshold, "{} >= {}", after.history_tokens, after.threshold);
    let share = after.history_tokens as f64 / before.history_tokens as f64;
    // About half, and not below it: the headroom stays.
    assert!((0.5..0.56).contains(&share), "{share}");
}

#[tokio::test]
async fn before_the_first_report_the_estimate_plans() {
    let server = server(8_000, Vec::new());
    let context = working(&server);
    let messages = conversation(6, 1_800);
    // The fixed part is the instructions and the player's current message.
    let history: Vec<J> = messages[1..messages.len() - 1].iter().cloned().map(J::Object).collect();
    let terms = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    let estimated = token_estimator(server.as_ref()).estimate(&J::Array(history), Some(&server.model));
    assert_eq!(terms.history_tokens, estimated);
    // A report for a request no planner recorded (a summary, another caller) calibrates nothing;
    // only the ratio it teaches changes the estimate.
    report(&server, &messages, (size(&messages) / 3) as i64).await;
    let after = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    assert!(token_estimator(server.as_ref()).hook().calibration(Some(&server.model)).is_none());
    assert!(after.history_tokens > 0);
}

#[test]
fn a_runtime_count_calibrates_plans_but_not_the_shared_estimate() {
    let server = server(8_000, Vec::new());
    let context = working(&server);
    let messages = conversation(6, 1_800);
    let hook = token_estimator(server.as_ref());
    let before = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    let small = hook.estimate_size(400, Some(&server.model));
    // A runtime that adds its own instructions counts a small request at many more tokens
    // than its bytes suggest. With no planned request, that count changes nothing.
    hook.hook().record_runtime_prompt_tokens(20_000, &server.model);
    assert!(hook.hook().calibration(Some(&server.model)).is_none());
    assert_eq!(hook.estimate_size(400, Some(&server.model)), small);
    // The count of a planned request scales later plans toward it, within the calibration
    // range, while the shared estimate other callers use stays where it was.
    hook.hook().record_planned(size(&messages), &server.model);
    let estimated = hook.estimate_size(size(&messages), Some(&server.model));
    hook.hook().record_runtime_prompt_tokens(estimated * 3 / 4, &server.model);
    let measured = hook.hook().calibration(Some(&server.model)).expect("a planned request was counted");
    assert!((0.74..0.76).contains(&measured), "{measured}");
    assert_eq!(hook.estimate_size(400, Some(&server.model)), small);
    let after = context.budget_terms(&messages, None, &JsonMap::new()).unwrap();
    assert!(
        after.history_tokens < before.history_tokens,
        "{} >= {}",
        after.history_tokens,
        before.history_tokens
    );
}

#[tokio::test]
async fn a_server_overflow_compacts_and_retries() {
    let overflow = ProviderError::token_limit_rejection();
    let server = server(8_000, vec![Err(overflow), Ok("The gate opens.".into())]);
    let context = working(&server);
    let request = ProviderRequest {
        messages: conversation(6, 1_800).into_iter().map(J::Object).collect(),
        tools: None,
        stream: true,
        timeout: 60.0,
        options: JsonMap::new(),
    };
    let chunks: Vec<_> = context.generate_stream(request).collect().await;
    assert!(chunks.iter().all(Result::is_ok), "{chunks:?}");
    assert_eq!(chunks[0].as_ref().unwrap().content, "The gate opens.");
    let sent = server.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "sent once, refused, compacted and sent again");
    assert!(sent[1] < sent[0], "the retry is shorter: {sent:?}");
}

#[tokio::test]
async fn nothing_is_refused_on_an_estimate() {
    // Instructions alone estimate past the whole window: the request is sent all the same, and
    // the server decides.
    let server = server(1_200, vec![Ok("The gate opens.".into())]);
    let context = working(&server);
    let mut messages = conversation(1, 10);
    messages[0].insert("content".into(), "s".repeat(12_000).into());
    let request = ProviderRequest {
        messages: messages.into_iter().map(J::Object).collect(),
        tools: None,
        stream: true,
        timeout: 60.0,
        options: JsonMap::new(),
    };
    let chunks: Vec<_> = context.generate_stream(request).collect().await;
    assert!(chunks.iter().all(Result::is_ok), "{chunks:?}");
    assert_eq!(server.sent.lock().unwrap().len(), 1);
}
