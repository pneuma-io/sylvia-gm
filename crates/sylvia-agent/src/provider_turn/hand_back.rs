//! When a reply hands the story back to the player before another turn begins.
//!
//! The engine carries out what the Ruleset does by itself between two turns, and a GM-controlled
//! actor's turns follow one another without the player. A reply that reaches the player's own turn
//! stops there. Two things would let it run on past the player, so it stops there too:
//!
//! - **A turn the rules passed.** The engine's own step closed the open turn of a character the
//!   player controls, so the player had no decision in it.
//! - **A second turn.** The same GM-controlled actor's turn has come up twice since the player last
//!   had a say: no turn in the round is the player's, or the Ruleset passed the player's turn inside
//!   the end of another's.
//!
//! The reply then tells what happened and ends as it does at the player's own turn, and the next
//! turn begins in the reply to what the player writes.
//!
//! Both are counted from the player's last message or press, and read from what is saved: a step
//! taken in the player's open turn leaves a record before it runs, every carried-out result names
//! whose turn it was, and the reply records that the story goes back. So a Retry, or a reply that
//! carries on from another, stops where the first one did.

use super::state::ProviderTurnState;
use super::{TurnEvents, TurnResult};
use crate::json_map::object;
use crate::owner_port::TurnOwner;
use crate::provider_session::context::ProviderSessionAdapter;
use crate::session_loop::{ProviderEvent, SessionProviderInput};
use serde_json::json;
use sylvia_app::authority::turn_end::TurnUp;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};

/// The record of an engine step about to run in the open turn of a character the player controls.
const PLAYER_TURN_STEP: &str = "provider_player_turn_step";

/// The record that this reply hands the story back.
const STORY_GOES_BACK: &str = "provider_story_goes_back";

/// A GM-controlled actor's turn that has come up since the player last had a say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotedTurn {
    actor: String,
    /// The round it is in, where the engine keeps the order and it was seen live.
    round: Option<i64>,
    /// How many results the reply had when it came up: what ends it comes after them.
    results: usize,
}

