//! The narration attempt lifecycle (start, stream, flush, bind, complete, disconnect, reconnect,
//! expire and interrupt), the interruption reads, and the turn's other owner calls: redirect,
//! manual Retry, saved receipts and the campaign ending choice.
//!
//! Every attempt lives in the owner's [`NarrationState`], keyed by `(campaign_id, attempt_id)`.
//! Each operation holds [`NarrationState::region`] across the store calls it makes, and reads and
//! writes the attempt itself under [`NarrationState::with`]. An attempt holds its campaign's work
//! from its start until it completes, is interrupted or expires. An attempt's `cancel` runs with
//! the data lock released (still inside the region), so a cancel handle that reads the narration
//! state cannot deadlock.

use super::actions::ActionError;
use super::narration::{CancelHandle, NarrationAttempt, NarrationState, Presentation};
use crate::common::rejected;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    response_blocks_text, validate_authority_identity, validate_response_blocks, CanonicalEvent,
    CanonicalEventType, CanonicalReplay, ManualRetryResult, NarrationInterruption, ProseChannel,
    RetryNarrationInput, WriterRole,
};
use sylvia_domain::session::ContentKind;
use sylvia_domain::session::{SessionContext, SessionMessageKind};
use sylvia_domain::value_ops::py_type_name;
use sylvia_domain::DomainError;
use sylvia_store::interruptions::{new_interruption_id, NarrationSegment};
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

type Key = (String, String);

/// A line the Ruleset wrote for the player in one action's result. The story shows it right after
/// that action's own card, so a roll is seen before the words that tell how it turned out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultLine {
    pub action_id: String,
    pub text: String,
}

fn conflict(message: &str) -> ActionError {
    DomainError::authority("IdempotencyConflict", message).into()
}

/// What starts a narration attempt.
pub struct NarrationStart {
    pub campaign_id: String,
    pub attempt_id: String,
    pub turn_id: String,
    pub cancel: CancelHandle,
    pub last_action_id: Option<String>,
    /// The interruption a Retry resolves.
    pub interruption_id: Option<String>,
}

/// What a closure reads of an attempt.
fn read<R>(narration: &NarrationState, key: &Key, f: impl FnOnce(&mut NarrationAttempt) -> R) -> Option<R> {
    narration
        .with(|inner| inner.attempts.iter_mut().find(|(item, _)| item == key).map(|(_, attempt)| f(attempt)))
}

fn attempt<R>(
    narration: &NarrationState,
    key: &Key,
    f: impl FnOnce(&mut NarrationAttempt) -> R,
) -> Result<R, ActionError> {
    read(narration, key, f).ok_or_else(|| rejected("Narration attempt is unavailable"))
}

fn live_attempt<R>(
    narration: &NarrationState,
    key: &Key,
    f: impl FnOnce(&mut NarrationAttempt) -> Result<R, ActionError>,
) -> Result<R, ActionError> {
    attempt(narration, key, |attempt| {
        if attempt.terminal {
            return Err(rejected("Narration attempt is terminal"));
        }
        f(attempt)
    })?
}

fn key(campaign_id: &str, attempt_id: &str) -> Key {
    (campaign_id.to_owned(), attempt_id.to_owned())
}

fn finite(now: f64, message: &str) -> Result<f64, ActionError> {
    if now.is_finite() {
        Ok(now)
    } else {
        Err(DomainError::value(message).into())
    }
}

/// Begin the campaign's work and admit one live attempt.
pub async fn start_narration_attempt(store: &StoreHandle, start: NarrationStart) -> Result<(), ActionError> {
    let _operation = store.operation()?;
    let work = super::common::campaign_work(store, &start.campaign_id).await?;
    // A failure drops `work`, finishing it.
    start_attempt(store, start, None, Some(work)).await
}

pub(crate) async fn start_attempt(
    store: &StoreHandle,
    start: NarrationStart,
    failure_interruption_id: Option<String>,
    work: Option<sylvia_store::work::CampaignWorkGuard>,
) -> Result<(), ActionError> {
    let narration = store.narration();
    if narration.disconnect_grace().is_none() {
        return Err(rejected("Narration disconnect grace was not injected"));
    }
    for (value, label) in [
        (&start.campaign_id, "Campaign identity"),
        (&start.attempt_id, "Narration attempt identity"),
        (&start.turn_id, "TURN identity"),
    ] {
        validate_authority_identity(value, label, false)?;
    }
    let snapshot = {
        let campaign_id = start.campaign_id.clone();
        store.call(move |store| store.snapshot(&campaign_id)).await?
    };
    if !snapshot.turns.iter().any(|(turn_id, _)| *turn_id == start.turn_id) {
        return Err(rejected("TURN is unavailable"));
    }
    if let Some(last_action_id) = &start.last_action_id {
        let receipt = {
            let (campaign_id, action_id) = (start.campaign_id.clone(), last_action_id.clone());
            store.call(move |store| store.action_receipt(&campaign_id, &action_id)).await?
        };
        let action = snapshot
            .actions
            .iter()
            .find(|item| item.action_id == receipt.action_id)
            .ok_or_else(|| ActionError::Store(sylvia_store::StoreError::Other("StopIteration".into())))?;
        if action.turn_id != start.turn_id {
            return Err(rejected("Stored action result belongs to another TURN"));
        }
    }
    let key = key(&start.campaign_id, &start.attempt_id);
    let _region = narration.region().await;
    narration.with(|inner| {
        let previous = inner.attempts.iter().position(|(item, _)| *item == key);
        if let Some(index) = previous {
            if !inner.attempts[index].1.terminal || start.interruption_id.is_none() {
                return Err(conflict("Narration attempt identity already exists"));
            }
        }
        if inner.attempts.iter().any(|(_, item)| item.campaign_id == start.campaign_id && !item.terminal) {
            return Err(rejected("Campaign already has live narration"));
        }
        let existing: Vec<Option<i64>> = snapshot
            .events
            .iter()
            .filter(|event| event.attempt_id.as_deref() == Some(start.attempt_id.as_str()))
            .map(|event| event.attempt_ordinal)
            .collect();
        if existing.iter().enumerate().any(|(index, ordinal)| *ordinal != Some(index as i64)) {
            return Err(rejected("Stored narration attempt chronology is invalid"));
        }
        if start.interruption_id.is_none() && !existing.is_empty() {
            return Err(conflict("Narration attempt already has canonical output"));
        }
        let ordinal = if start.interruption_id.is_some() { 0 } else { existing.len() as i64 };
        let mut attempt = NarrationAttempt::new(
            start.campaign_id.clone(),
            start.attempt_id.clone(),
            start.turn_id.clone(),
            start.cancel,
            start.last_action_id.clone(),
        );
        attempt.ordinal = ordinal;
        attempt.interruption_id = failure_interruption_id;
        attempt.retry_basis_id = start.interruption_id.clone();
        attempt.work = work;
        // A replaced key keeps its place.
        match previous {
            Some(index) => inner.attempts[index].1 = attempt,
            None => inner.attempts.push((key.clone(), attempt)),
        }
        Ok(())
    })
}

