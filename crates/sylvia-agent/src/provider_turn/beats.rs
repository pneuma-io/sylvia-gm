//! A GM response shown in beats, as it is played (`docs/design/gm-response-beats.md`).
//!
//! The engine commits each call as it always has; what changes is when the player sees it. The
//! owner holds the response's presentation point, and the turn moves it with
//! [`ProviderEvent::Present`]:
//!
//! - **Words with what they describe.** A reply's `narrate` blocks are its beat's words: when its
//!   tool batch was all carried out they are shown as blocks (narration, speech boxes) in a `Talk`,
//!   then `Present`, so the story shows the words, then the result cards, then the panels; alone in
//!   a reply they are shown at once. A batch with a refused call shows none of them; what it
//!   committed is shown without them. A refused `narrate` beside calls that were all carried out
//!   shows those calls' results without words.
//! - **Words beside calls are the GM's own notes.** Text the model writes beside its calls
//!   outside `narrate` is never shown: Sylvia's copy keeps it, and the continuation tells the GM it
//!   was not shown. Which words reach the story is decided by the reply's structure, the way a
//!   harness keeps a model's commentary beside its tool calls apart from its answer (OpenAI
//!   Harmony's `commentary` and `final` channels, Claude Code's `SendUserMessage`), never by
//!   reading the words.
//! - **Lines the Ruleset chose.** A carried-out call whose result has narrative directives of
//!   style [`PLAYER_FACING_STYLE`] shows their text after the beat's words and before its results:
//!   the Ruleset picked the line that matches what happened (a hit, a miss), so it is shown even
//!   when another call of the reply was refused. Every other directive stays guidance for the GM,
//!   and a result without such a directive changes nothing.
//! - **What is carried out is shown.** Whatever the engine committed is presented as soon as its
//!   batch, required transition or actor decision is carried out, words or not: a monster's
//!   attack, a roll or a move reaches the player before the close, and the start of a fight shows
//!   its map with the first beat, whether that beat is words or a result.
//!
//! Only a loop that shows beats (`TurnEvents::shows_beats`, the DM run) gets them; a Retry and the
//! Builder release their response once. The close (the Campaign File disposition and the closing
//! words) is unchanged. A No Ruleset campaign commits no mechanics, so its response is released
//! whole, after `ruleless_play`'s check of the complete response.

use super::round::current_combat_state;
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

/// The narrative directive style a Ruleset gives a line written for the player, to be shown as
/// written: `narrate: {text: ..., style: player_facing}`.
pub const PLAYER_FACING_STYLE: &str = "player_facing";

/// The evidence kind of a response that ended at the player's decision with its Campaign File
/// disposition left to a later response.
pub const CAMPAIGN_FILE_DEFERRED: &str = "campaign_file_deferred";

