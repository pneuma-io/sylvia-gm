//! Provider configuration as the command handlers share it: the configuration sources and the
//! owner's `config.yaml`, configuration failures as replies, the model choices, and one model's
//! effort and speed capabilities.
//!
//! A leaf: the provider, session, Builder and character-chat commands all use these, so they
//! live here rather than in any one of them.

use crate::dispatch_types::DispatchContext;
use std::path::PathBuf;
use sylvia_base::{CodedError, CodedResult, Json};
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::PlatformSeal;
use sylvia_provider::config::provider_settings::ConfigSources;
use sylvia_provider::config::{data_from_json, default_config_path, ConfigFailure};
use sylvia_provider::reasoning::{reasoning_values, select_reasoning, suggested_from_data, Advertised};
use sylvia_provider::speed::{select_speed, speed_options, AdvertisedTiers};
use sylvia_provider::types::{transport, ModelInfo};

/// A configuration failure as the owner answers it: `ConfigError` and `ValueError` are
/// rejections; anything else is the internal error with its class.
pub(crate) fn config_error(failure: ConfigFailure) -> CodedError {
    failure.rejection().unwrap_or_else(|| {
        let class = match &failure {
            ConfigFailure::Python { class, .. } => *class,
            ConfigFailure::Config(_) => "ConfigError",
        };
        CodedError::new("internal_error", failure.to_string()).with_error_type(class)
    })
}

/// Run `operation` with the product's configuration sources: the shipped defaults, this
/// platform's credential protection and the process environment.
pub(crate) fn with_sources<T>(
    operation: impl FnOnce(ConfigSources<'_>) -> Result<T, ConfigFailure>,
) -> CodedResult<T> {
    let default_config = default_config_path();
    let env = Environment::current();
    operation(ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env })
        .map_err(config_error)
}

pub(crate) fn config_path(ctx: &DispatchContext) -> PathBuf {
    ctx.storage_root.join("config.yaml")
}

/// `OwnerProtocolError("Provider settings reload is unavailable")` when there is no resolver.
pub(crate) fn providers(
    ctx: &DispatchContext,
) -> CodedResult<&std::sync::Arc<dyn crate::services::ProviderResolver>> {
    ctx.providers.as_ref().ok_or_else(|| {
        CodedError::rejected("Provider settings reload is unavailable").with_error_type("OwnerProtocolError")
    })
}

/// `ctx.model_choices()`.
pub(crate) async fn model_choices(ctx: &DispatchContext) -> CodedResult<Vec<Json>> {
    let Some(providers) = ctx.providers.as_ref() else {
        return Err(CodedError::new("internal_error", "The provider resolver is not available.")
            .with_error_type("RuntimeError"));
    };
    providers.model_choices().await
}

/// `_chat_start.explicit_effort(model, role, value)`: a chosen effort checked against this model;
/// the value a chat stores (`None` for the mode default).
pub fn explicit_effort(model: Option<&ModelInfo>, role: &str, value: &Json) -> CodedResult<Option<String>> {
    let Json::String(value) = value else {
        return Err(CodedError::rejected("Reasoning effort must be a named setting"));
    };
    select_reasoning(model, role, Some(Some(value)), "mode_default")?;
    Ok((value != "mode_default").then(|| value.clone()))
}

/// `_chat_start.explicit_speed(model, value)`: a chosen speed checked against this model; the
/// value a chat stores (`None` for standard speed).
pub fn explicit_speed(model: Option<&ModelInfo>, value: &Json) -> CodedResult<Option<String>> {
    let Json::String(value) = value else {
        return Err(CodedError::rejected("Speed must be a named setting"));
    };
    Ok(select_speed(model, Some(Some(value)), true, "session")?.effective)
}

const TRANSPORTS: [&str; 6] = [
    transport::CHAT_COMPLETIONS,
    transport::RESPONSES,
    transport::ANTHROPIC_MESSAGES,
    transport::CODEX_APP_SERVER,
    transport::GEMINI_GENERATE_CONTENT,
    transport::CLAUDE_CODE,
];

fn value_error(message: impl Into<String>) -> CodedError {
    CodedError::rejected(message).with_error_type("ValueError")
}

/// `_session_reasoning.catalog_model_info(provider_id, model_id, choices)`: one configured model's
/// effort and speed capabilities from its `model_choices` row, or `None` if it is not listed.
pub fn catalog_model_info(
    provider_id: &str,
    model_id: &str,
    choices: &[Json],
) -> CodedResult<Option<ModelInfo>> {
    let Some(choice) = choices.iter().find(|item| {
        item.get("provider_id").and_then(Json::as_str) == Some(provider_id)
            && item.get("model_id").and_then(Json::as_str) == Some(model_id)
    }) else {
        return Ok(None);
    };
    let field =
        |key: &str| choice.get(key).map(|value| data_from_json(value).map_err(config_error)).transpose();
    let efforts = field("supported_reasoning_efforts")?;
    let suggested = field("default_reasoning_effort")?;
    let (supported, suggested) =
        reasoning_values(&Advertised::from_data(efforts.as_ref()), suggested_from_data(suggested.as_ref()))
            .map_err(value_error)?;
    let wire = match choice.get("transport") {
        None => transport::CHAT_COMPLETIONS.to_owned(),
        Some(Json::String(name)) if TRANSPORTS.contains(&name.as_str()) => name.clone(),
        Some(_) => return Err(value_error("Configured model transport is unsupported")),
    };
    // A listed text field: absent or null is the fallback. A number (a hand-edited
    // `config.yaml` can say `model_name: 7`) is its digits; a boolean, list or mapping is refused.
    let text_or = |key: &str, fallback: &str| -> CodedResult<String> {
        match choice.get(key) {
            None | Some(Json::Null) => Ok(fallback.to_owned()),
            Some(Json::String(text)) => Ok(text.clone()),
            Some(Json::Number(number)) => Ok(number.to_string()),
            Some(_) => Err(value_error(format!("Configured model {key} must be text"))),
        }
    };
    let mut model = ModelInfo::new(
        model_id,
        text_or("model_name", model_id)?,
        text_or("provider_name", "")?,
        provider_id,
        "unknown",
    );
    model.supported_reasoning_efforts = supported;
    model.default_reasoning_effort = suggested;
    model.reasoning_control = choice.get("reasoning_control").and_then(Json::as_str).map(str::to_owned);
    model.reasoning_source = text_or("reasoning_source", "unknown")?;
    let speeds = field("speed_options")?;
    model.speed_options = speed_options(&AdvertisedTiers::from_data(speeds.as_ref()))
        .map_err(value_error)?
        .filter(|tiers| !tiers.is_empty());
    model.speed_control = choice.get("speed_control").and_then(Json::as_str).map(str::to_owned);
    model.speed_source = text_or("speed_source", "unknown")?;
    model.transport = wire;
    Ok(Some(model.post_init()))
}