/// The presentation point at `sequence`: the campaign's revision and panels now, the panels with
/// the shot effects since `start_revision`. A failed capture leaves the player reading the panels
/// as they are rather than failing the response.
async fn capture(store: &StoreHandle, campaign_id: &str, sequence: i64, start_revision: i64) -> Presentation {
    let after = Json::from(start_revision);
    let panels = super::campaign_panels::campaign_panels(store, campaign_id, Some(&after))
        .await
        .ok()
        .map(|panels| std::sync::Arc::new(Json::from(panels)));
    let revision = panels
        .as_deref()
        .and_then(|panels| panels.get("revision"))
        .and_then(Json::as_i64)
        .unwrap_or(start_revision);
    Presentation { sequence, revision, start_revision, panels }
}

/// Show the player the live attempt's response so far: commit its buffered TALK as a
/// segment, as [`flush_narration`] does, and each of `lines` as one of its own, then move its
/// presentation point to the campaign's latest canonical event and capture the panels there.
/// Returns the canonical events the move presents, in sequence order and projected as
/// `canonical_replay` projects them.
///
/// An attempt has no point until its first call, which sets it where the campaign is and presents
/// nothing: from then on the player sees the response only as it is presented. An attempt that is
/// never presented (a Retry, the Builder) is shown as it is played, as before.
pub async fn present_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    lines: &[ResultLine],
) -> Result<Vec<CanonicalEvent>, ActionError> {
    present(store, campaign_id, attempt_id, None, lines).await
}

/// [`present_narration`] for a Game Master session: the session is given its references to what
/// the move presents before the point moves: a beat's words, then the result cards, each followed
/// by its own action's [`ResultLine`]s. The story is then never behind the panels: a read between the two sees the references
/// with the panels still where they were, never the panels moved with the story not yet given
/// what they show. Returns the presented events in that story order.
pub async fn present_narration_to_session(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    session_id: &str,
    lines: &[ResultLine],
) -> Result<Vec<CanonicalEvent>, ActionError> {
    present(store, campaign_id, attempt_id, Some(session_id), lines).await
}

/// The presented events in story order: the beat's words, then every result, each action's last
/// event followed by the lines written for it (`(sequence, action_id)` each), in their own order.
/// A line whose action presents nothing here comes last.
fn story_order(events: Vec<CanonicalEvent>, lines: &[(i64, String)]) -> Vec<CanonicalEvent> {
    let (told, events): (Vec<_>, Vec<_>) =
        events.into_iter().partition(|event| lines.iter().any(|(sequence, _)| *sequence == event.sequence));
    let (mut story, results): (Vec<_>, Vec<_>) =
        events.into_iter().partition(|event| event.event_type == CanonicalEventType::Talk);
    let mut told: Vec<(&str, CanonicalEvent)> =
        lines.iter().map(|(_, action)| action.as_str()).zip(told).collect();
    for index in 0..results.len() {
        let action = results[index].action_id.clone();
        story.push(results[index].clone());
        if results[index + 1..].iter().any(|later| later.action_id == action) {
            continue;
        }
        let (own, rest) = told.into_iter().partition(|(line, _)| Some(*line) == action.as_deref());
        story.extend(Vec::into_iter(own).map(|(_, event)| event));
        told = rest;
    }
    story.extend(told.into_iter().map(|(_, event)| event));
    story
}