/// Take a committed result's lines for the player out of its `narrative_directives`, in order,
/// leaving its other directives. A result without them is left as it was.
pub fn take_player_facing_lines(result: &mut Json) -> Vec<String> {
    let Some(Json::Array(directives)) = result.get_mut("narrative_directives") else { return Vec::new() };
    let player_facing =
        |directive: &Json| directive.get("style").and_then(Json::as_str) == Some(PLAYER_FACING_STYLE);
    if !directives.iter().any(player_facing) {
        return Vec::new();
    }
    let (lines, kept): (Vec<Json>, Vec<Json>) =
        std::mem::take(directives).into_iter().partition(player_facing);
    *directives = kept;
    lines
        .iter()
        .filter_map(|directive| directive.get("text").and_then(Json::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The lines the Ruleset chose for the player that are still to be shown, as paragraphs of one
/// text: shown in the same words as the beat they follow, since words shown one after another
/// read as one passage.
fn take_outcome_text(state: &mut ProviderTurnState) -> Option<String> {
    let lines = std::mem::take(&mut state.locals.outcome_lines);
    (!lines.is_empty()).then(|| lines.join("\n\n"))
}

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

/// Start the response: a response after ones that stopped or ended before their Campaign File
/// disposition is told the words they already showed (section 7 of the design), and a loop that
/// shows beats starts holding the response back. A Retry and the Builder release their response
/// once, so they only get the unsettled words. The words are read from the saved session and the
/// campaign's events, so a Stop, a restart or a compacted context loses none of them.
pub async fn begin(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let messages = &input.whole_session.as_deref().unwrap_or(&input.history).messages;
    let mut unfiled = interrupted_attempts(messages);
    unfiled.extend(deferred_attempts(messages));
    if !events.shows_beats() && unfiled.is_empty() {
        return Ok(());
    }
    let campaign_id = state.locals.campaign_id.clone();
    let snapshot = adapter.turn_owner()?.snapshot(&campaign_id).await?;
    let unsettled = unsettled_beats(messages, &unfiled, &snapshot);
    state.locals.unsettled_characters = unsettled.iter().map(|text| text.chars().count()).sum();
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
    // A fight already under way has been shown, so the activity line can name its actor.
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

/// The responses that ended at the player's decision with their Campaign File disposition left to a
/// later response.
fn deferred_attempts(messages: &[SessionMessage]) -> BTreeSet<&str> {
    messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .map(SessionMessage::content)
        .filter(|content| content.get("kind").and_then(Json::as_str) == Some(CAMPAIGN_FILE_DEFERRED))
        .filter_map(|content| content.get("activity")?.get("attempt_id")?.as_str())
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

/// The words shown from responses that stopped or ended before their Campaign File disposition,
/// after the last words of a response whose disposition succeeded (section 7 of the design): each
/// such attempt's TALK, oldest first. A disposition records the lasting truth of everything shown
/// before its close; a response without one (a Retry that only narrates) records nothing.
fn unsettled_beats(
    messages: &[SessionMessage],
    unfiled: &BTreeSet<&str>,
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
        .filter(|event| event.sequence > settled && of(event, unfiled))
        .filter_map(|event| event.safe_payload.get("text").and_then(Json::as_str))
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

/// Show the player everything committed so far, `worded` when words were shown just before it.
async fn present(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
    worded: bool,
) -> TurnResult<()> {
    events.emit(ProviderEvent::Present).await?;
    state.locals.presented = Some(current(adapter, state).await?);
    state.locals.shown_without_words = !worded;
    if !worded {
        // Something new was carried out after the closing words.
        state.locals.closing_words_shown = false;
    }
    Ok(())
}

/// After a tool batch that was all carried out: show the reply's `narrate` blocks with what its
/// calls committed, or show what they committed without words. Words beside the calls are not
/// shown.
pub async fn after_carried_out_batch(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(presented) = state.locals.presented.clone() else { return Ok(()) };
    let mut blocks = std::mem::take(&mut state.locals.beat_blocks);
    if !blocks.is_empty() {
        if let Some(text) = take_outcome_text(state) {
            blocks.push(object(vec![("kind", json!("narration")), ("text", json!(text))]));
        }
        let listed = Json::from(blocks.clone());
        let text = response_blocks_text(&listed).map_err(domain_error)?;
        events.emit(ProviderEvent::Talk { text, response_blocks: Some(blocks), response_id: None }).await?;
        // Words on their own once the GM's decisions are done are the closing scene; words beside
        // other calls describe those calls.
        state.locals.closing_words_shown =
            !state.locals.round_has_non_narrative_call && super::decisions::round_closes_the_response(state);
        return present(adapter, state, events, true).await;
    }
    if state.locals.round_has_non_narrative_call {
        state.locals.closing_words_shown = false;
    }
    if !state.locals.round_has_non_narrative_call {
        return Ok(());
    }
    if current(adapter, state).await?.sequence <= presented.sequence {
        return Ok(());
    }
    // Lines the Ruleset chose for the player are shown even when the reply had no words to show.
    let worded = match take_outcome_text(state) {
        Some(text) => {
            events.emit(ProviderEvent::Talk { text, response_blocks: None, response_id: None }).await?;
            true
        }
        None => false,
    };
    present(adapter, state, events, worded).await
}

/// Present whatever the engine committed since the player was last shown it: after a required
/// transition, an actor's decision, or a batch with a refused call (whose words stay a draft), with
/// the lines the Ruleset chose for the player first.
pub async fn show_carried_out(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(presented) = state.locals.presented.clone() else { return Ok(()) };
    if current(adapter, state).await?.sequence > presented.sequence {
        let lines = take_outcome_text(state);
        let worded = lines.is_some();
        if let Some(text) = lines {
            events.emit(ProviderEvent::Talk { text, response_blocks: None, response_id: None }).await?;
            // A Ruleset's line comes with a call carried out after any closing words.
            state.locals.closing_words_shown = false;
        }
        present(adapter, state, events, worded).await?;
    }
    Ok(())
}

/// [`show_carried_out`] after a required engine transition: the engine's own bookkeeping after a
/// GM's call (a turn's start), which neither leaves the GM's results undescribed nor describes
/// them.
pub async fn show_transition(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let without_words = state.locals.shown_without_words;
    show_carried_out(adapter, state, events).await?;
    state.locals.shown_without_words = without_words;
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
