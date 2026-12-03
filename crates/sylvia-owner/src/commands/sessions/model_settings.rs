//! A session's model settings: the reasoning, speed and model switches, and the `/model` command.
//! Python: `interfaces/commands/sessions.py` and `local_owner._model_slash_command`.

use super::common::{campaign_loop, config_json, once_pair, pending_once_model, protocol, session_fields};
use crate::dispatch_types::{DispatchContext, Failure};
use sylvia_base::pystr;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::session::SessionRecordFields;
use sylvia_provider::config::Data;

/// `handle_switch_session_reasoning`: `_switch_session_reasoning(...)`. A saved (`current`) or
/// next-reply (`once`) effort is validated at the same idle-session boundary as a model change.
pub async fn handle_switch_session_reasoning(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let Some(effort) = params.get("effort") else {
        return Err(protocol("Reasoning selection requires effort"));
    };
    // The call's arguments, in Python's order.
    let session_id = crate::commands::params::required(params, "session_id")?;
    let mode =
        crate::commands::params::optional_text(params, "mode")?.unwrap_or_else(|| "current".to_owned());
    let choices = crate::commands::provider_config::model_choices(ctx).await?;
    campaign_loop(ctx)?.assert_idle(&session_id)?;
    if mode != "current" && mode != "once" {
        return Err(protocol("Reasoning scope must be current chat or next reply"));
    }
    let effort = match effort {
        Json::Null => None,
        Json::String(text) => Some(text.clone()),
        _ => return Err(protocol("Reasoning effort must be a native setting or null")),
    };
    let prior = session_fields(ctx, &session_id).await?;
    let pending_model = pending_once_model(ctx, &session_id)?;
    let saved = if mode == "current" {
        effort.clone().filter(|value| value != "mode_default")
    } else {
        prior.reasoning_effort.clone()
    };
    let once = if mode == "once" { effort.clone() } else { prior.reasoning_effort_once.clone() };
    let mut updated = prior.clone();
    updated.reasoning_effort = saved.clone();
    updated.reasoning_effort_once = once.clone();
    if mode == "current" {
        let model = crate::session_reasoning::selected_model_info(&updated, &choices)?;
        sylvia_provider::reasoning::select_reasoning(
            model.as_ref(),
            updated.role.as_str(),
            saved.as_deref().map(Some),
            "mode_default",
        )?;
    }
    let state = crate::session_reasoning::reasoning_state(&updated, &choices, once_pair(&pending_model))?;
    // Clearing one stale preference must stay possible when both saved values became
    // unsupported; a valid chat change may leave an older once choice for a separate reset.
    let valid = state.get("valid") == Some(&Json::Bool(true));
    let clearing =
        (mode == "once" && effort.is_none()) || (mode == "current" && prior.reasoning_effort_once.is_some());
    if !valid && !clearing {
        let message = selection_error(&state);
        return Err(CodedError::rejected(message));
    }
    let record = ctx
        .store
        .update_agent_session_reasoning(&session_id, saved.as_deref(), once.as_deref())
        .await
        .map_err(crate::commands::params::store_error)?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), if mode == "once" { "staged_once" } else { "switched" }.into());
    reply.insert("session".into(), crate::commands::builder::session_record_value(&record));
    reply.insert("reasoning_state".into(), Json::Object(state));
    Ok(Json::Object(reply))
}

/// `handle_switch_session_speed`: `_switch_session_speed(...)`. One chat's speed, saved at the
/// same idle-session boundary as its model and effort.
pub async fn handle_switch_session_speed(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let Some(speed) = params.get("speed") else {
        return Err(protocol("Speed selection requires speed"));
    };
    let session_id = crate::commands::params::required(params, "session_id")?;
    let choices = crate::commands::provider_config::model_choices(ctx).await?;
    campaign_loop(ctx)?.assert_idle(&session_id)?;
    let speed = match speed {
        Json::Null => None,
        Json::String(text) => Some(text.clone()),
        _ => return Err(protocol("Speed must be a native setting, standard, or null")),
    };
    let session = session_fields(ctx, &session_id).await?;
    let model = crate::session_reasoning::selected_model_info(&session, &choices)?;
    let chosen =
        sylvia_provider::speed::select_speed(model.as_ref(), speed.as_deref().map(Some), true, "session")?
            .effective;
    let path = crate::commands::provider_config::config_path(ctx);
    let (session_key, chosen_value) =
        (Data::Str(session_id.clone()), chosen.clone().map_or(Data::None, Data::Str));
    crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_writes::set_session_speed_settings(
            sources,
            &path,
            &session_key,
            &chosen_value,
        )
    })?;
    let pending_model = pending_once_model(ctx, &session_id)?;
    let state = crate::session_reasoning::speed_state(
        &session,
        &choices,
        chosen.as_deref(),
        once_pair(&pending_model),
    )?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "switched".into());
    reply.insert("speed_state".into(), Json::Object(state));
    Ok(Json::Object(reply))
}