async fn present(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    session_id: Option<&str>,
    lines: &[ResultLine],
) -> Result<Vec<CanonicalEvent>, ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let (buffered, previous) = live_attempt(narration, &key, |attempt| {
        if attempt.disconnect_deadline.is_some() {
            return Err(rejected("Disconnected narration cannot present"));
        }
        Ok((!attempt.buffer.is_empty(), attempt.presented.clone()))
    })?;
    if buffered {
        flush_buffer(store, &key).await?;
    }
    let mut told = Vec::with_capacity(lines.len());
    for line in lines {
        attempt(narration, &key, |attempt| {
            attempt.channel = Some(ProseChannel::Talk);
            attempt.buffer.push_str(&line.text);
        })?;
        if let Some(event) = flush_buffer(store, &key).await? {
            told.push((event.sequence, line.action_id.clone()));
        }
    }
    // The head and only the events after the attempt's point (all of them when it has none, which
    // presents nothing), without the private tool inputs.
    let (id, after) = (campaign_id.to_owned(), previous.as_ref().map_or(i64::MAX, |point| point.sequence));
    let (head, events) = store
        .call(move |store| {
            let (head, mut events) = store.campaign_events_after(&id, after)?;
            super::player_reads::project_private_records(
                store,
                &head.state.package_lock,
                &mut [],
                &mut events,
            )?;
            Ok((head, events))
        })
        .await?;
    let latest = head.last_event_sequence;
    let Some(previous) = previous else {
        let point = capture(store, campaign_id, latest, head.state.revision).await;
        attempt(narration, &key, |attempt| attempt.presented = Some(point))?;
        return Ok(Vec::new());
    };
    let mut presented: Vec<CanonicalEvent> = events;
    if let Some(session_id) = session_id.filter(|_| !presented.is_empty()) {
        // The canonical sequence itself is unchanged; only the story's order is set here.
        presented = story_order(presented, &told);
        let (session, references) = (session_id.to_owned(), presented.clone());
        store.call(move |store| store.append_canonical_references(&session, &references)).await?;
    }
    let point = capture(store, campaign_id, latest.max(previous.sequence), previous.start_revision).await;
    attempt(narration, &key, |attempt| attempt.presented = Some(point))?;
    Ok(presented)
}

/// Commit the attempt's prose as its next segment, and return its event when there was any.
async fn flush_buffer(store: &StoreHandle, key: &Key) -> Result<Option<CanonicalEvent>, ActionError> {
    let narration = store.narration();
    let segment = attempt(narration, key, |attempt| match attempt.channel {
        Some(channel) if !attempt.buffer.is_empty() => Some(NarrationSegment {
            campaign_id: attempt.campaign_id.clone(),
            turn_id: attempt.turn_id.clone(),
            attempt_id: attempt.attempt_id.clone(),
            ordinal: attempt.ordinal,
            channel,
            text: attempt.buffer.clone(),
            response_blocks: attempt.response_blocks.clone(),
        }),
        _ => {
            attempt.buffer.clear();
            None
        }
    })?;
    let Some(segment) = segment else { return Ok(None) };
    let event = store.call(move |store| store.append_narration_segment(&segment)).await?;
    attempt(narration, key, |attempt| {
        attempt.ordinal += 1;
        attempt.buffer.clear();
        attempt.response_blocks = None;
    })?;
    Ok(Some(event))
}

/// Add streamed prose to the live attempt, first committing what it streamed on another channel.
pub async fn emit_narration_token(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    channel: ProseChannel,
    token: &str,
    response_blocks: Option<&Json>,
) -> Result<(), ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let switched = live_attempt(narration, &key, |attempt| {
        if attempt.disconnect_deadline.is_some() {
            return Err(rejected("Disconnected narration cannot accept tokens"));
        }
        Ok(attempt.channel.is_some_and(|current| current != channel))
    })?;
    if switched {
        flush_buffer(store, &key).await?;
    }
    attempt(narration, &key, |attempt| {
        if attempt.response_blocks.is_some() && response_blocks.is_none() {
            return Err(rejected("Completed response blocks cannot accept more text"));
        }
        if let Some(blocks) = response_blocks {
            if channel != ProseChannel::Talk {
                return Err(rejected("Response blocks are valid only for TALK"));
            }
            let not_safe = |error: DomainError| -> ActionError {
                if error.python_class() == "ValueError" {
                    rejected("Response blocks are not player-safe")
                } else {
                    error.into()
                }
            };
            let admitted = validate_response_blocks(blocks).map_err(not_safe)?;
            let fallback =
                response_blocks_text(&Json::Array(admitted.iter().cloned().map(Json::Object).collect()))
                    .map_err(not_safe)?;
            if fallback != token {
                return Err(rejected("Response block fallback text does not match"));
            }
            if !attempt.buffer.is_empty() || attempt.response_blocks.is_some() {
                return Err(rejected("Completed response blocks cannot be streamed twice"));
            }
            attempt.response_blocks = Some(admitted);
        }
        attempt.channel = Some(channel);
        attempt.buffer.push_str(token);
        Ok(())
    })?
}

/// Commit the current safe prose buffer before a chronological tool call.
pub async fn flush_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<(), ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let buffered = live_attempt(narration, &key, |attempt| {
        if attempt.disconnect_deadline.is_some() {
            return Err(rejected("Disconnected narration cannot flush"));
        }
        Ok(!attempt.buffer.is_empty())
    })?;
    if buffered {
        flush_buffer(store, &key).await?;
    }
    Ok(())
}

/// Associate the latest committed action result of the attempt's TURN with it.
pub async fn bind_narration_action(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    action_id: &str,
) -> Result<(), ActionError> {
    let _operation = store.operation()?;
    let _region = store.narration().region().await;
    bind_in_region(store, campaign_id, attempt_id, action_id).await
}

