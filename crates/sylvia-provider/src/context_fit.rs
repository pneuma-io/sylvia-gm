//! `provider/_context_fit.py`: request admission against the selected model's context, with
//! provider-managed (native runtime) limits left to the runtime.
//!
//! [`ContextFittingProvider`] measures every request before it is sent: the exact client
//! request representation when the provider chain has one ([`Provider::request_representation`]),
//! else the neutral request, encoded canonically. The input is counted with the shared token
//! estimate compaction plans with ([`crate::token_estimate`], learned from the server's
//! reported usage), the same count compaction planned with. No request is refused on its
//! estimate: the measurement is recorded as evidence, the request is sent, and a server's
//! context overflow compacts and retries.
//!
//! Not ported: the `count_request_tokens` capability. No provider in the 0.4.1 snapshot defines
//! it, so the authoritative-count branch is unreachable and every measurement is a conservative
//! bound. The measured bytes include `timeout` as a JSON float, as every live Python caller
//! passes a float (`120.0`, `60.0`) and the opening preflight passes none.

use crate::catalog::{output_allowance, reply_room_can_grow, DEFAULT_OUTPUT_ALLOWANCE};
use crate::error::{ErrorKind, ProviderError, ProviderResult};
use crate::hooks::HookManager;
use crate::provider::{capability, BoxFuture, ChunkStream, Provider, ProviderRequest};
use crate::types::{transport, ModelInfo, ProviderResponse};
use futures_util::StreamExt;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};

/// `RequestTokenMeasurement`: the preflight measurement of one exact prospective request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestTokenMeasurement {
    pub precision: &'static str,
    pub source: &'static str,
    pub request_layer: &'static str,
    pub request_bytes: usize,
    pub request_sha256: String,
    pub input_tokens: Option<i64>,
    pub input_token_bound: Option<i64>,
    pub output_token_reserve: i64,
    pub required_tokens: Option<i64>,
    pub required_token_bound: Option<i64>,
    pub effective_context_capacity: Option<i64>,
    pub capacity_source: String,
    pub admission_decision: &'static str,
    pub provider_transformation_overhead: &'static str,
    pub output_budget_mode: &'static str,
}

fn number(value: Option<i64>) -> Json {
    value.map_or(Json::Null, Json::from)
}

fn text(value: &Option<String>) -> Json {
    value.clone().map_or(Json::Null, Json::String)
}

impl RequestTokenMeasurement {
    /// `projection()`: the audit vocabulary, never relabelling a bound as a count.
    pub fn projection(&self) -> JsonMap {
        let mut map = JsonMap::new();
        let mut put = |key: &str, value: Json| {
            map.insert(key.to_owned(), value);
        };
        put("precision", self.precision.into());
        put("source", self.source.into());
        put("request_layer", self.request_layer.into());
        put("request_bytes", self.request_bytes.into());
        put("request_sha256", self.request_sha256.clone().into());
        put("input_tokens", number(self.input_tokens));
        put("input_token_bound", number(self.input_token_bound));
        put("output_token_reserve", self.output_token_reserve.into());
        put("required_tokens", number(self.required_tokens));
        put("required_token_bound", number(self.required_token_bound));
        put("effective_context_capacity", number(self.effective_context_capacity));
        put("capacity_source", self.capacity_source.clone().into());
        put("admission_decision", self.admission_decision.into());
        put("provider_transformation_overhead", self.provider_transformation_overhead.into());
        put("output_budget_mode", self.output_budget_mode.into());
        // Compatibility keys for existing diagnostic consumers.
        put("method", self.source.into());
        put("input_token_upper_bound", number(self.input_token_bound));
        put("required_token_upper_bound", number(self.required_token_bound));
        put("context_window", number(self.effective_context_capacity));
        map
    }
}

/// `f"{value:,}"`: the value with its thousands grouped by commas.
pub fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if value < 0 {
        out.insert(0, '-');
    }
    out
}

fn token_limit(message: impl Into<String>) -> ProviderError {
    ProviderError::new(ErrorKind::TokenLimit, message)
}

