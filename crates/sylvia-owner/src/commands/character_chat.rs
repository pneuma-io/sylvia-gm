//! `interfaces/commands/character_chat.py`: pick a Universal character card and talk to that
//! character. The chats themselves are lane 4's `sylvia_app::character_chat`; the reply is
//! lane 4's `sylvia_agent::character_chat::collect_reply` on the chat's own provider.

use crate::dispatch_types::{DispatchContext, DispatchResult, Failure};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use sylvia_agent::character_chat::ReplyControl;
use sylvia_app::character_chat::{
    chat_catalog, chat_projection, create_chat, load_chat, send_message, validate_model_choice, ChatFailure,
    CreateChat, ReplyFuture, SendMessage,
};
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{SessionRecord, SessionRecordFields};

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

/// The character replies in progress, by chat (a chat has one at a time): the message's operation
/// and the reply's control, so the page can show a retry wait and stop the reply.
static REPLIES: LazyLock<Mutex<Replies>> = LazyLock::new(Mutex::default);

/// Each chat's reply in progress: its message's operation and its control.
type Replies = HashMap<String, (String, Arc<ReplyControl>)>;

fn replies() -> std::sync::MutexGuard<'static, Replies> {
    REPLIES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A reply's place in [`REPLIES`] while it runs.
struct InProgress(String);

impl InProgress {
    fn start(chat_id: &str, operation_id: &str) -> (Self, Arc<ReplyControl>) {
        let control = Arc::new(ReplyControl::default());
        replies().insert(chat_id.to_owned(), (operation_id.to_owned(), Arc::clone(&control)));
        (Self(chat_id.to_owned()), control)
    }
}

impl Drop for InProgress {
    fn drop(&mut self) {
        replies().remove(&self.0);
    }
}

/// The reply in progress for `chat_id`'s message `operation_id`, if it is that one.
fn reply_for(chat_id: &str, operation_id: &str) -> Option<Arc<ReplyControl>> {
    replies()
        .get(chat_id)
        .filter(|(operation, _)| operation == operation_id)
        .map(|(_, control)| Arc::clone(control))
}

/// `reply_status`: whether the message's reply is running and why it is waiting to be tried
/// again, if it is. `stop_reply`: stop it. Either answers for that message's reply only.
fn reply_action(action: &str, chat_id: &str, operation_id: &str) -> DispatchResult {
    let reply = reply_for(chat_id, operation_id);
    if action == "stop_reply" {
        if let Some(reply) = &reply {
            reply.stop();
        }
        return Ok(serde_json::json!({"stopped": reply.is_some()}));
    }
    let retrying = reply.as_ref().and_then(|reply| reply.waiting()).map(|reason| reason.as_str());
    Ok(serde_json::json!({"replying": reply.is_some(), "retrying": retrying}))
}

/// `handle_character_chat`: list cards and chats, open a saved chat, or start a new one; while a
/// reply runs, report whether it is waiting to be tried again, or stop it.
pub async fn handle_character_chat(ctx: &DispatchContext, params: &JsonMap) -> DispatchResult {
    let action = required(params, "action")?;
    match action.as_str() {
        "reply_status" | "stop_reply" => {
            reply_action(&action, &required(params, "chat_id")?, &required(params, "operation_id")?)
        }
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
/// provider. The reply has no deadline: it ends when the provider stops streaming or falls silent.
pub async fn handle_send_character_chat_message(ctx: &DispatchContext, params: &JsonMap) -> DispatchResult {
    let chat_id = required(params, "chat_id")?;
    let operation_id = required(params, "operation_id")?;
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
        let (chat_id, operation_id) = (chat_id.clone(), operation_id.clone());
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
            let (_in_progress, control) = InProgress::start(&chat_id, &operation_id);
            sylvia_agent::character_chat::collect_reply(provider, messages, options, &control).await.map_err(
                |error| match error.kind {
                    sylvia_provider::error::ErrorKind::Cancelled => Failure::from(CodedError::new(
                        "character_chat_stopped",
                        "You stopped the reply. Nothing was saved",
                    )),
                    _ => Failure::Provider(error),
                },
            )
        })
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn a_running_reply_shows_its_wait_and_stops_for_its_own_message_only() {
        let (in_progress, control) = InProgress::start("chat-reply-test", "message-1");
        let status = reply_action("reply_status", "chat-reply-test", "message-1").unwrap();
        assert_eq!(status, json!({"replying": true, "retrying": null}));
        // Another message's Stop (a stale page) leaves this reply alone.
        let other = reply_action("stop_reply", "chat-reply-test", "message-0").unwrap();
        assert_eq!(other, json!({"stopped": false}));
        let stopped = reply_action("stop_reply", "chat-reply-test", "message-1").unwrap();
        assert_eq!(stopped, json!({"stopped": true}));
        let provider = std::sync::Arc::new(sylvia_provider::FakeProvider::new(Vec::new(), Vec::new()));
        let reply =
            sylvia_agent::character_chat::collect_reply(provider, Vec::new(), JsonMap::new(), &control).await;
        assert_eq!(reply.unwrap_err().kind, sylvia_provider::error::ErrorKind::Cancelled);
        drop(in_progress);
        let ended = reply_action("reply_status", "chat-reply-test", "message-1").unwrap();
        assert_eq!(ended, json!({"replying": false, "retrying": null}));
    }
}