/// [`bind_narration_action`] for a caller that already holds the narration region (a sequence's
/// execution holds it when it binds).
pub(super) async fn bind_in_region(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    action_id: &str,
) -> Result<(), ActionError> {
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let turn_id = live_attempt(narration, &key, |attempt| Ok(attempt.turn_id.clone()))?;
    let (campaign, action) = (campaign_id.to_owned(), action_id.to_owned());
    let action_turn = store
        .call(move |store| {
            let receipt = store.action_receipt(&campaign, &action)?;
            store
                .campaign_action(&campaign, &receipt.action_id)?
                .map(|item| item.turn_id)
                .ok_or_else(|| sylvia_store::StoreError::Other("StopIteration".into()))
        })
        .await?;
    if action_turn != turn_id {
        return Err(rejected("Stored action result belongs to another TURN"));
    }
    attempt(narration, &key, |attempt| attempt.last_action_id = Some(action_id.to_owned()))
}

/// Commit the attempt's last prose (or resolve the interruption a Retry answers), end it and its
/// work, and return its canonical events.
pub async fn complete_narration_attempt(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<Vec<CanonicalEvent>, ActionError> {
    let _operation = store.operation()?;
    complete_attempt(store, campaign_id, attempt_id).await
}

/// The completion for an operation that already holds the owner's operation guard (`manual_retry`).
async fn complete_attempt(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<Vec<CanonicalEvent>, ActionError> {
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let (retry_basis, talk, last_action_id, at_choice) = live_attempt(narration, &key, |attempt| {
        if attempt.disconnect_deadline.is_some() {
            return Err(rejected("Disconnected narration cannot complete"));
        }
        let talk = (attempt.channel == Some(ProseChannel::Talk) && !attempt.buffer.is_empty()).then(|| {
            NarrationSegment {
                campaign_id: attempt.campaign_id.clone(),
                turn_id: attempt.turn_id.clone(),
                attempt_id: attempt.attempt_id.clone(),
                ordinal: attempt.ordinal,
                channel: ProseChannel::Talk,
                text: attempt.buffer.clone(),
                response_blocks: attempt.response_blocks.clone(),
            }
        });
        let at_choice = NarrationSegment {
            campaign_id: attempt.campaign_id.clone(),
            turn_id: attempt.turn_id.clone(),
            attempt_id: attempt.attempt_id.clone(),
            ordinal: attempt.ordinal,
            channel: ProseChannel::Talk,
            text: String::new(),
            response_blocks: None,
        };
        Ok((attempt.retry_basis_id.clone(), talk, attempt.last_action_id.clone(), at_choice))
    })?;
    match retry_basis {
        None => {
            flush_buffer(store, &key).await?;
        }
        Some(interruption_id) => {
            // A Retry or redirected turn that stopped at a player choice (no TALK left: the loop
            // flushed its prose before the tool call) presents the choice's prompt as its TALK,
            // as the Retry's own narrator does, and resolves by it.
            let talk = match talk {
                Some(segment) => Some(segment),
                None => {
                    let campaign = campaign_id.to_owned();
                    let pending = store.call(move |store| store.pending_mechanics_action(&campaign)).await?;
                    pending
                        .filter(|pending| pending.turn_id == at_choice.turn_id)
                        .map(|pending| NarrationSegment { text: pending.choice.prompt, ..at_choice })
                }
            };
            if let Some(segment) = talk {
                store.call(move |store| store.append_retry_resolution(&interruption_id, &segment)).await?;
                attempt(narration, &key, |attempt| {
                    attempt.ordinal += 1;
                    attempt.buffer.clear();
                })?;
            } else {
                let (campaign, retry) = (campaign_id.to_owned(), attempt_id.to_owned());
                store
                    .call(move |store| {
                        let sequence =
                            last_saved_of(store, &campaign, &interruption_id, &retry, last_action_id)?;
                        store.resolve_interruption(&campaign, &interruption_id, &retry, sequence)
                    })
                    .await?;
            }
        }
    }
    // The attempt becomes terminal, then its campaign work finishes as its guard drops.
    let work = attempt(narration, &key, |attempt| {
        attempt.terminal = true;
        attempt.work.take()
    })?;
    drop(work);
    let (campaign, attempt_id) = (campaign_id.to_owned(), attempt_id.to_owned());
    Ok(store
        .call(move |store| {
            Ok(store
                .snapshot(&campaign)?
                .events
                .into_iter()
                .filter(|event| event.attempt_id.as_deref() == Some(attempt_id.as_str()))
                .collect())
        })
        .await?)
}

/// The event that ends an unfinished turn for the attempt `retry` that carried it on, when the
/// attempt has no words left to save: the unfinished turn's own last action when the attempt
/// committed nothing after it, else the attempt's last words, which the player has already read
/// (a closing scene shown before the turn's records, words before a tool call).
fn last_saved_of(
    store: &AuthorityStore,
    campaign_id: &str,
    interruption_id: &str,
    retry: &str,
    last_action_id: Option<String>,
) -> StoreResult<i64> {
    let events = store.snapshot(campaign_id)?.events;
    let rejected = |message: &str| StoreError::from(DomainError::command_rejected(message));
    let by_action = match &last_action_id {
        None => None,
        Some(action) => Some(
            events
                .iter()
                .rev()
                .find(|event| event.action_id.as_deref() == Some(action.as_str()))
                .ok_or_else(|| rejected("Retry action result is unavailable"))?,
        ),
    };
    let words = events
        .iter()
        .rev()
        .find(|event| event.attempt_id.as_deref() == Some(retry))
        .filter(|event| event.event_type == CanonicalEventType::Talk);
    let stopped_after = store.interruption(campaign_id, interruption_id)?.last_action_id;
    let last =
        if by_action.is_some() && last_action_id == stopped_after { by_action } else { words.or(by_action) };
    Ok(last.ok_or_else(|| rejected("A successful Retry must produce TALK or an action result"))?.sequence)
}

/// Start the attempt's grace, once; the deadline.
pub async fn disconnect_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    now: f64,
) -> Result<f64, ActionError> {
    let _operation = store.operation()?;
    let now = finite(now, "Disconnect time must be finite")?;
    let narration = store.narration();
    let Some(grace) = narration.disconnect_grace() else {
        return Err(rejected("Narration disconnect grace was not injected"));
    };
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    live_attempt(narration, &key, |attempt| Ok(*attempt.disconnect_deadline.get_or_insert(now + grace)))
}

/// Resume a disconnected attempt within its grace (one past it is interrupted) and replay what the
/// client has not acknowledged.
pub async fn reconnect_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    now: f64,
    acknowledged_sequence: i64,
) -> Result<CanonicalReplay, ActionError> {
    let _operation = store.operation()?;
    let now = finite(now, "Reconnect time must be finite")?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    {
        let _region = narration.region().await;
        let elapsed = live_attempt(narration, &key, |attempt| {
            Ok(match attempt.disconnect_deadline {
                Some(deadline) if now >= deadline => true,
                Some(_) => {
                    attempt.disconnect_deadline = None;
                    false
                }
                None => false,
            })
        })?;
        if elapsed {
            expire_locked(store, &key).await?;
            return Err(rejected("Narration reconnect deadline elapsed"));
        }
    }
    // A resumed client is shown what it was shown before, and the live response's beats as they
    // are presented.
    let presented = narration.presentation(campaign_id).map(|point| point.sequence);
    Ok(super::player_reads::canonical_replay_in_operation(
        store,
        narration,
        campaign_id,
        acknowledged_sequence,
        presented,
    )
    .await?)
}

