//! What the page shows of a stopped or failed reply that waits for Retry: whether new words may take
//! its place, whether it had already changed the game, and why it asks the player.
//!
//! The page asks this at every change while the reply waits, and all of it was saved with the reply's
//! input or after it. So the chat is read from its end back to that input ([`ChatEnd`]).

use super::actions::ActionError;
use super::narration_attempts::can_redirect_interruption;
use std::collections::BTreeSet;
use sylvia_base::Json;
use sylvia_domain::authority::{ActionStatus, CampaignContinuityView, NarrationInterruption};
use sylvia_domain::session::{ContentKind, SessionMessage, SessionMessageKind};
use sylvia_store::chat_end::{ChatEnd, Wanted};
use sylvia_store::{AuthorityStore, StoreResult};

/// The inputs replies answer, how attempts ended, and the actions a reply is known to have made.
const WANTED: Wanted<'_> = Wanted {
    kinds: &["user", "canonical_reference"],
    evidence: &[
        "campaign_start",
        "player_action_response",
        "session_attempt_terminal",
        "provider_mechanics_action_contract",
    ],
};

pub(super) struct WaitingReply {
    pub(super) can_redirect: bool,
    pub(super) saved_changes: bool,
    /// The mistake it stopped on to ask the player, when that is why it stopped.
    pub(super) needs_player: Option<Json>,
}

pub(super) fn waiting_reply(
    store: &AuthorityStore,
    campaign_id: &str,
    continuity: &CampaignContinuityView,
    interruption: &NarrationInterruption,
) -> Result<WaitingReply, ActionError> {
    let chats = chats_since_input(store, campaign_id, interruption)?;
    let ended = chats.iter().find_map(|chat| terminal(chat.messages(), interruption));
    let asks = ended.map(SessionMessage::content).filter(|ended| {
        ended.get("failure_category").and_then(Json::as_str) == Some("provider_turn_needs_player")
    });
    Ok(WaitingReply {
        can_redirect: chats.iter().any(|chat| can_redirect_interruption(interruption, chat.messages())),
        saved_changes: saved_changes(store, campaign_id, continuity, interruption, &chats)?,
        needs_player: asks.map(|ended| ended.get("mistake").cloned().unwrap_or(Json::Null)),
    })
}

/// The chat this reply is in, from its beginning on. When no chat shows that, every chat, whole.
fn chats_since_input(
    store: &AuthorityStore,
    campaign_id: &str,
    interruption: &NarrationInterruption,
) -> StoreResult<Vec<ChatEnd>> {
    let mut chats = store.chat_ends(campaign_id)?;
    for index in 0..chats.len() {
        loop {
            if holds_reply(store, &chats[index], interruption)? {
                return Ok(vec![chats.swap_remove(index)]);
            }
            if chats[index].is_whole() {
                break;
            }
            store.read_back(&mut chats[index], WANTED)?;
        }
    }
    Ok(chats)
}

/// Whether the chat has been read back to the reply's beginning: its input, or the message its end
/// names, which is the first the attempt saved.
fn holds_reply(
    store: &AuthorityStore,
    chat: &ChatEnd,
    interruption: &NarrationInterruption,
) -> StoreResult<bool> {
    if input(chat.messages(), interruption).is_some() {
        return Ok(true);
    }
    match named_by_end(chat.messages(), interruption) {
        Some(first) => store.is_read(chat, first),
        None => Ok(false),
    }
}

/// How the reply's attempt ended.
fn terminal<'a>(
    messages: &'a [SessionMessage],
    interruption: &NarrationInterruption,
) -> Option<&'a SessionMessage> {
    messages.iter().find(|message| {
        message.content_kind() == Some(ContentKind::SessionAttemptTerminal)
            && is_attempt(message, interruption)
    })
}

fn is_attempt(message: &SessionMessage, interruption: &NarrationInterruption) -> bool {
    message.content().get("attempt_id").and_then(Json::as_str)
        == Some(interruption.failed_attempt_id.as_str())
}

fn named_by_end<'a>(messages: &'a [SessionMessage], interruption: &NarrationInterruption) -> Option<&'a str> {
    terminal(messages, interruption)?.content().get("message_id")?.as_str()
}

/// The input the reply answers: the attempt's own, or the one its end names.
fn input<'a>(
    messages: &'a [SessionMessage],
    interruption: &NarrationInterruption,
) -> Option<&'a SessionMessage> {
    let named = named_by_end(messages, interruption);
    messages.iter().find(|message| {
        let input = message.kind() == SessionMessageKind::User
            || matches!(
                message.content_kind(),
                Some(ContentKind::CampaignStart | ContentKind::PlayerActionResponse)
            );
        input && (is_attempt(message, interruption) || named == Some(message.message_id()))
    })
}

/// Whether the reply already committed an action of its own (not a failed one, not an earlier
/// input's), or a change to the Campaign File.
fn saved_changes(
    store: &AuthorityStore,
    campaign_id: &str,
    continuity: &CampaignContinuityView,
    interruption: &NarrationInterruption,
    chats: &[ChatEnd],
) -> Result<bool, ActionError> {
    let mut action_ids: BTreeSet<String> = interruption.last_action_id.iter().cloned().collect();
    for messages in chats.iter().map(ChatEnd::messages) {
        let Some(basis) = input(messages, interruption) else { continue };
        let mut told = continuity.records.iter().flat_map(|record| &record.basis_message_ids);
        if told.any(|message_id| message_id == basis.message_id()) {
            return Ok(true);
        }
        let start_of = |message: &SessionMessage| {
            message.content().get("canonical_start_sequence").and_then(Json::as_i64)
        };
        let next = messages.iter().find(|message| {
            message.sequence() > basis.sequence()
                && (message.kind() == SessionMessageKind::User
                    || message.content_kind() == Some(ContentKind::PlayerActionResponse))
        });
        if let Some(start) = start_of(basis) {
            let through = next.and_then(start_of);
            let turn_id = &interruption.turn_id;
            action_ids.extend(store.actions_of_turn_between(campaign_id, turn_id, start, through)?);
        }
        let stop = next.map_or(i64::MAX, SessionMessage::sequence);
        let shown: BTreeSet<i64> = messages
            .iter()
            .filter(|message| basis.sequence() < message.sequence() && message.sequence() < stop)
            .filter_map(SessionMessage::canonical_sequence)
            .collect();
        action_ids.extend(store.actions_at(campaign_id, &shown)?);
        action_ids.extend(messages.iter().filter_map(|message| {
            let content = message.content();
            let of_reply = message.content_kind() == Some(ContentKind::ProviderMechanicsActionContract)
                && content.get("basis_message_id").and_then(Json::as_str) == Some(basis.message_id());
            content.get("action_id").and_then(Json::as_str).filter(|_| of_reply).map(str::to_owned)
        }));
    }
    let ids: Vec<&str> = action_ids.iter().map(String::as_str).collect();
    Ok(store.actions_of(campaign_id, &ids)?.iter().any(|action| action.status == ActionStatus::Committed))
}