/// A config value given to a settings function, from a request parameter (`params.get(key)`).
fn data_of(value: Option<&Json>) -> CodedResult<Data> {
    match value {
        None => Ok(Data::None),
        Some(value) => sylvia_provider::config::data_from_json(value)
            .map_err(crate::commands::provider_config::config_error),
    }
}

/// `_selection_from_reference(choices, reference)`: an exact or uniquely named configured model,
/// never a guess.
pub(super) fn selection_from_reference(choices: &[Json], reference: &str) -> CodedResult<(String, String)> {
    let folded = sylvia_base::pystr::casefold(reference);
    let mut unique: Vec<(String, String)> = Vec::new();
    for choice in choices {
        let (Some(Json::String(provider_id)), Some(Json::String(model_id))) =
            (choice.get("provider_id"), choice.get("model_id"))
        else {
            continue;
        };
        let prefix = format!("{}/", provider_id.replace('_', "-"));
        let upstream = model_id.strip_prefix(&prefix).unwrap_or(model_id);
        let mut candidates =
            vec![sylvia_base::pystr::casefold(model_id), sylvia_base::pystr::casefold(upstream)];
        if let Some(Json::String(name)) = choice.get("model_name") {
            candidates.push(sylvia_base::pystr::casefold(name));
        }
        let pair = (provider_id.clone(), model_id.clone());
        if candidates.contains(&folded) && !unique.contains(&pair) {
            unique.push(pair);
        }
    }
    if unique.len() != 1 {
        return Err(CodedError::rejected(
            "Model reference is unavailable or ambiguous; use the configured picker",
        ));
    }
    Ok(unique.remove(0))
}

/// `_release_previous_model_threads(prior, updated, choices)`: a chat that leaves a subscription
/// model leaves nothing for its kept thread (ChatGPT) or process (Claude Code).
fn release_previous_model_threads(
    prior: &SessionRecordFields,
    updated: &SessionRecordFields,
    choices: &[Json],
) -> CodedResult<()> {
    if (prior.provider_id.as_str(), prior.model_id.as_str())
        == (updated.provider_id.as_str(), updated.model_id.as_str())
    {
        return Ok(());
    }
    let Some(previous) = crate::session_reasoning::selected_model_info(prior, choices)? else {
        return Ok(());
    };
    let wire = vec![previous.wire_model_id().to_owned()];
    match previous.transport.as_str() {
        "codex_app_server" => {
            sylvia_provider::chatgpt::release_kept_threads(&wire);
        }
        "claude_code" => {
            sylvia_provider::claude_kept::release_kept_processes(None, Some(&wire));
        }
        _ => {}
    }
    Ok(())
}

/// `AuthorityOwner.update_agent_session_model`: the session's campaign work and lane, then the
/// store's update.
pub(crate) async fn update_session_model(
    ctx: &DispatchContext,
    session_id: &str,
    provider_id: &str,
    model_id: &str,
) -> CodedResult<sylvia_domain::session::SessionRecord> {
    let _operation = crate::commands::operation(ctx)?;
    let _work =
        ctx.store.session_campaign_work(session_id).await.map_err(crate::commands::params::store_error)?;
    let _lane = ctx.store.lanes().sessions.acquire(session_id).await;
    let (session, provider, model) = (session_id.to_owned(), provider_id.to_owned(), model_id.to_owned());
    ctx.store
        .call(move |store| store.update_agent_session_model(&session, &provider, &model))
        .await
        .map_err(crate::commands::params::store_error)
}