/// The attempt's transport lifecycle.
pub async fn narration_attempt_status(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<String, ActionError> {
    Ok(narration_attempt_lifecycle(store, campaign_id, attempt_id).await?.0)
}

/// [`narration_attempt_status`], and whether the attempt is or ended disconnected: a grace was
/// running (a completion refuses a disconnected attempt, so one that ended so was interrupted
/// because its client went away). The stream heartbeat and reconnect answer an attempt that
/// ended while attached as ended, and keep refusing one that ended in its grace.
pub async fn narration_attempt_lifecycle(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<(String, bool), ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let _region = narration.region().await;
    attempt(narration, &key(campaign_id, attempt_id), |attempt| {
        let status = if attempt.terminal {
            if attempt.interruption_id.is_none() {
                "completed"
            } else {
                "interrupted"
            }
        } else if attempt.disconnect_deadline.is_some() {
            "disconnected"
        } else {
            "active"
        };
        (status.to_owned(), attempt.disconnect_deadline.is_some())
    })
}

/// A terminal attempt's interruption, or the refusal for one that completed.
async fn terminal_interruption(
    store: &StoreHandle,
    campaign_id: &str,
    interruption_id: Option<String>,
) -> Result<NarrationInterruption, ActionError> {
    let Some(interruption_id) = interruption_id else {
        return Err(rejected("Narration attempt completed successfully"));
    };
    let campaign = campaign_id.to_owned();
    Ok(store.call(move |store| store.interruption(&campaign, &interruption_id)).await?)
}

/// Interrupt a disconnected attempt whose grace has passed.
pub async fn expire_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
    now: f64,
) -> Result<NarrationInterruption, ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let now = finite(now, "Expiry time must be finite")?;
    let (terminal, interruption_id, deadline) = attempt(narration, &key, |attempt| {
        (attempt.terminal, attempt.interruption_id.clone(), attempt.disconnect_deadline)
    })?;
    if terminal {
        return terminal_interruption(store, campaign_id, interruption_id).await;
    }
    if deadline.is_none_or(|deadline| now < deadline) {
        return Err(rejected("Narration grace has not expired"));
    }
    expire_locked(store, &key).await
}

