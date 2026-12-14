//! A GM response shown in beats, as it is played (`docs/design/gm-response-beats.md`).
//!
//! The engine commits each call as it always has; what changes is when the player sees it. The
//! owner holds the response's presentation point, and the turn moves it with
//! [`ProviderEvent::Present`]:
//!
//! - **Words with what they describe.** A reply whose tool batch was all carried out, and which
//!   committed something, releases the words the model wrote beside its calls: `Talk` after the
//!   batch, then `Present`, so the story shows the words, then the result cards, then the panels.
//!   A batch with a refused call releases nothing; its committed calls wait for the next words.
//! - **Speech in a beat.** A reply's `narrate` blocks are its beat's words, in place of the words
//!   beside its calls: shown as blocks (narration, speech boxes) before the batch's results, or at
//!   once when the reply has no other call. A refused `narrate` beside calls that were all carried
//!   out shows those calls' results without words.
//! - **A turn ending shows what happened.** When the combat's active actor changes (a creature's
//!   or companion's turn ends) and something is still unshown, it is presented, words or not.
//!   The start of a fight stays strict: until words have been presented, an actor appearing is
//!   not a boundary, so the map waits for the lead-in.
//!
//! Only a loop that shows beats (`TurnEvents::shows_beats`, the DM run) gets them; a Retry and the
//! Builder release their response once. The close (the Campaign File disposition and the closing
//! words) is unchanged. A No Ruleset campaign commits no mechanics, so its response is released
//! whole, after `ruleless_play`'s check of the complete response.

use super::round::current_combat_state;
use super::shown_words::releasable_words;
use super::state::{PresentedPoint, ProviderTurnState};
use super::{TurnEvents, TurnResult};
use crate::json_map::object;
use crate::provider_session::campaign_file::domain_error;
use crate::provider_session::context::ProviderSessionAdapter;
use crate::provider_session::texts::gm_text;
use crate::session_loop::{ProviderEvent, SessionProviderInput};
use serde_json::json;
use std::collections::BTreeSet;
use sylvia_base::Json;
use sylvia_domain::authority::{
    response_blocks_text, CampaignSnapshot, CampaignState, CanonicalEvent, CanonicalEventType,
};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};

/// The point a campaign is at: its latest canonical sequence and the combat's active actor.
fn point_of(state: &CampaignState, sequence: i64) -> PresentedPoint {
    let combat = current_combat_state(&state.state);
    let actor = combat
        .get("active_actor")
        .or_else(|| combat.get("current_actor"))
        .and_then(Json::as_str)
        .filter(|actor| !actor.is_empty())
        .map(str::to_owned);
    PresentedPoint { sequence, actor }
}

async fn current(adapter: &ProviderSessionAdapter, state: &ProviderTurnState) -> TurnResult<PresentedPoint> {
    let campaign_id = state.locals.campaign_id.clone();
    let head = adapter.turn_owner()?.campaign_head(&campaign_id).await?;
    Ok(point_of(&head.state, head.last_event_sequence))
}

/// Start the response: a response after one that stopped before its Campaign File disposition is
/// told the words that response already showed (section 7 of the design), and a loop that shows
/// beats starts holding the response back. A Retry and the Builder release their response once,
/// so they only get the unsettled words.
pub async fn begin(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let messages = &input.whole_session.as_deref().unwrap_or(&input.history).messages;
    let interrupted = interrupted_attempts(messages);
    if !events.shows_beats() && interrupted.is_empty() {
        return Ok(());
    }
    let campaign_id = state.locals.campaign_id.clone();
    let snapshot = adapter.turn_owner()?.snapshot(&campaign_id).await?;
    let unsettled = unsettled_beats(messages, &interrupted, &snapshot);
    if !unsettled.is_empty() {
        let content = format!("{}{}", gm_text("unsettled_beats_control"), unsettled.join("\n\n"));
        state
            .locals
            .current_application_controls
            .push(object(vec![("role", json!("system")), ("content", json!(content))]));
    }
    if !events.shows_beats() {
        return Ok(());
    }
    // The owner starts holding the response back here: its first presentation shows nothing new.
    events.emit(ProviderEvent::Present).await?;
    // A fight already under way has had its lead-in, so its active actor is kept.
    state.locals.presented =
        Some(point_of(&snapshot.state, snapshot.events.last().map_or(0, |event| event.sequence)));
    Ok(())
}

/// The attempts that stopped (Stop, or a failure) before they completed.
fn interrupted_attempts(messages: &[SessionMessage]) -> BTreeSet<&str> {
    messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .map(SessionMessage::content)
        .filter(|content| {
            content.get("kind").and_then(Json::as_str) == Some("session_attempt_terminal")
                && content.get("status").and_then(Json::as_str) == Some("interrupted")
        })
        .filter_map(|content| content.get("attempt_id").and_then(Json::as_str))
        .collect()
}

