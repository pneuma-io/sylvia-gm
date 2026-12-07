//! #229: what the fit check does with what a model reports it can do. A model that thinks gets
//! room to think in its reply allowance and may be asked once for twice that; a model that
//! reports it has no tool calls is refused a request that carries tools; a refusal for size
//! says what the request needs, what the model has and what to change.

use serde_json::{json, Value as J};
use sylvia_base::JsonMap;
use sylvia_provider::catalog::{output_allowance, DEFAULT_OUTPUT_ALLOWANCE};
use sylvia_provider::context_fit::ContextFittingProvider;
use sylvia_provider::error::ErrorKind;
use sylvia_provider::hooks::HookManager;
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

fn fitting(model: ModelInfo, gm: bool) -> ContextFittingProvider {
    ContextFittingProvider::new(std::sync::Arc::new(Fake { model, hooks: HookManager::new() }), gm)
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
    assert!(fitting(thinker, true).admit_request(&small(), None, &options(doubled)).is_ok());
    let refused = fitting(plain, true).admit_request(&small(), None, &options(doubled)).unwrap_err();
    assert!(refused.message.contains("exceeds the configured output token limit"), "{}", refused.message);
}

#[test]
fn a_model_without_tool_calls_is_refused_a_request_with_tools() {
    let mut no_tools = model("ollama", 49_152);
    no_tools.supports_tools = Some(false);
    let tools =
        vec![json!({"type": "function", "function": {"name": "roll", "parameters": {"type": "object"}}})];
    let refused =
        fitting(no_tools.clone(), true).admit_request(&small(), Some(&tools), &JsonMap::new()).unwrap_err();
    assert!(refused.is(ErrorKind::Provider) && !refused.is(ErrorKind::TokenLimit));
    assert!(refused.message.contains("does not support tool calls"), "{}", refused.message);
    // Without tools, the same model may still be asked.
    assert!(fitting(no_tools, true).admit_request(&small(), None, &JsonMap::new()).is_ok());
}

#[test]
fn a_request_too_large_is_refused_with_what_it_needs_and_what_to_change() {
    let window = 2_000;
    let big = vec![json!({"role": "user", "content": "x".repeat(30_000)})];
    let refused =
        fitting(model("ollama", window), true).admit_request(&big, None, &options(512)).unwrap_err();
    assert!(refused.is(ErrorKind::TokenLimit));
    assert!(
        refused.message.contains("needs about") && refused.message.contains("has 2,000"),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("OLLAMA_CONTEXT_LENGTH"), "{}", refused.message);
    // A request the planner's estimate fits is admitted, where one token per byte would not be.
    let fits = vec![json!({"role": "user", "content": "x".repeat(3_000)})];
    assert!(fitting(model("ollama", window), true).admit_request(&fits, None, &options(512)).is_ok());
}