/// A request option as Python's `isinstance(value, int) and not isinstance(value, bool)` sees
/// it: an integer, saturated beyond `i64` (only its comparison with the limit matters).
fn int_option(value: &Json) -> Option<i64> {
    match value {
        Json::Number(number) if number.is_i64() => number.as_i64(),
        Json::Number(number) if number.is_u64() => Some(i64::MAX),
        _ => None,
    }
}

/// `output_allowance(model)` where the model may be absent (Python's `getattr` on `None`).
fn allowance(model: Option<&ModelInfo>) -> Option<i64> {
    match model {
        Some(model) => output_allowance(model, false),
        None => Some(DEFAULT_OUTPUT_ALLOWANCE),
    }
}

/// `ContextFittingProvider`: ordinary transports are checked here; native runtimes' final
/// assembled requests are deferred to them.
pub struct ContextFittingProvider {
    provider: Arc<dyn Provider>,
    audit_context: Mutex<JsonMap>,
}

impl ContextFittingProvider {
    /// `ContextFittingProvider(provider)`. It measures every request and records the measurement
    /// as evidence, and refuses one only for what the model reports it cannot do (tool calls).
    /// A request is never refused on its estimated size: the server says when a prompt is too
    /// large, and that overflow makes room by compacting and retrying, as OpenCode and Codex do.
    pub fn new(provider: Arc<dyn Provider>) -> Self {
        Self { provider, audit_context: Mutex::new(JsonMap::new()) }
    }

    /// The wrapped provider.
    pub fn inner(&self) -> &Arc<dyn Provider> {
        &self.provider
    }

    /// `runtime_managed`: native runtimes own output controls and the final input.
    pub fn runtime_managed(&self) -> bool {
        self.provider.model_info().is_some_and(|model| {
            matches!(model.transport.as_str(), transport::CODEX_APP_SERVER | transport::CLAUDE_CODE)
        })
    }

    /// `admit_request(messages, tools, **options)`: preflight a prospective request without
    /// contacting the provider.
    pub fn admit_request(
        &self,
        messages: &[Json],
        tools: Option<&[Json]>,
        options: &JsonMap,
    ) -> ProviderResult<RequestTokenMeasurement> {
        self.admit(messages, tools, options)
    }

    fn unselected() -> RequestTokenMeasurement {
        RequestTokenMeasurement {
            precision: "unavailable",
            source: "unselected_in_process_provider",
            request_layer: "neutral_application_request",
            request_bytes: 0,
            request_sha256: sha256_hex(b""),
            input_tokens: None,
            input_token_bound: None,
            output_token_reserve: 0,
            required_tokens: None,
            required_token_bound: None,
            effective_context_capacity: None,
            capacity_source: "unknown".into(),
            admission_decision: "admitted",
            provider_transformation_overhead: "unavailable",
            output_budget_mode: "enforced",
        }
    }

