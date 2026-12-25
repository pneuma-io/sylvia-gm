//! What the fit check does with what a model reports it can do. A model that thinks gets
//! room to think in its reply allowance and may be asked once for twice that; a model that
//! reports it has no tool calls is refused a request that carries tools; a request is never
//! refused for its estimated size: it is sent and measured.

use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_base::JsonMap;
use sylvia_provider::catalog::{output_allowance, DEFAULT_OUTPUT_ALLOWANCE};
use sylvia_provider::context_fit::ContextFittingProvider;
use sylvia_provider::error::ErrorKind;
use sylvia_provider::hooks::HookManager;
use sylvia_provider::log::{set_warning_sink, HISTORY_REPAIRED};
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

struct Fake {
    model: ModelInfo,
    hooks: HookManager,
}

impl Provider for Fake {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async { Ok(ProviderResponse::default()) })
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        Box::pin(futures_util::stream::empty())
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn hooks(&self) -> Option<&HookManager> {
        Some(&self.hooks)
    }
}

fn model(mode: &str, window: i64) -> ModelInfo {
    let mut model = ModelInfo::new("ollama/qwen3:4b", "qwen3:4b", "Ollama", "ollama", mode);
    model.context_window = Some(window);
    model.runtime_context_window = Some(window);
    // As the resolver leaves a model whose output limit no one configured or documented.
    model.output_limit_defaulted = true;
    model.post_init()
}

fn thinking(mut model: ModelInfo) -> ModelInfo {
    model.supported_reasoning_efforts = Some(vec!["none".into(), "high".into()]);
    model
}

fn fitting(model: ModelInfo) -> ContextFittingProvider {
    ContextFittingProvider::new(std::sync::Arc::new(Fake { model, hooks: HookManager::new() }))
}

fn options(max_tokens: i64) -> JsonMap {
    json!({"max_tokens": max_tokens}).as_object().unwrap().clone()
}

fn small() -> Vec<J> {
    vec![json!({"role": "user", "content": "Hello"})]
}

#[test]
fn a_thinking_model_gets_room_to_think_and_one_doubled_retry() {
    let plain = model("ollama", 49_152);
    let thinker = thinking(model("ollama", 49_152));
    assert_eq!(output_allowance(&plain, false), Some(DEFAULT_OUTPUT_ALLOWANCE));
    assert_eq!(output_allowance(&thinker, false), Some(2 * DEFAULT_OUTPUT_ALLOWANCE));
    // A configured output limit is the model's own; no room is added to it.
    let mut configured = thinking(model("ollama", 49_152));
    configured.max_output_tokens = Some(4096);
    configured.output_limit_defaulted = false;
    assert_eq!(output_allowance(&configured, false), Some(4096));

    let doubled = 4 * DEFAULT_OUTPUT_ALLOWANCE;
    assert!(fitting(thinker).admit_request(&small(), None, &options(doubled)).is_ok());
    let refused = fitting(plain).admit_request(&small(), None, &options(doubled)).unwrap_err();
    assert!(refused.message.contains("exceeds the configured output token limit"), "{}", refused.message);
}

#[test]
fn a_model_without_tool_calls_is_refused_a_request_with_tools() {
    let mut no_tools = model("ollama", 49_152);
    no_tools.supports_tools = Some(false);
    let tools =
        vec![json!({"type": "function", "function": {"name": "roll", "parameters": {"type": "object"}}})];
    let refused =
        fitting(no_tools.clone()).admit_request(&small(), Some(&tools), &JsonMap::new()).unwrap_err();
    assert!(refused.is(ErrorKind::Provider) && !refused.is(ErrorKind::TokenLimit));
    assert!(refused.message.contains("does not support tool calls"), "{}", refused.message);
    // Without tools, the same model may still be asked.
    assert!(fitting(no_tools).admit_request(&small(), None, &JsonMap::new()).is_ok());
}

#[test]
fn a_request_over_its_estimate_is_sent_and_measured() {
    // No request is refused on its estimated size: it is sent, and the server says if it
    // is too large. The measurement is still recorded as evidence.
    let window = 2_000;
    let big = vec![json!({"role": "user", "content": "x".repeat(30_000)})];
    let measured = fitting(model("ollama", window)).admit_request(&big, None, &options(512)).unwrap();
    assert_eq!(measured.admission_decision, "estimate_over_window");
    assert!(measured.required_token_bound.unwrap() > window);
    // A request the planner's estimate fits is admitted, where one token per byte would not be.
    let fits = vec![json!({"role": "user", "content": "x".repeat(3_000)})];
    let measured = fitting(model("ollama", window)).admit_request(&fits, None, &options(512)).unwrap();
    assert_eq!(measured.admission_decision, "admitted");
}

