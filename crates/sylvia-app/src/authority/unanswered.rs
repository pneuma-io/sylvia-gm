//! The player's saved actions that no reply has answered yet.
//!
//! They are the actions since the last ordinary Game Master narration that no response request has
//! taken. A saved response's own words don't end that stretch, so the narration is looked back over
//! until one is ordinary. The panels ask this after every change, so each chat is read from its end
//! back, and only as far as that takes ([`ChatEnd`]).

use crate::action_sequences;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::{ContentKind, SessionMessage, SessionMessageKind};
use sylvia_store::chat_end::{ChatEnd, Wanted};
use sylvia_store::{AuthorityStore, StoreResult};

/// What a reply answers, what names its attempt, and the queues.
const WANTED: Wanted<'_> = Wanted {
    kinds: &["user"],
    evidence: &[
        "campaign_start",
        "player_action_response",
        "player_action_response_retry",
        "gm_turn_activity",
        "session_attempt_terminal",
        "action_sequence",
    ],
};

/// The actions since the last ordinary narration, and the ones a response was requested for.
pub(super) struct Recent {
    pub(super) actions: Vec<String>,
    pub(super) reserved: BTreeSet<String>,
}

impl Recent {
    /// The actions no response was requested for.
    pub(super) fn unanswered(&self) -> Vec<&str> {
        let open = self.actions.iter().filter(|action_id| !self.reserved.contains(*action_id));
        open.map(String::as_str).collect()
    }
}

pub(super) fn recent_actions(store: &AuthorityStore, campaign_id: &str) -> StoreResult<Recent> {
    let mut chats = store.chat_ends(campaign_id)?;
    let since = last_ordinary_narration(store, campaign_id, &mut chats)?;
    let actions = store.actions_since(campaign_id, since)?;
    let mut reserved = BTreeSet::new();
    if !actions.is_empty() {
        for chat in &mut chats {
            while !chat.is_whole() && !reaches(chat.messages(), since) {
                store.read_back(chat, WANTED)?;
            }
            reserved.extend(requested_actions(store, campaign_id, chat.messages())?);
        }
    }
    Ok(Recent { actions, reserved })
}

/// Whether a response was ever requested for this action. This reads every request there is, so it
/// is only for the words of a refusal.
pub(super) fn was_requested(store: &AuthorityStore, campaign_id: &str, action_id: &str) -> StoreResult<bool> {
    let contexts =
        store.campaign_session_contexts(campaign_id, &["player_action_response", "action_sequence"])?;
    for context in &contexts {
        if requested_actions(store, campaign_id, &context.messages)?.contains(action_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The sequence of the last narration that isn't a saved response's, 0 before the first.
fn last_ordinary_narration(
    store: &AuthorityStore,
    campaign_id: &str,
    chats: &mut [ChatEnd],
) -> StoreResult<i64> {
    loop {
        let mut responses = BTreeSet::new();
        for chat in &*chats {
            responses.extend(response_attempts(chat.messages())?);
        }
        let Some((sequence, attempt)) = store.last_talk_outside(campaign_id, &responses)? else {
            return Ok(0);
        };
        let ordinary = attempt
            .is_none_or(|attempt| chats.iter().any(|chat| knows_input_of(chat.messages(), &attempt)))
            || chats.iter().all(ChatEnd::is_whole);
        if ordinary {
            return Ok(sequence);
        }
        for chat in chats.iter_mut().filter(|chat| !chat.is_whole()) {
            store.read_back(chat, WANTED)?;
        }
    }
}

fn is_input(message: &SessionMessage) -> bool {
    message.kind() == SessionMessageKind::User
        || matches!(
            message.content_kind(),
            Some(ContentKind::CampaignStart | ContentKind::PlayerActionResponse)
        )
}

fn text<'a>(message: &'a SessionMessage, key: &str) -> Option<&'a str> {
    message.content().get(key).and_then(Json::as_str)
}

/// Whether the input this attempt answers is among the messages. Whatever makes the attempt a
/// response is saved with that input or after it.
fn knows_input_of(messages: &[SessionMessage], attempt: &str) -> bool {
    messages.iter().filter(|message| text(message, "attempt_id") == Some(attempt)).any(|message| {
        let basis = text(message, "basis_message_id").or_else(|| text(message, "message_id"));
        is_input(message)
            || basis.is_some_and(|basis| messages.iter().any(|other| other.message_id() == basis))
    })
}

/// Whether the messages go back to an input from before this sequence. New words after a stopped
/// reply carry the start of the input they replace, so they show nothing.
fn reaches(messages: &[SessionMessage], sequence: i64) -> bool {
    messages.iter().filter(|message| is_input(message)).any(|message| {
        let content = message.content();
        content.get("redirect_interruption_id").is_none_or(Json::is_null)
            && content
                .get("canonical_start_sequence")
                .and_then(Json::as_i64)
                .is_some_and(|start| start <= sequence)
    })
}

fn requests(messages: &[SessionMessage]) -> impl Iterator<Item = &SessionMessage> {
    messages.iter().filter(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message.content_kind() == Some(ContentKind::PlayerActionResponse)
    })
}

/// The saved response batch's actions: its explicit `player_action_ids`, else the response window
/// up to its `canonical_start_sequence`, else its one `player_action_id`.
pub(super) fn response_action_ids(
    store: &AuthorityStore,
    campaign_id: &str,
    basis: &JsonMap,
) -> StoreResult<Vec<String>> {
    if let Some(Json::Array(identities)) = basis.get("player_action_ids") {
        return Ok(identities.iter().filter_map(|key| key.as_str().map(str::to_owned)).collect());
    }
    // `isinstance(boundary, int)`: a boolean is an integer too.
    let boundary = match basis.get("canonical_start_sequence") {
        Some(Json::Bool(flag)) => Some(i64::from(*flag)),
        Some(Json::Number(number)) => number.as_i64(),
        _ => None,
    };
    if let Some(boundary) = boundary {
        return store.response_window_actions(campaign_id, &[], Some(boundary));
    }
    Ok(match basis.get("player_action_id") {
        Some(Json::String(key)) => vec![key.clone()],
        _ => Vec::new(),
    })
}

/// The actions the chat's response requests and bound queues answer.
fn requested_actions(
    store: &AuthorityStore,
    campaign_id: &str,
    messages: &[SessionMessage],
) -> StoreResult<BTreeSet<String>> {
    let mut actions = action_sequences::bound_actions(store, messages)?;
    for request in requests(messages) {
        actions.extend(response_action_ids(store, campaign_id, request.content())?);
    }
    Ok(actions)
}

/// The narration attempts that are those responses: each request's and bound queue's own, and the
/// retries and turn activity that name one of them.
fn response_attempts(messages: &[SessionMessage]) -> StoreResult<BTreeSet<String>> {
    let (mut attempts, mut bases) = action_sequences::bound_attempts(messages)?;
    for request in requests(messages) {
        attempts.extend(text(request, "attempt_id").map(str::to_owned));
        bases.insert(request.message_id().to_owned());
    }
    let follows = messages.iter().filter(|message| {
        message.kind() == SessionMessageKind::Evidence
            && matches!(
                message.content_kind(),
                Some(ContentKind::PlayerActionResponseRetry | ContentKind::GmTurnActivity)
            )
            && text(message, "basis_message_id").is_some_and(|basis| bases.contains(basis))
    });
    attempts.extend(follows.filter_map(|message| text(message, "attempt_id")).map(str::to_owned));
    Ok(attempts)
}