    fn admit(
        &self,
        messages: &[Json],
        tools: Option<&[Json]>,
        options: &JsonMap,
    ) -> ProviderResult<RequestTokenMeasurement> {
        // Synthetic in-process providers have no selected wire model.
        let Some(model) = self.provider.model_info() else { return Ok(Self::unselected()) };
        let runtime_managed = self.runtime_managed();
        let output_limit = output_allowance(model, false).unwrap_or(0);
        // One snapshot of the figures an account runtime may have observed since construction.
        let figures = model.context_figures();
        let valid_context_window = figures.context_window.filter(|&window| window > 0);
        // `options.get("max_tokens", options.get("max_output_tokens", output_limit))`.
        let requested = options.get("max_tokens").or_else(|| options.get("max_output_tokens"));
        let requested_output = match requested.map_or(Some(output_limit), int_option) {
            Some(value) if value > 0 => value,
            _ => output_limit,
        };
        // A reply that spent its whole allowance thinking may be asked once for twice that
        // allowance (the GM round's retry), when the model thinks or the allowance is Sylvia's
        // default.
        let output_ceiling =
            if reply_room_can_grow(model) { output_limit.saturating_mul(2) } else { output_limit };
        if requested_output > output_ceiling && !runtime_managed {
            return Err(token_limit(
                "Requested output reserve exceeds the configured output token limit. The Campaign Draft was preserved.",
            ));
        }
        let output_reserve = if runtime_managed { 0 } else { requested_output };

        let representation =
            capability(self.provider.as_ref(), |p| p.request_representation(messages, tools, options));
        let (request_bytes, request_layer, mut overhead) = match representation {
            Some(representation) => (
                json::dump_bytes(&Json::Object(representation?), Dump::CANONICAL),
                "provider_client_request_representation",
                "included_in_measured_provider_representation",
            ),
            None => {
                let mut neutral = JsonMap::new();
                neutral.insert("messages".into(), Json::Array(messages.to_vec()));
                neutral.insert("tools".into(), Json::Array(tools.map(<[Json]>::to_vec).unwrap_or_default()));
                neutral.insert("options".into(), Json::Object(options.clone()));
                (
                    json::dump_bytes(&Json::Object(neutral), Dump::CANONICAL),
                    "neutral_application_request",
                    "covered_by_neutral_utf8_structural_bound",
                )
            }
        };
        if runtime_managed {
            overhead = "downstream_runtime_input_not_exposed";
        }
        // The estimate compaction plans with: the most conservative bytes per token the server's
        // usage has shown, less a quarter, or three bytes per token before any report.
        let input_bound = crate::token_estimate::token_estimator(self.provider.as_ref())
            .estimate_size(request_bytes.len(), Some(model));
        let required_bound = input_bound + output_reserve;
        let decision = if runtime_managed || valid_context_window.is_none() {
            "runtime_deferred"
        } else if valid_context_window.is_some_and(|window| required_bound <= window) {
            "admitted"
        } else {
            // Sent all the same: the estimate plans, the server decides.
            "estimate_over_window"
        };
        let measurement = RequestTokenMeasurement {
            precision: "estimate",
            source: "reported_usage_estimate",
            request_layer,
            request_bytes: request_bytes.len(),
            request_sha256: sha256_hex(&request_bytes),
            input_tokens: None,
            input_token_bound: Some(input_bound),
            output_token_reserve: output_reserve,
            required_tokens: None,
            required_token_bound: Some(required_bound),
            effective_context_capacity: valid_context_window,
            capacity_source: figures.context_window_source.clone(),
            admission_decision: decision,
            provider_transformation_overhead: overhead,
            output_budget_mode: if runtime_managed { "runtime_managed" } else { "enforced" },
        };
        let mut report = measurement.projection();
        report.insert("declared_context_window".into(), number(model.declared_context_window));
        report.insert("declared_context_source".into(), model.declared_context_source.clone().into());
        report.insert("runtime_context_window".into(), number(figures.runtime_context_window));
        report.insert("runtime_context_source".into(), figures.runtime_context_source.clone().into());
        report.insert("configured_context_window".into(), number(model.configured_context_window));
        report.insert("declared_context_observed_at".into(), text(&model.declared_context_observed_at));
        report.insert("runtime_context_observed_at".into(), text(&figures.runtime_context_observed_at));
        report.insert("configured_context_observed_at".into(), text(&model.configured_context_observed_at));
        report.insert("context_observed_at".into(), text(&figures.context_observed_at));
        let audit = std::mem::take(&mut *self.audit_context.lock().expect("audit context lock"));
        let mut evidence = audit;
        evidence.insert("context_fit".into(), Json::Object(report));
        // The recorder is found down the wrapper chain; the setter is the wrapped provider's own.
        capability(self.provider.as_ref(), |p| p.record_context_fit(&evidence).then_some(()));
        self.provider.set_audit_context(&evidence);

        let model_name = if model.name.is_empty() { model.id.clone() } else { model.name.clone() };
        if tools.is_some_and(|tools| !tools.is_empty()) && model.supports_tools == Some(false) {
            return Err(ProviderError::new(ErrorKind::Provider, format!(
                "Model '{model_name}' ({}) reports that it does not support tool calls, which this chat needs. \
                 Choose a model with tool support in Settings > Models. The request was not sent.",
                model.id
            )));
        }
        Ok(measurement)
    }