/// Before an engine step: whose open turn it runs in, when that is a character the player controls.
pub async fn before_step(
    adapter: &ProviderSessionAdapter,
    state: &ProviderTurnState,
    turn_id: &str,
    action_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<Option<String>> {
    let open = adapter.turn_owner()?.open_turn(&state.locals.campaign_id).await?;
    let Some(actor) = open.filter(|turn| turn.is_the_players).map(|turn| turn.actor_id) else {
        return Ok(None);
    };
    let payload = object(vec![
        ("kind", json!(PLAYER_TURN_STEP)),
        ("turn_id", json!(turn_id)),
        ("basis_message_id", json!(state.locals.basis_message_id)),
        ("action_id", json!(action_id)),
        ("actor_id", json!(actor)),
    ]);
    let message_id = format!("{action_id}-player-turn-step");
    events.emit(ProviderEvent::Evidence { message_id, payload }).await?;
    Ok(Some(actor))
}

/// After an engine step that ran in `actor`'s open turn: the story goes back to the player when
/// that turn has closed.
pub async fn after_step(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    turn_id: &str,
    actor: Option<String>,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(actor) = actor else { return Ok(()) };
    let open = adapter.turn_owner()?.open_turn(&state.locals.campaign_id).await?;
    if open.is_some_and(|turn| turn.is_the_players && turn.actor_id == actor) {
        return Ok(());
    }
    go_back(state, turn_id, &actor, events).await
}

/// No further turn begins in this reply, nor in a Retry of it: `actor`'s turn is why.
async fn go_back(
    state: &mut ProviderTurnState,
    turn_id: &str,
    actor: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    if state.progress.story_goes_back {
        return Ok(());
    }
    state.progress.story_goes_back = true;
    let payload = object(vec![
        ("kind", json!(STORY_GOES_BACK)),
        ("turn_id", json!(turn_id)),
        ("basis_message_id", json!(state.locals.basis_message_id)),
        ("actor_id", json!(actor)),
    ]);
    let message_id = format!("{}-story-goes-back", state.locals.inference_id);
    events.emit(ProviderEvent::Evidence { message_id, payload }).await
}

/// A reply picked up again: whether a saved step closed the player's turn since the player last had
/// a say.
pub async fn restore(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    // A Retry is given a shortened history without the records of the reply it repeats.
    let messages = &input.whole_session.as_deref().unwrap_or(&input.history).messages;
    // The turns that reply's saved results tell of.
    state.progress.turns_up = turns_in(state.locals.pending_narration_facts.iter().map(whose_turn));
    let basis = state.locals.basis_message_id.as_deref();
    let Some(start) = messages.iter().position(|message| Some(message.message_id()) == basis) else {
        return Ok(());
    };
    let kind = |message: &SessionMessage, kind: &str| {
        message.kind() == SessionMessageKind::Evidence
            && message.content().get("kind").and_then(Json::as_str) == Some(kind)
    };
    if messages[start..].iter().any(|message| kind(message, STORY_GOES_BACK)) {
        state.progress.story_goes_back = true;
        return Ok(());
    }
    let text = |message: &SessionMessage, key: &str| {
        message.content().get(key).and_then(Json::as_str).map(str::to_owned)
    };
    let actor = messages[start..]
        .iter()
        .filter(|message| kind(message, PLAYER_TURN_STEP))
        .filter(|message| {
            text(message, "action_id").is_some_and(|id| state.locals.committed_action_ids.contains(&id))
        })
        .filter_map(|message| text(message, "actor_id"))
        .next_back();
    after_step(adapter, state, turn_id, actor, events).await
}

/// Before the next step: whether a GM-controlled actor's turn has come up again with no say for
/// the player since its last one.
///
/// An actor has one turn a round, so where the engine keeps the order it is a second turn only in
/// another round: a turn that goes on after another creature acted inside it is the same one.
/// Elsewhere it is a second turn only once a turn end has been carried out since the actor's turn was
/// noted, which reading, telling or a refused call never does.
pub async fn check_second_turn(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    if state.progress.story_goes_back {
        return Ok(());
    }
    let owner = adapter.turn_owner()?;
    let campaign_id = state.locals.campaign_id.clone();
    let Some(TurnUp { actor_id, round }) = owner.gm_turn_up(&campaign_id).await? else { return Ok(()) };
    let results = &state.locals.pending_narration_facts;
    let turns = &state.progress.turns_up;
    let goes_on = turns.last().is_some_and(|turn| turn.actor == actor_id);
    let again = match turns.iter().rfind(|turn| turn.actor == actor_id) {
        None => false,
        Some(NotedTurn { round: Some(before), .. }) if round.is_some() => round != Some(*before),
        Some(noted) => {
            let since = results.get(noted.results..).unwrap_or_default();
            came_round(owner, &campaign_id, since, &actor_id, goes_on).await?
        }
    };
    if again {
        return go_back(state, turn_id, &actor_id, events).await;
    }
    if !goes_on {
        let results = results.len();
        state.progress.turns_up.push(NotedTurn { actor: actor_id, round, results });
    }
    Ok(())
}

/// Whether `actor`'s turn is a second one, by the results `since` its first came up. When it is also
/// the last turn noted (`goes_on`), it is a second one only if it is open: every turn between the
/// two, the player's among them, passed inside the end of the first.
async fn came_round(
    owner: &dyn TurnOwner,
    campaign_id: &str,
    since: &[JsonMap],
    actor: &str,
    goes_on: bool,
) -> TurnResult<bool> {
    let ends = owner.turn_ends(campaign_id).await?;
    if ends.is_empty() {
        return Ok(!goes_on);
    }
    let tool = |result: &JsonMap| result.get("tool").and_then(Json::as_str).map(str::to_owned);
    if !since.iter().filter_map(tool).any(|tool| ends.contains(&tool)) {
        return Ok(false);
    }
    if !goes_on {
        return Ok(true);
    }
    let open = owner.open_turn(campaign_id).await?;
    Ok(open.is_some_and(|turn| !turn.is_the_players && turn.actor_id == actor))
}

/// Whose turn a carried-out result left the play at.
fn whose_turn(result: &JsonMap) -> Option<&str> {
    result.get("current_actor_id").and_then(Json::as_str)
}

/// The turns a reply's results tell of, by whose turn each left the play at. Each is noted once
/// however many steps it took, with the results up to the one that began it.
fn turns_in<'a>(actors: impl Iterator<Item = Option<&'a str>>) -> Vec<NotedTurn> {
    let mut turns: Vec<NotedTurn> = Vec::new();
    for (index, actor) in actors.enumerate() {
        let Some(actor) = actor else { continue };
        if turns.last().is_none_or(|turn| turn.actor != actor) {
            turns.push(NotedTurn { actor: actor.to_owned(), round: None, results: index + 1 });
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::turns_in;

    #[test]
    fn several_steps_of_one_turn_are_one_turn() {
        let told = [Some("a"), None, Some("a"), Some("b"), Some("a"), Some("a")];
        let turns = turns_in(told.into_iter()).into_iter().map(|turn| (turn.actor, turn.results));
        assert_eq!(turns.collect::<Vec<_>>(), [("a".into(), 1), ("b".into(), 4), ("a".into(), 5)]);
        assert!(turns_in(std::iter::empty()).is_empty());
    }
}