/// `_switch_session_model(...)`: one idle-session model switch for the chat (`current`), Settings
/// too (`global`), or the next reply only (`once`).
pub(super) async fn switch_session_model(
    ctx: &DispatchContext,
    session_id: &str,
    provider_id: &Data,
    model_id: &Data,
    mode: &str,
    choices: &[Json],
) -> CodedResult<Json> {
    campaign_loop(ctx)?.assert_idle(session_id)?;
    let path = crate::commands::provider_config::config_path(ctx);
    let selection = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::require_configured_model(
            sources,
            &path,
            provider_id,
            model_id,
        )
    })?)?;
    let text = |key: &str| selection.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
    let (chosen_provider, chosen_model) = (text("provider_id"), text("model_id"));
    let prior = session_fields(ctx, session_id).await?;
    let mut destination = prior.clone();
    destination.provider_id = chosen_provider.clone();
    destination.model_id = chosen_model.clone();
    crate::session_reasoning::validate_model_preferences(&destination, choices, mode == "once")?;
    let session_key = Data::Str(session_id.to_owned());
    let (provider_data, model_data) = (Data::Str(chosen_provider.clone()), Data::Str(chosen_model.clone()));
    if mode == "once" {
        crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_writes::set_session_model_once_settings(
                sources,
                &path,
                &session_key,
                &provider_data,
                &model_data,
            )
        })?;
        let context =
            ctx.store.session_context(session_id).await.map_err(crate::commands::params::store_error)?;
        let mut reply = JsonMap::new();
        reply.insert("status".into(), "staged_once".into());
        reply.insert("session".into(), crate::commands::builder::session_record_value(&context.session));
        reply.insert("once".into(), selection.clone());
        return Ok(Json::Object(reply));
    }
    if mode != "current" && mode != "global" {
        return Err(protocol("Model switch mode is unsupported"));
    }
    let updated = update_session_model(ctx, session_id, &chosen_provider, &chosen_model).await?;
    let updated_fields = updated.fields().clone();
    release_previous_model_threads(&prior, &updated_fields, choices)?;
    if mode == "global" {
        let saved = crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_writes::set_default_model_settings(
                sources,
                &path,
                &provider_data,
                &model_data,
            )
        });
        if let Err(error) = saved {
            update_session_model(ctx, session_id, &prior.provider_id, &prior.model_id).await?;
            return Err(error);
        }
    }
    let pending = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::session_model_once_settings(sources, &path, &session_key)
    })?)?;
    if let Json::Object(pending) = &pending {
        let expected = |key: &str| data_of(pending.get(key));
        let (expected_provider, expected_model) = (expected("provider_id")?, expected("model_id")?);
        crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_writes::clear_session_model_once_settings(
                sources,
                &path,
                &session_key,
                &expected_provider,
                &expected_model,
            )
        })?;
    }
    // Speed tiers belong to a model: one the new model does not offer is cleared, visibly.
    let saved_speed = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::session_speed_settings(sources, &path, &session_key)
    })?)?;
    let mut speed =
        crate::session_reasoning::speed_state(&updated_fields, choices, saved_speed.as_str(), None)?;
    let speed_cleared = !saved_speed.is_null() && speed.get("valid") != Some(&Json::Bool(true));
    if speed_cleared {
        crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_writes::set_session_speed_settings(
                sources,
                &path,
                &session_key,
                &Data::None,
            )
        })?;
        speed = crate::session_reasoning::speed_state(&updated_fields, choices, None, None)?;
    }
    let settings = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::provider_settings(sources, &path)
    })?)?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), if mode == "global" { "switched_global" } else { "switched" }.into());
    reply.insert("session".into(), crate::commands::builder::session_record_value(&updated));
    reply.insert("once".into(), Json::Null);
    reply.insert("default_model".into(), settings.get("default_model").cloned().unwrap_or(Json::Null));
    reply.insert("speed_state".into(), Json::Object(speed));
    reply.insert("speed_cleared".into(), speed_cleared.into());
    Ok(Json::Object(reply))
}

/// `handle_switch_session_model` (`providers.py`): `_switch_session_model(...)` with the
/// request's model.
pub async fn handle_switch_session_model(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let session_id = crate::commands::params::required(params, "session_id")?;
    let provider_id = data_of(params.get("provider_id"))?;
    let model_id = data_of(params.get("model_id"))?;
    let mode =
        crate::commands::params::optional_text(params, "mode")?.unwrap_or_else(|| "current".to_owned());
    let choices = crate::commands::provider_config::model_choices(ctx).await?;
    switch_session_model(ctx, &session_id, &provider_id, &model_id, &mode, &choices).await
}

/// `_model_slash_command(user_text)`: the bounded `/model [reference] [--once|--global]`
/// command, as `(reference, mode)`, or `None` when the text is not one.
pub fn model_slash_command(user_text: &str) -> Result<Option<(Option<String>, &'static str)>, Failure> {
    // `str.split()`: runs of Python whitespace, no empty parts.
    let parts: Vec<&str> = user_text.split(pystr::is_space).filter(|part| !part.is_empty()).collect();
    if parts.is_empty() || pystr::casefold(parts[0]) != "/model" {
        return Ok(None);
    }
    if parts.len() > 3 {
        return Err(Failure::protocol("Model command accepts one model and one optional mode"));
    }
    let flags: Vec<&str> = parts[1..].iter().copied().filter(|part| part.starts_with("--")).collect();
    let references: Vec<&str> = parts[1..].iter().copied().filter(|part| !part.starts_with("--")).collect();
    if flags.len() > 1 || references.len() > 1 {
        return Err(Failure::protocol("Model command is ambiguous"));
    }
    let mode = match flags.first() {
        None => "current",
        Some(&"--once") => "once",
        Some(&"--global") => "global",
        Some(_) => return Err(Failure::protocol("Model command mode is unsupported")),
    };
    Ok(Some((references.first().map(|reference| (*reference).to_owned()), mode)))
}

/// The refusal a model selection's state reports: its `error` text. Python's `str()` also wrote
/// a non-text error (`5`, `None`); a selection state's error is always text, so anything else is
/// an empty message (#628, VO6).
fn selection_error(state: &JsonMap) -> String {
    state.get("error").and_then(Json::as_str).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_selection_error_is_its_text() {
        let state = |error: Json| json!({"valid": false, "error": error}).as_object().cloned().unwrap();
        assert_eq!(selection_error(&state(json!("This model is unavailable"))), "This model is unavailable");
        assert_eq!(selection_error(&state(json!(5))), "");
        assert_eq!(selection_error(&state(json!(null))), "");
        assert_eq!(selection_error(&JsonMap::new()), "");
    }
}
