//! `provider/_token_estimate.py`: per-model planning estimates learned from reported usage,
//! without keeping requests.
//!
//! [`TokenEstimateHook`] keeps the most conservative observed bytes-per-token ratio for each
//! route and model, and [`token_estimator`] shares one across a provider's wrappers and turns.

use crate::hooks::{HookContext, ProviderHook};
use crate::provider::{BoxFuture, Provider};
use crate::types::ModelInfo;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;

/// `_size(value)`: the UTF-8 length of `json.dumps(value, ensure_ascii=False, sort_keys=True,
/// separators=(",", ":"))`.
fn size(value: &Json) -> usize {
    json::dump_bytes(value, Dump::CANONICAL).len()
}

/// The most bytes per token a reported usage may teach the estimate. Real tokenizers average
/// about four bytes per token on English and JSON and stay well under this, so a higher ratio
/// means the server's count is wrong, not that the text is cheap.
pub const MAX_BYTES_PER_TOKEN: f64 = 8.0;

/// `TokenEstimateHook`.
#[derive(Debug, Default)]
pub struct TokenEstimateHook {
    bytes_per_token: Mutex<HashMap<(String, String), f64>>,
    /// The size, in the planner's own measure, of the request a planner is about to send.
    planned: Mutex<HashMap<(String, String), usize>>,
    /// Measured over estimated tokens for the last planned request the server reported.
    calibration: Mutex<HashMap<(String, String), f64>>,
}

/// Bytes per token before a server has reported any. Three public tokenizers count 4.5 to 4.7 on
/// an SRD Lite opening; other languages run lower.
pub const USUAL_BYTES_PER_TOKEN: f64 = 4.0;

/// The least and most a measured calibration may scale an estimate: a server's count outside
/// this range of Sylvia's estimate is not a real count of the same request.
pub const CALIBRATION_RANGE: (f64, f64) = (0.5, 1.5);

/// A reported prompt token count as the number Python divides by, or the `TypeError` its
/// `<= 0` comparison raises.
fn prompt_tokens(value: &Json) -> Result<f64, String> {
    match value {
        Json::Bool(flag) => Ok(f64::from(u8::from(*flag))),
        Json::Number(number) => Ok(number.as_f64().unwrap_or(0.0)),
        other => Err(format!("a JSON {} is not a number", crate::json_value::json_type(other))),
    }
}

impl TokenEstimateHook {
    /// A hook that has observed nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// `estimate(value, model)`: reserve 25% above measured usage; without a measurement, the
    /// offline estimate of three bytes per token. Both add 32.
    pub fn estimate(&self, value: &Json, model: Option<&ModelInfo>) -> i64 {
        self.estimate_size(size(value), model)
    }

    /// [`estimate`](Self::estimate) of a value whose canonical JSON is `bytes` long.
    pub fn estimate_size(&self, bytes: usize, model: Option<&ModelInfo>) -> i64 {
        let key = model
            .map_or((String::new(), String::new()), |model| (model.provider_key.clone(), model.id.clone()));
        let ratio = self.bytes_per_token.lock().expect("estimate lock").get(&key).copied();
        let divisor = match ratio {
            Some(ratio) if ratio != 0.0 => ratio / 1.25,
            _ => 3.0,
        };
        // `math.ceil` of a float quotient; sizes are far below 2^53.
        ((bytes as f64) / divisor).ceil() as i64 + 32
    }

    /// How many tokens `bytes` of request are expected to be, for a figure the player reads: at
    /// the ratio the server's usage has shown, or [`USUAL_BYTES_PER_TOKEN`], with no margin.
    pub fn expected_size(&self, bytes: usize, model: &ModelInfo) -> i64 {
        let key = (model.provider_key.clone(), model.id.clone());
        let ratio = self.bytes_per_token.lock().expect("estimate lock").get(&key).copied();
        let ratio = ratio.filter(|&ratio| ratio > 0.0).unwrap_or(USUAL_BYTES_PER_TOKEN);
        ((bytes as f64) / ratio).ceil() as i64
    }

    /// A request the server reported as filling `window`: its true size is at least the window,
    /// so its bytes per token are at most `bytes / window`, kept if more conservative.
    pub fn record_filled_window(&self, request: &Json, window: i64, model: &ModelInfo) {
        if window <= 0 {
            return;
        }
        let ratio = size(request) as f64 / window as f64;
        let key = (model.provider_key.clone(), model.id.clone());
        let mut ratios = self.bytes_per_token.lock().expect("estimate lock");
        let kept = ratios.get(&key).copied().unwrap_or(ratio);
        ratios.insert(key, if kept < ratio { kept } else { ratio });
    }

    fn observe(&self, context: &HookContext) -> Result<(), String> {
        let Some(response) = &context.response else { return Ok(()) };
        if response.usage_reported != Some(true) {
            return Ok(());
        }
        let Some(request_json) = context.request_json.as_ref().filter(|request| !request.is_empty()) else {
            return Ok(());
        };
        let tokens = prompt_tokens(&response.usage.prompt_tokens.to_json())?;
        self.learn(&Json::Object(request_json.clone()), tokens, &context.provider_key, &context.model_id);
        Ok(())
    }

    /// A count of the request's prompt tokens the server reported outside a reply (Ollama's
    /// refusal of a prompt too large for the window says how many it counted).
    pub fn record_prompt_tokens(&self, request: &Json, tokens: i64, model: &ModelInfo) {
        self.learn(request, tokens as f64, &model.provider_key, &model.id);
    }