/// Interrupt the attempt now; its cancel runs once.
pub async fn interrupt_narration(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<NarrationInterruption, ActionError> {
    let _operation = store.operation()?;
    let narration = store.narration();
    let key = key(campaign_id, attempt_id);
    let _region = narration.region().await;
    let (terminal, interruption_id) =
        attempt(narration, &key, |attempt| (attempt.terminal, attempt.interruption_id.clone()))?;
    if terminal {
        return terminal_interruption(store, campaign_id, interruption_id).await;
    }
    expire_locked(store, &key).await
}

/// The latest action a queue bound to this attempt committed.
async fn last_attempt_commit(
    store: &StoreHandle,
    campaign_id: &str,
    attempt_id: &str,
) -> Result<Option<String>, ActionError> {
    let (campaign, attempt) = (campaign_id.to_owned(), attempt_id.to_owned());
    Ok(store
        .call(move |store| crate::action_sequences::last_attempt_commit_in_store(store, &campaign, &attempt))
        .await?)
}

/// End the attempt and its work, save its interruption and cancel it once. The caller holds the
/// region.
pub(super) async fn expire_locked(
    store: &StoreHandle,
    key: &Key,
) -> Result<NarrationInterruption, ActionError> {
    let narration = store.narration();
    let fresh = new_interruption_id()?;
    let (work, campaign_id, attempt_id) = attempt(narration, key, |attempt| {
        attempt.terminal = true;
        let work = attempt.work.take();
        attempt.buffer.clear();
        attempt.channel = None;
        if attempt.interruption_id.is_none() {
            attempt.interruption_id = Some(fresh);
        }
        (work, attempt.campaign_id.clone(), attempt.attempt_id.clone())
    })?;
    drop(work);
    if let Some(queued) = last_attempt_commit(store, &campaign_id, &attempt_id).await? {
        attempt(narration, key, |attempt| attempt.last_action_id = Some(queued))?;
    }
    let (interruption_id, turn_id, last_action_id) = attempt(narration, key, |attempt| {
        (
            attempt.interruption_id.clone().unwrap_or_default(),
            attempt.turn_id.clone(),
            attempt.last_action_id.clone(),
        )
    })?;
    let record = {
        let campaign = campaign_id.clone();
        store
            .call(move |store| {
                store.record_interruption(
                    &campaign,
                    &interruption_id,
                    &turn_id,
                    last_action_id.as_deref(),
                    &attempt_id,
                )
            })
            .await?
    };
    // The cancel handle leaves the attempt while it runs, outside the data lock.
    let cancel = attempt(narration, key, |attempt| {
        attempt.interruption_id = Some(record.interruption_id.clone());
        if attempt.cancelled {
            None
        } else {
            attempt.cancelled = true;
            Some(std::mem::replace(&mut attempt.cancel, Box::new(|| {})))
        }
    })?;
    if let Some(mut cancel) = cancel {
        cancel();
        attempt(narration, key, |attempt| attempt.cancel = cancel)?;
    }
    Ok(record)
}

/// A GM session's new guidance for a stopped narration, saved with its continuation's reservation
/// and without discarding saved results. The answer is the interruption it redirects.
pub async fn redirect_narration(
    store: &StoreHandle,
    session_id: &str,
    message_id: &str,
    content: &JsonMap,
    interruption_id: &str,
) -> Result<NarrationInterruption, ActionError> {
    let _operation = store.operation()?;
    let _work = store.session_campaign_work(session_id).await?;
    let id = session_id.to_owned();
    let context = store.call(move |store| store.session_context(&id)).await?;
    let campaign_id = match context.session.campaign_id() {
        Some(campaign_id) if context.session.role() == WriterRole::Dm => campaign_id.to_owned(),
        _ => return Err(rejected("Only a GM session can redirect campaign narration")),
    };
    let (campaign, interruption) = (campaign_id.clone(), interruption_id.to_owned());
    let interruption = store.call(move |store| store.interruption(&campaign, &interruption)).await?;
    // The player may also leave a failed turn behind new input, keeping what it saved.
    let discarded = content.get("discarded_interruption") == Some(&Json::Bool(true));
    if !discarded && !can_redirect_interruption(&interruption, &context) {
        return Err(rejected("Only stopped narration accepts replacement input"));
    }
    if !equals_optional(content.get("turn_id"), Some(interruption.turn_id.as_str())) {
        return Err(rejected("Replacement input belongs to another turn"));
    }
    let Some(Json::String(attempt_id)) = content.get("attempt_id") else {
        return Err(rejected("Replacement input requires an attempt identity"));
    };
    let kind = match content.get("kind").and_then(Json::as_str).and_then(ContentKind::parse) {
        Some(ContentKind::PlayerActionResponse) => SessionMessageKind::Evidence,
        _ => SessionMessageKind::User,
    };
    let (session_id, message_id, content, record, attempt_id) = (
        session_id.to_owned(),
        message_id.to_owned(),
        content.clone(),
        interruption.clone(),
        attempt_id.clone(),
    );
    store
        .call(move |store| {
            store.redirect_interruption(&session_id, &message_id, kind, &content, &record, &attempt_id)
        })
        .await?;
    Ok(interruption)
}

/// The narrator's stop signal when the owner refused one of its tokens: the owner's own error
/// stays with the [`RetryStream`], and [`manual_retry`] returns it if the narrator then fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitRefused {
    pub message: String,
}

/// Where a Retry's narrator emits its tokens, into the Retry's attempt.
pub struct RetryStream<'s> {
    store: &'s StoreHandle,
    campaign_id: String,
    retry_id: String,
    /// The first error the owner raised for a token.
    refused: Option<ActionError>,
}

impl RetryStream<'_> {
    /// Emit a token on the Retry's attempt.
    pub async fn emit(
        &mut self,
        channel: ProseChannel,
        token: &str,
        response_blocks: Option<&Json>,
    ) -> Result<(), EmitRefused> {
        match emit_narration_token(
            self.store,
            &self.campaign_id,
            &self.retry_id,
            channel,
            token,
            response_blocks,
        )
        .await
        {
            Ok(()) => Ok(()),
            Err(error) => {
                let message = match &error {
                    ActionError::Domain(error) => error.message().to_owned(),
                    ActionError::Store(error) => error.to_string(),
                };
                self.refused.get_or_insert(error);
                Err(EmitRefused { message })
            }
        }
    }
}

/// One manual Retry's narration.
pub trait RetryNarration: Send {
    type Error: Send;
    fn narrate<'a>(
        &'a mut self,
        input: RetryNarrationInput,
        stream: &'a mut RetryStream<'_>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), Self::Error>> + Send + 'a>>;
}

/// A manual Retry's identities and cancel handle.
pub struct ManualRetry {
    pub campaign_id: String,
    pub interruption_id: String,
    pub retry_id: String,
    pub cancel: CancelHandle,
}

/// Why a manual Retry failed: the owner's own error, or the narrator's.
#[derive(Debug)]
pub enum RetryFailure<E> {
    Owner(ActionError),
    Narrator(E),
}

impl<E> From<ActionError> for RetryFailure<E> {
    fn from(error: ActionError) -> Self {
        Self::Owner(error)
    }
}

impl<E> From<sylvia_store::StoreError> for RetryFailure<E> {
    fn from(error: sylvia_store::StoreError) -> Self {
        Self::Owner(error.into())
    }
}

