//! `interfaces/commands/character_chat.py`: pick a Universal character card and talk to that
//! character. The chats themselves are lane 4's `sylvia_app::character_chat`; the reply is
//! lane 4's `sylvia_agent::character_chat::collect_reply` on the chat's own provider.

use crate::dispatch_types::{DispatchContext, DispatchResult, Failure};
use std::sync::Arc;
use std::time::Duration;
use sylvia_app::character_chat::{
    chat_catalog, chat_projection, create_chat, load_chat, send_message, validate_model_choice, ChatFailure,
    CreateChat, ReplyFuture, SendMessage,
};
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{SessionRecord, SessionRecordFields};

/// `REPLY_DEADLINE_SECONDS`.
const REPLY_DEADLINE: Duration = Duration::from_secs(600);

fn protocol(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// A lane 1 or lane 4 domain error as the owner replies: a refusal in its class, anything else
/// the owner's internal error.
fn domain(error: &sylvia_domain::DomainError) -> Failure {
    match error.rejection() {
        Some(coded) => Failure::from(coded),
        None => Failure::from(
            CodedError::new("internal_error", error.message()).with_error_type(error.python_class()),
        ),
    }
}

fn required(params: &JsonMap, key: &str) -> Result<String, Failure> {
    crate::commands::params::required(params, key).map_err(Failure::from)
}

fn optional_text(params: &JsonMap, key: &str) -> Result<Option<String>, Failure> {
    crate::commands::params::optional_text(params, key).map_err(Failure::from)
}

/// `handle_character_chat`: list cards and chats, open a saved chat, or start a new one.
pub async fn handle_character_chat(ctx: &DispatchContext, params: &JsonMap) -> DispatchResult {
    let action = required(params, "action")?;
    match action.as_str() {
        "catalog" => chat_catalog(&ctx.storage_root).map_err(|error| domain(&error)),
        "open" => {
            let chat = load_chat(&ctx.storage_root, &required(params, "chat_id")?)
                .map_err(|error| domain(&error))?;
            chat_projection(&ctx.storage_root, &chat).map_err(|error| domain(&error))
        }
        "create" => {
            let mut provider_id = optional_text(params, "provider_id")?;
            let mut model_id = optional_text(params, "model_id")?;
            if provider_id.is_none() || model_id.is_none() {
                let path = crate::commands::provider_config::config_path(ctx);
                let settings = crate::commands::provider_config::with_sources(|sources| {
                    sylvia_provider::config::provider_settings::provider_settings(sources, &path)
                })?;
                let settings = sylvia_provider::config::reply_json(&settings)
                    .map_err(crate::commands::provider_config::config_error)?;
                let Some(Json::Object(default)) = settings.get("default_model") else {
                    return Err(Failure::from(
                        CodedError::new(
                            "character_chat_model_unavailable",
                            "Configure a default model before starting a character chat",
                        )
                        .with_error_type("CommandRejected"),
                    ));
                };
                provider_id = Some(required(default, "provider_id")?);
                model_id = Some(required(default, "model_id")?);
            }
            let (provider_id, model_id) = (provider_id.unwrap_or_default(), model_id.unwrap_or_default());
            let choices = crate::commands::provider_config::model_choices(ctx).await?;
            let (provider_id, model_id) =
                validate_model_choice(&choices, &provider_id, &model_id).map_err(|error| domain(&error))?;
            let operation_id = required(params, "operation_id")?;
            let artifact_id = required(params, "artifact_id")?;
            let expected_content_sha256 = required(params, "expected_content_sha256")?;
            let user_name = optional_text(params, "user_name")?;
            let chat = create_chat(
                &ctx.storage_root,
                &CreateChat {
                    operation_id: &operation_id,
                    artifact_id: &artifact_id,
                    expected_content_sha256: &expected_content_sha256,
                    provider_id: &provider_id,
                    model_id: &model_id,
                    user_name: user_name.as_deref(),
                },
            )
            .map_err(|error| domain(&error))?;
            chat_projection(&ctx.storage_root, &chat).map_err(|error| domain(&error))
        }
        _ => Err(Failure::from(protocol("Unknown character chat action"))),
    }
}

/// `_request_options(provider)`: the output allowance the Game Master uses for this model.
fn request_options(provider: &dyn sylvia_provider::provider::Provider) -> JsonMap {
    let mut options = JsonMap::new();
    let Some(model) = provider.model_info() else { return options };
    let Some(allowance) = sylvia_provider::catalog::output_allowance(model, false) else { return options };
    let key = if model.transport == "responses" { "max_output_tokens" } else { "max_tokens" };
    options.insert(key.into(), allowance.into());
    options
}

/// `handle_send_character_chat_message`: one message, and the character's reply on the chat's own
/// provider within `REPLY_DEADLINE_SECONDS`.
pub async fn handle_send_character_chat_message(ctx: &DispatchContext, params: &JsonMap) -> DispatchResult {
    let generate = |chat: &sylvia_app::character_chat::CharacterChat,
                    _profile: &sylvia_app::character_profiles::CharacterProfile,
                    messages: Vec<JsonMap>|
     -> ReplyFuture<'_, Failure> {
        // The resolver selects providers by a session-shaped identity. This record is never
        // saved; it names the chat's own provider and model, outside any campaign.
        let fields = SessionRecordFields {
            session_id: chat.chat_id.clone(),
            campaign_id: None,
            role: WriterRole::Builder,
            provider_id: chat.provider_id.clone(),
            model_id: chat.model_id.clone(),
            ..SessionRecordFields::default()
        };
        Box::pin(async move {
            let session = SessionRecord::new(fields).map_err(|error| domain(&error))?;
            let Some(providers) = ctx.providers.as_ref() else {
                return Err(Failure::from(
                    CodedError::new("internal_error", "The provider resolver is not available.")
                        .with_error_type("RuntimeError"),
                ));
            };
            let provider: Arc<dyn sylvia_provider::provider::Provider> = providers.resolve(&session).await?;
            let options = request_options(provider.as_ref());
            match tokio::time::timeout(
                REPLY_DEADLINE,
                sylvia_agent::character_chat::collect_reply(provider, messages, options),
            )
            .await
            {
                Ok(Ok(reply)) => Ok(reply),
                Ok(Err(error)) => Err(Failure::Provider(error)),
                Err(_) => Err(Failure::from(
                    CodedError::new(
                        "character_chat_timeout",
                        "The character took too long to reply. Try sending again",
                    )
                    .with_error_type("CommandRejected"),
                )),
            }
        })
    };
    let chat_id = required(params, "chat_id")?;
    let operation_id = required(params, "operation_id")?;
    let sent = send_message(
        &ctx.storage_root,
        &SendMessage {
            chat_id: &chat_id,
            operation_id: &operation_id,
            text: params.get("text"),
            expected_message_count: params.get("expected_message_count"),
        },
        &generate,
    )
    .await;
    let chat = match sent {
        Ok(chat) => chat,
        Err(ChatFailure::Chat(error)) => return Err(domain(&error)),
        Err(ChatFailure::Reply(failure)) => return Err(failure),
    };
    chat_projection(&ctx.storage_root, &chat).map_err(|error| domain(&error))
}