    /// A runtime's count of a request that also carries input Sylvia never sees, such as the
    /// runtime's own instructions and tools. That input fills the same window, so the count
    /// calibrates the planner's last planned request; it teaches no bytes-per-token ratio,
    /// because a fixed cost on a small request would read as very dense text and swell every
    /// later estimate.
    pub fn record_runtime_prompt_tokens(&self, tokens: i64, model: &ModelInfo) {
        if tokens <= 0 {
            return;
        }
        let key = (model.provider_key.clone(), model.id.clone());
        self.calibrate(tokens as f64, key);
    }

    fn calibrate(&self, tokens: f64, key: (String, String)) {
        // The planner's request this report counts: how far its estimate, at the ratio now
        // kept, was from the server's count.
        let planned = self.planned.lock().expect("planned lock").remove(&key);
        if let Some(bytes) = planned {
            let estimated = self.estimate_for_key(bytes, &key);
            if estimated > 0 {
                let (least, most) = CALIBRATION_RANGE;
                let measured = (tokens / estimated as f64).clamp(least, most);
                self.calibration.lock().expect("calibration lock").insert(key, measured);
            }
        }
    }

    fn learn(&self, request: &Json, tokens: f64, provider_key: &str, model_id: &str) {
        if tokens <= 0.0 {
            return;
        }
        let bytes = size(request);
        let mut ratio = bytes as f64 / tokens;
        if ratio > MAX_BYTES_PER_TOKEN {
            // Usage this small for this much text is not a real count: a server that reports it
            // must not switch the fit check off.
            crate::log::warning(&format!(
                "Reported usage of {tokens} prompt tokens for {bytes} request bytes is implausible; counting at most \
                 {MAX_BYTES_PER_TOKEN} bytes per token for {model_id}"
            ));
            ratio = MAX_BYTES_PER_TOKEN;
        }
        let key = (provider_key.to_owned(), model_id.to_owned());
        {
            let mut ratios = self.bytes_per_token.lock().expect("estimate lock");
            let kept = ratios.get(&key).copied().unwrap_or(ratio);
            // `min(ratio, kept)`: the first argument wins a tie.
            ratios.insert(key.clone(), if kept < ratio { kept } else { ratio });
        }
        self.calibrate(tokens, key);
    }

    fn estimate_for_key(&self, bytes: usize, key: &(String, String)) -> i64 {
        let ratio = self.bytes_per_token.lock().expect("estimate lock").get(key).copied();
        let divisor = match ratio {
            Some(ratio) if ratio != 0.0 => ratio / 1.25,
            _ => 3.0,
        };
        ((bytes as f64) / divisor).ceil() as i64 + 32
    }

    /// A planner is about to send a request whose estimate, in its own measure, came from
    /// `bytes`: the server's report of it calibrates the planner's later estimates.
    pub fn record_planned(&self, bytes: usize, model: &ModelInfo) {
        let key = (model.provider_key.clone(), model.id.clone());
        self.planned.lock().expect("planned lock").insert(key, bytes);
    }

    /// Measured over estimated tokens for this model's last reported planned request, if any.
    pub fn calibration(&self, model: Option<&ModelInfo>) -> Option<f64> {
        let model = model?;
        let key = (model.provider_key.clone(), model.id.clone());
        self.calibration.lock().expect("calibration lock").get(&key).copied()
    }
}

impl ProviderHook for TokenEstimateHook {
    fn name(&self) -> &str {
        "TokenEstimateHook"
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn on_response<'a>(&'a self, context: &'a HookContext) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.observe(context) })
    }
}

/// The estimator [`token_estimator`] found or registered.
#[derive(Clone)]
pub struct TokenEstimator(Arc<dyn ProviderHook>);

impl TokenEstimator {
    /// [`TokenEstimateHook::estimate`].
    pub fn estimate(&self, value: &Json, model: Option<&ModelInfo>) -> i64 {
        self.hook().estimate(value, model)
    }

    /// [`TokenEstimateHook::estimate_size`].
    pub fn estimate_size(&self, bytes: usize, model: Option<&ModelInfo>) -> i64 {
        self.hook().estimate_size(bytes, model)
    }

    /// The hook itself.
    pub fn hook(&self) -> &TokenEstimateHook {
        self.0
            .as_any()
            .and_then(|any| any.downcast_ref::<TokenEstimateHook>())
            .expect("a TokenEstimator holds a TokenEstimateHook")
    }
}

/// `token_estimator(provider)`: the `TokenEstimateHook` already among the provider's hooks, or
/// a new one registered there, so wrappers and turns share one. A provider without a hook
/// manager of its own (`None` from [`Provider::hooks`]) gets an unregistered one, as Python's
/// fresh `HookManager` would hold a hook nothing fires.
pub fn token_estimator(provider: &dyn Provider) -> TokenEstimator {
    let Some(hooks) = provider.hooks() else {
        return TokenEstimator(Arc::new(TokenEstimateHook::new()));
    };
    for hook in hooks.hooks() {
        if hook.as_any().is_some_and(|any| any.is::<TokenEstimateHook>()) {
            return TokenEstimator(hook);
        }
    }
    let hook: Arc<dyn ProviderHook> = Arc::new(TokenEstimateHook::new());
    hooks.register(Arc::clone(&hook));
    TokenEstimator(hook)
}