/// A server that reports far fewer prompt tokens than its request could hold (the stand-in's
/// fixed 10, or a broken count) teaches at most eight bytes per token, so it cannot switch the
/// fit check off; a report that fills the window teaches that the request was at least that large.
#[tokio::test]
async fn implausible_usage_is_clamped_and_a_filled_window_tightens_the_estimate() {
    use sylvia_provider::hooks::{HookContext, ProviderHook};
    use sylvia_provider::token_estimate::{TokenEstimateHook, MAX_BYTES_PER_TOKEN};
    use sylvia_provider::types::TokenUsage;
    let model = model("ollama", 40_000);
    let request = json!({"messages": [{"role": "user", "content": "x".repeat(80_000)}]});
    let report = |prompt_tokens: i64| HookContext {
        provider_key: model.provider_key.clone(),
        model_id: model.id.clone(),
        request_json: request.as_object().cloned(),
        response: Some(ProviderResponse {
            usage: TokenUsage::from_ints(prompt_tokens, 1, prompt_tokens + 1, None),
            usage_reported: Some(true),
            ..ProviderResponse::default()
        }),
        ..HookContext::default()
    };
    let hook = TokenEstimateHook::new();
    hook.on_response(&report(10)).await.unwrap();
    // 80 KB at no more than 8 bytes per token, less a quarter: at least 12,500 tokens.
    let clamped = hook.estimate(&request, Some(&model));
    assert!(clamped >= (80_000.0 / (MAX_BYTES_PER_TOKEN / 1.25)) as i64, "{clamped}");
    // The same request reported as filling the 40,000-token window: Retry plans it larger
    // than the window, so compaction makes room.
    hook.record_filled_window(&request, 40_000, &model);
    assert!(hook.estimate(&request, Some(&model)) > 40_000);
}

/// A local server that cut a prompt to fit reports far fewer tokens than its text could hold:
/// Ollama 0.31.2 kept 4,098 tokens of an 80,569-byte request at an 8,192-token window. The
/// reply is not trusted; a hosted service's report of the same is only clamped.
#[tokio::test]
async fn a_local_server_that_cut_the_prompt_is_not_trusted() {
    use futures_util::StreamExt;
    use std::sync::Arc;
    use sylvia_provider::factory::{ClientBuilder, DefaultProviderFactory};
    use sylvia_provider::http::{HttpTransport, Piece, ScriptedReply, ScriptedTransport};
    use sylvia_provider::openai_compat::SdkEnvironment;
    use sylvia_provider::registry::ProviderFactory;
    use sylvia_provider::types::{ProviderConfig, RetryConfig, TimeoutConfig};

    fn event(value: &J) -> Piece {
        Piece::Bytes(format!("data: {value}\n\n").into_bytes())
    }
    async fn outcome(mode: &str, prompt_tokens: i64, bytes: usize) -> Result<(), String> {
        let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            pieces: vec![
                event(&json!({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "m",
                              "choices": [{"index": 0, "delta": {"content": "The gate opens."}, "finish_reason": "stop"}]})),
                event(
                    &json!({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [],
                              "usage": {"prompt_tokens": prompt_tokens, "completion_tokens": 4, "total_tokens": prompt_tokens + 4}}),
                ),
                Piece::Bytes(b"data: [DONE]\n\n".to_vec()),
            ],
        }]));
        let shared = Arc::clone(&transport);
        let client: Arc<ClientBuilder> =
            Arc::new(move |_: &TimeoutConfig| Ok(Arc::clone(&shared) as Arc<dyn HttpTransport>));
        let factory = DefaultProviderFactory::new(client, SdkEnvironment::default());
        let mut config = ProviderConfig::new("custom", "chat_completions", "http://127.0.0.1:11434/v1");
        let mut info = ModelInfo::new("custom/qwen3:4b", "qwen3:4b", "qwen3:4b", "custom", mode);
        info.transport = "chat_completions".into();
        info.context_window = Some(8_192);
        config.models = vec![info.post_init()];
        config.api_key = "synthetic".into();
        config.retry_config = Some(RetryConfig { max_retries: 0, ..RetryConfig::default() });
        let provider = factory.create(config).unwrap();
        let request = ProviderRequest {
            messages: vec![json!({"role": "user", "content": "w".repeat(bytes)})],
            tools: None,
            stream: true,
            timeout: 30.0,
            options: Default::default(),
        };
        let mut stream = provider.generate_stream(request);
        let mut result = Ok(());
        while let Some(item) = stream.next().await {
            if let Err(error) = item {
                assert!(error.is(ErrorKind::TokenLimit), "{error:?}");
                result = Err(error.message);
            }
        }
        drop(stream);
        provider.close().await;
        result
    }

    // Cut: 80 KB reported as 4,098 tokens, about 20 bytes per token.
    let cut = outcome("ollama", 4_098, 80_000).await.unwrap_err();
    assert!(cut.starts_with(sylvia_provider::reply::FILLED_CONTEXT), "{cut}");
    assert!(outcome("local", 4_098, 80_000).await.is_err());
    // Not cut: 20 KB reported as 4,500 tokens, as a real tokenizer counts.
    assert_eq!(outcome("ollama", 4_500, 20_000).await, Ok(()));
    // A hosted service refuses an oversized prompt rather than cutting it: its odd report is
    // clamped by the estimate, not treated as a cut.
    assert_eq!(outcome("byok", 4_098, 80_000).await, Ok(()));
    // A report as large as the window is a filled context on any route.
    assert!(outcome("byok", 8_192, 20_000).await.is_err());
}

/// A damaged history is put right in every request of its campaign, and is one line in the runtime log.
#[tokio::test]
async fn a_history_put_right_is_logged_once_for_each_campaign() {
    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    set_warning_sink(Arc::new(|code| LINES.lock().unwrap().push(code.to_owned())));
    let lost = json!({"role": "tool", "tool_call_id": "gone", "content": "rolled"});
    let turn = async |campaign: &str| {
        let provider = fitting(model("ollama", 49_152));
        provider.set_audit_context(json!({"campaign_id": campaign}).as_object().unwrap());
        let messages = vec![small().remove(0), lost.clone()];
        provider.generate(ProviderRequest::new(messages)).await.unwrap();
        LINES.lock().unwrap().iter().filter(|code| *code == HISTORY_REPAIRED).count()
    };
    assert_eq!([turn("one").await, turn("one").await, turn("two").await], [1, 1, 2]);
}