/// Narrate a stopped turn's saved result again without running its mechanics, under the
/// campaign's work. An already resolved Retry is replayed. Any failure after the Retry's attempt
/// starts interrupts the attempt (if still live) before it returns.
///
/// `on_attempt_started` runs once the attempt has started, inside the same failure handling as
/// the narrator: it may await owner calls (the session loop's `admit_attempt` interrupts the
/// Retry when Stop came first) and its error ends the Retry as a narrator error would. It runs
/// holding the operation guard and the campaign's work, but not the narration region.
pub async fn manual_retry<N, S, F>(
    store: &StoreHandle,
    request: ManualRetry,
    on_attempt_started: S,
    mut narrator: N,
) -> Result<ManualRetryResult, RetryFailure<N::Error>>
where
    N: RetryNarration,
    S: FnOnce() -> F + Send,
    F: std::future::Future<Output = Result<(), N::Error>> + Send,
{
    let _operation = store.operation()?;
    let _work = super::common::campaign_work(store, &request.campaign_id).await?;
    let ManualRetry { campaign_id, interruption_id, retry_id, cancel } = request;
    let reserved = {
        let (campaign, interruption, retry) =
            (campaign_id.clone(), interruption_id.clone(), retry_id.clone());
        store.call(move |store| store.reserve_retry(&campaign, &interruption, &retry)).await?
    };
    let campaign = campaign_id.clone();
    let snapshot = store.call(move |store| store.snapshot(&campaign)).await?;
    let action_receipt = match &reserved.last_action_id {
        None => None,
        Some(action_id) => {
            let (campaign, action) = (campaign_id.clone(), action_id.clone());
            Some(store.call(move |store| store.action_receipt(&campaign, &action)).await?)
        }
    };
    let input = RetryNarrationInput {
        campaign_id: campaign_id.clone(),
        interruption_id: interruption_id.clone(),
        retry_id: retry_id.clone(),
        failed_attempt_id: reserved.failed_attempt_id.clone(),
        canonical_high_water: snapshot.events.last().map_or(0, |event| event.sequence),
        turn_id: reserved.turn_id.clone(),
        action_receipt,
    };
    if !reserved.retryable {
        let canonical = snapshot
            .events
            .into_iter()
            .filter(|event| event.attempt_id.as_deref() == Some(retry_id.as_str()))
            .collect();
        return Ok(ManualRetryResult { input, canonical, replayed: true });
    }
    let failure_interruption_id = (reserved.failed_attempt_id == retry_id).then(|| interruption_id.clone());
    start_attempt(
        store,
        NarrationStart {
            campaign_id: campaign_id.clone(),
            attempt_id: retry_id.clone(),
            turn_id: reserved.turn_id.clone(),
            cancel,
            last_action_id: reserved.last_action_id.clone(),
            interruption_id: Some(interruption_id.clone()),
        },
        failure_interruption_id,
        None,
    )
    .await?;
    let mut stream =
        RetryStream { store, campaign_id: campaign_id.clone(), retry_id: retry_id.clone(), refused: None };
    let outcome = match on_attempt_started().await {
        Err(error) => Err(RetryFailure::Narrator(error)),
        Ok(()) => match narrator.narrate(input.clone(), &mut stream).await {
            Err(error) => Err(match stream.refused.take() {
                Some(owner) => RetryFailure::Owner(owner),
                None => RetryFailure::Narrator(error),
            }),
            Ok(()) => complete_attempt(store, &campaign_id, &retry_id).await.map_err(RetryFailure::Owner),
        },
    };
    match outcome {
        Ok(canonical) => Ok(ManualRetryResult { input, canonical, replayed: false }),
        Err(failure) => {
            // Interrupt the still-live attempt, then fail. An error while interrupting replaces the
            // original.
            let narration = store.narration();
            let key = key(&campaign_id, &retry_id);
            let _region = narration.region().await;
            if !attempt(narration, &key, |attempt| attempt.terminal)? {
                expire_locked(store, &key).await?;
            }
            Err(failure)
        }
    }
}

/// Admit a real player's ending button and give its explicit OOC instruction. The choice must name
/// the session's current ending and be `continue` (only for an open-world ending) or `finish`; once
/// an ending choice is saved, only that same saved message's own choice is admitted again.
pub async fn campaign_ending_choice_text(
    store: &StoreHandle,
    session_id: &str,
    message_id: &str,
    choice: &JsonMap,
) -> Result<String, ActionError> {
    let _operation = store.operation()?;
    let _work = store.session_campaign_work(session_id).await?;
    let id = session_id.to_owned();
    let page = store.call(move |store| store.session_history_page(&id, None, 50)).await?;
    let unavailable = || rejected("This campaign ending is unavailable");
    let selected = choice.get("choice");
    let Some(ending) = page.campaign_ending else { return Err(unavailable()) };
    let mut keys: Vec<&str> = choice.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if keys != ["choice", "ending_id"] {
        return Err(unavailable());
    }
    let field = |key: &str| {
        ending
            .get(key)
            .cloned()
            .ok_or_else(|| ActionError::from(DomainError::uncaught("KeyError", format!("'{key}'"))))
    };
    if choice.get("ending_id") != Some(&field("ending_id")?) {
        return Err(unavailable());
    }
    // A list or object is never a valid choice.
    if let Some(value @ (Json::Array(_) | Json::Object(_))) = selected {
        return Err(DomainError::uncaught(
            "TypeError",
            format!("unhashable type: '{}'", py_type_name(value)),
        )
        .into());
    }
    let selected = match selected.and_then(Json::as_str) {
        Some(selected @ ("continue" | "finish")) => selected,
        _ => return Err(unavailable()),
    };
    let context = store.session_context(session_id).await?;
    let previous = context.messages.iter().find(|item| item.message_id() == message_id);
    if !field("choice")?.is_null()
        && previous.is_none_or(|previous| {
            previous.content().get("campaign_ending_choice") != Some(&Json::Object(choice.clone()))
        })
    {
        return Err(rejected("An ending choice is already saved; use OOC to change direction"));
    }
    if selected == "continue" {
        if !truthy(&field("open_world")?) {
            return Err(rejected("This ending does not support open-world continuation"));
        }
        return Ok("Continue adventuring in this world.".to_owned());
    }
    Ok("Finish the story.".to_owned())
}

