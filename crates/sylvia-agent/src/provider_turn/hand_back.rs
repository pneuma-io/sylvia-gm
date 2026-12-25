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
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};

/// The record of an engine step about to run in the open turn of a character the player controls.
const PLAYER_TURN_STEP: &str = "provider_player_turn_step";

/// The record that this reply hands the story back.
const STORY_GOES_BACK: &str = "provider_story_goes_back";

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
    let told = state.locals.pending_narration_facts.iter();
    state.progress.turns_up = turns_in(told.filter_map(whose_turn));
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
    let Some(actor) = owner.gm_turn_up(&campaign_id).await? else { return Ok(()) };
    let turns = &mut state.progress.turns_up;
    let results = &state.locals.pending_narration_facts;
    let again = if turns.last() == Some(&actor) {
        ended_and_open_again(owner, &campaign_id, results, &actor).await?
    } else {
        let again = turns.contains(&actor);
        turns.push(actor.clone());
        again
    };
    if again {
        go_back(state, turn_id, &actor, events).await?;
    }
    Ok(())
}

/// Whether the latest result ended a turn and `actor`, whose turn it was, has one open: every turn
/// between the two, the player's among them, passed inside that end.
async fn ended_and_open_again(
    owner: &dyn TurnOwner,
    campaign_id: &str,
    results: &[JsonMap],
    actor: &str,
) -> TurnResult<bool> {
    let Some(tool) = results.last().and_then(|result| result.get("tool")).and_then(Json::as_str) else {
        return Ok(false);
    };
    if !owner.turn_ends(campaign_id).await?.iter().any(|end| end == tool) {
        return Ok(false);
    }
    let open = owner.open_turn(campaign_id).await?;
    Ok(open.is_some_and(|turn| !turn.is_the_players && turn.actor_id == actor))
}

/// Whose turn a carried-out result left the play at.
fn whose_turn(result: &JsonMap) -> Option<&str> {
    result.get("current_actor_id").and_then(Json::as_str)
}

/// The turns `actors` tell of, each named once however many steps it took.
fn turns_in<'a>(actors: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut turns: Vec<String> = Vec::new();
    for actor in actors {
        if turns.last().map(String::as_str) != Some(actor) {
            turns.push(actor.to_owned());
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::turns_in;

    #[test]
    fn several_steps_of_one_turn_are_one_turn() {
        assert_eq!(turns_in(["a", "a", "b", "a", "a"].into_iter()), ["a", "b", "a"]);
        assert!(turns_in(std::iter::empty()).is_empty());
    }
}