    /// The call's options as Python builds them: native runtimes lose `max_tokens` and
    /// `max_output_tokens`; other providers get `max_tokens` from the output allowance when
    /// neither is given.
    fn call_options(&self, mut options: JsonMap) -> JsonMap {
        if self.runtime_managed() {
            options.shift_remove("max_tokens");
            options.shift_remove("max_output_tokens");
            return options;
        }
        if !options.contains_key("max_tokens") && !options.contains_key("max_output_tokens") {
            if let Some(limit) = allowance(self.provider.model_info()).filter(|&limit| limit > 0) {
                options.insert("max_tokens".into(), limit.into());
            }
        }
        options
    }

    /// Send a damaged history's missing results as missing rather than have the service refuse the
    /// player's turn, and leave a line in the runtime log for anything put right: one for each
    /// campaign while the program runs, as a damaged history is put right in every request.
    fn put_history_right(&self, request: &mut ProviderRequest) {
        let whole = match crate::tool_history::complete(&request.messages) {
            Cow::Borrowed(_) => None,
            Cow::Owned(whole) => Some(whole),
        };
        let connection = self.provider.model_info().map_or("", |model| model.transport.as_str());
        if whole.is_some() || crate::tool_history::gets_new_ids(&request.messages, connection) {
            let audit = self.audit_context.lock().expect("audit context lock");
            let of = ["campaign_id", "session_id"].iter().find_map(|key| audit.get(*key)?.as_str());
            crate::log::warning_code_once(crate::log::HISTORY_REPAIRED, of.unwrap_or_default());
        }
        if let Some(whole) = whole {
            request.messages = whole;
        }
    }

    /// `{"stream": stream, "timeout": timeout, **kwargs}`.
    fn admission_options(stream: bool, timeout: f64, kwargs: &JsonMap) -> JsonMap {
        let mut options = JsonMap::new();
        options.insert("stream".into(), stream.into());
        options
            .insert("timeout".into(), serde_json::Number::from_f64(timeout).map_or(Json::Null, Json::Number));
        for (key, value) in kwargs {
            options.insert(key.clone(), value.clone());
        }
        options
    }
}

impl Provider for ContextFittingProvider {
    fn model_info(&self) -> Option<&ModelInfo> {
        self.provider.model_info()
    }

    fn generate(&self, mut request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async move {
            self.put_history_right(&mut request);
            request.options = self.call_options(request.options);
            let options = Self::admission_options(request.stream, request.timeout, &request.options);
            self.admit(&request.messages, request.tools.as_deref(), &options)?;
            self.provider.generate(request).await
        })
    }

    fn generate_stream(&self, mut request: ProviderRequest) -> ChunkStream<'_> {
        // An async generator: nothing is measured until the first chunk is asked for.
        let admitted = futures_util::stream::once(async move {
            self.put_history_right(&mut request);
            request.options = self.call_options(request.options);
            let options = Self::admission_options(true, request.timeout, &request.options);
            self.admit(&request.messages, request.tools.as_deref(), &options).map(|_| request)
        });
        Box::pin(admitted.flat_map(move |admitted| match admitted {
            Ok(request) => self.provider.generate_stream(request),
            Err(error) => Box::pin(futures_util::stream::once(async move { Err(error) })) as ChunkStream<'_>,
        }))
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        self.provider.close()
    }

    fn release_idle(&self) -> BoxFuture<'_, ()> {
        self.provider.release_idle()
    }

    fn hooks(&self) -> Option<&HookManager> {
        self.provider.hooks()
    }

    fn wrapped(&self) -> Option<&dyn Provider> {
        Some(self.provider.as_ref())
    }

    /// `set_audit_context(context)`: kept for the next admission's evidence.
    fn set_audit_context(&self, context: &JsonMap) -> bool {
        *self.audit_context.lock().expect("audit context lock") = context.clone();
        true
    }
}

/// `_context_fitted_provider(provider, gm_mode=...)` (`interfaces/owner_process.py`): the one
/// request-fit wrapper every live Builder and GM call path uses, the same in every mode: no
/// request is refused on its estimated size, on any model.
pub fn context_fitted_provider(provider: Arc<dyn Provider>) -> ContextFittingProvider {
    ContextFittingProvider::new(provider)
}