/// Whether a JSON value is truthy: not null, false, zero or empty.
fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}

/// A saved Stop of the failed attempt, or a replacement accepted for its Retry before a restart.
pub fn can_redirect_interruption(interruption: &NarrationInterruption, context: &SessionContext) -> bool {
    let text = |content: &JsonMap, key: &str| content.get(key).and_then(Json::as_str).map(str::to_owned);
    interruption.retryable
        && context.messages.iter().any(|message| {
            let content = message.content();
            let stopped = message.content_kind() == Some(ContentKind::SessionAttemptTerminal)
                && content.get("attempt_id") == Some(&Json::from(interruption.failed_attempt_id.as_str()))
                && content.get("failure_category") == Some(&Json::from("user_cancelled"));
            let redirected = (message.kind() == SessionMessageKind::User
                || message.content_kind() == Some(ContentKind::PlayerActionResponse))
                && text(content, "redirect_interruption_id").as_deref()
                    == Some(interruption.interruption_id.as_str())
                && equals_optional(content.get("attempt_id"), interruption.resolving_retry_id.as_deref());
            stopped || redirected
        })
}

/// Whether `found` equals an optional text `value` (`None` matches a missing value or a JSON
/// null).
fn equals_optional(found: Option<&Json>, value: Option<&str>) -> bool {
    match (found, value) {
        (None | Some(Json::Null), None) => true,
        (Some(Json::String(found)), Some(value)) => found == value,
        _ => false,
    }
}

/// A GM session's latest open interruption, and whether new input redirects it (after a settled
/// Stop) rather than needing Retry first.
pub async fn unresolved_session_interruption(
    store: &StoreHandle,
    context: &SessionContext,
) -> Result<Option<(NarrationInterruption, bool)>, ActionError> {
    let _operation = store.operation()?;
    let Some(campaign_id) = context.session.campaign_id().map(str::to_owned) else { return Ok(None) };
    if context.session.role() != WriterRole::Dm {
        return Ok(None);
    }
    let attempts: Vec<Option<Json>> =
        context.messages.iter().map(|message| message.content().get("attempt_id").cloned()).collect();
    let unresolved: Vec<NarrationInterruption> = store
        .call(move |store| store.interruptions(&campaign_id))
        .await?
        .into_iter()
        .filter(|interruption| {
            interruption.retryable
                && attempts.iter().any(|attempt| {
                    attempt.as_ref() == Some(&Json::from(interruption.failed_attempt_id.as_str()))
                })
        })
        .collect();
    Ok(unresolved.last().map(|latest| (latest.clone(), can_redirect_interruption(latest, context))))
}

/// The one durable retry basis of a failed attempt, if it has one.
pub async fn retryable_interruption(
    store: &StoreHandle,
    campaign_id: &str,
    failed_attempt_id: &str,
) -> Result<Option<NarrationInterruption>, ActionError> {
    let _operation = store.operation()?;
    if validate_authority_identity(campaign_id, "Campaign identity", false).is_err()
        || validate_authority_identity(failed_attempt_id, "Failed narration attempt identity", false).is_err()
    {
        return Err(rejected("Narration retry identity is invalid"));
    }
    let (campaign, failed) = (campaign_id.to_owned(), failed_attempt_id.to_owned());
    let mut matches: Vec<NarrationInterruption> = store
        .call(move |store| store.interruptions(&campaign))
        .await?
        .into_iter()
        .filter(|interruption| interruption.failed_attempt_id == failed && interruption.retryable)
        .collect();
    if matches.len() > 1 {
        return Err(rejected("Narration retry chronology is ambiguous"));
    }
    Ok(matches.pop())
}

/// One durable retry basis by identity.
pub async fn narration_interruption(
    store: &StoreHandle,
    campaign_id: &str,
    interruption_id: &str,
) -> Result<NarrationInterruption, ActionError> {
    let _operation = store.operation()?;
    let (campaign, interruption) = (campaign_id.to_owned(), interruption_id.to_owned());
    Ok(store.call(move |store| store.interruption(&campaign, &interruption)).await?)
}

/// A committed result read for a redirected narration, never executed again.
pub async fn saved_action_receipt(
    store: &StoreHandle,
    campaign_id: &str,
    action_id: &str,
) -> Result<sylvia_domain::authority::ActionReceipt, ActionError> {
    let _operation = store.operation()?;
    let (campaign, action) = (campaign_id.to_owned(), action_id.to_owned());
    Ok(store.call(move |store| store.action_receipt(&campaign, &action)).await?)
}

/// Availability and correlation of the session's private thinking, never its text.
pub async fn private_provider_index(
    store: &StoreHandle,
    session_id: &str,
) -> Result<Vec<JsonMap>, ActionError> {
    let _operation = store.operation()?;
    let session = session_id.to_owned();
    Ok(store.call(move |store| store.private_provider_index(&session)).await?)
}