/// The attempts whose Campaign File disposition succeeded (updated or unchanged), from their saved
/// tool results.
fn disposed_attempts(messages: &[SessionMessage]) -> BTreeSet<&str> {
    let settled = |row: &Json| {
        let Some(Json::String(text)) = row.get("content") else { return false };
        let Ok(result) = sylvia_base::json::loads(text) else { return false };
        matches!(
            result.get("status").and_then(Json::as_str),
            Some("campaign_file_updated" | "campaign_file_unchanged")
        )
    };
    messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .map(SessionMessage::content)
        .filter(|content| content.get("kind").and_then(Json::as_str) == Some("provider_tool_results"))
        .filter(|content| {
            content.get("results").and_then(Json::as_array).is_some_and(|rows| rows.iter().any(settled))
        })
        .filter_map(|content| content.get("activity")?.get("attempt_id")?.as_str())
        .collect()
}

/// The words shown from responses that stopped before their Campaign File disposition, after the
/// last words of a response whose disposition succeeded (section 7 of the design): each such
/// attempt's TALK, oldest first. A disposition records the lasting truth of everything shown
/// before its close; a response without one (a Retry that only narrates) records nothing.
fn unsettled_beats(
    messages: &[SessionMessage],
    interrupted: &BTreeSet<&str>,
    snapshot: &CampaignSnapshot,
) -> Vec<String> {
    let disposed = disposed_attempts(messages);
    let talk = |event: &&CanonicalEvent| event.event_type == CanonicalEventType::Talk;
    let of = |event: &CanonicalEvent, attempts: &BTreeSet<&str>| {
        event.attempt_id.as_deref().is_some_and(|attempt| attempts.contains(attempt))
    };
    let settled = snapshot
        .events
        .iter()
        .filter(talk)
        .filter(|event| of(event, &disposed))
        .map(|event| event.sequence)
        .max()
        .unwrap_or(0);
    snapshot
        .events
        .iter()
        .filter(talk)
        .filter(|event| event.sequence > settled && of(event, interrupted))
        .filter_map(|event| event.safe_payload.get("text").and_then(Json::as_str))
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

async fn present(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    events.emit(ProviderEvent::Present).await?;
    state.locals.presented = Some(current(adapter, state).await?);
    Ok(())
}

/// After a tool batch that was all carried out: release the reply's words with what its calls
/// committed. Otherwise, a turn boundary still presents what happened.
pub async fn after_carried_out_batch(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(presented) = state.locals.presented.clone() else { return Ok(()) };
    let blocks = std::mem::take(&mut state.locals.beat_blocks);
    if !blocks.is_empty() {
        let listed = Json::Array(blocks.iter().cloned().map(Json::Object).collect());
        let text = response_blocks_text(&listed).map_err(domain_error)?;
        events.emit(ProviderEvent::Talk { text, response_blocks: Some(blocks), response_id: None }).await?;
        return present(adapter, state, events).await;
    }
    if !state.locals.round_has_non_narrative_call {
        return Ok(());
    }
    let now = current(adapter, state).await?;
    if now.sequence <= presented.sequence {
        return Ok(());
    }
    match releasable_words(state) {
        Some(text) => {
            events.emit(ProviderEvent::Talk { text, response_blocks: None, response_id: None }).await?;
            present(adapter, state, events).await
        }
        None => at_turn_boundary(adapter, state, events).await,
    }
}

/// After a batch whose only refused calls were `narrate`: what the other calls committed stands
/// and is shown, without words. The GM is asked for the words again.
pub async fn after_refused_words(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(presented) = state.locals.presented.clone() else { return Ok(()) };
    let failures = &state.locals.required_tool_failures;
    if failures.is_empty()
        || !failures.iter().all(|call_id| state.locals.refused_beat_words.contains(call_id))
    {
        return at_turn_boundary(adapter, state, events).await;
    }
    if current(adapter, state).await?.sequence > presented.sequence {
        present(adapter, state, events).await?;
    }
    Ok(())
}

/// Present what happened when the combat's turn has passed to another actor (or the fight ended)
/// since the player was last shown it, and something committed is still unshown.
pub async fn at_turn_boundary(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(presented) = state.locals.presented.clone() else { return Ok(()) };
    let now = current(adapter, state).await?;
    // Before any words, a fight's start is not a boundary: the map waits for the lead-in.
    let boundary = presented.actor.is_some() && now.actor != presented.actor;
    if boundary && now.sequence > presented.sequence {
        present(adapter, state, events).await?;
    }
    Ok(())
}

/// What the activity line names while an actor's decision runs: the actor's name once the fight
/// has been shown, else nothing (the line then says the GM is deciding what happens next).
pub fn actor_label(state: &ProviderTurnState) -> Option<String> {
    let presented = state.locals.presented.as_ref()?;
    let request = state.locals.actor_request.as_ref()?;
    let shown = presented.actor.is_some() && !request.actor_name.trim().is_empty();
    Some(if shown { request.actor_name.clone() } else { String::new() })
}
