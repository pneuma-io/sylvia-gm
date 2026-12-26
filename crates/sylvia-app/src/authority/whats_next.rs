//! What the player can do next, where the story leaves them without a turn of their own to take.
//!
//! - **Out of play.** Every character the player controls is out of play by the Ruleset's own word
//!   (`model_decision_boundary.out_of_play`): the page says so by name and in the Ruleset's words, and
//!   what still works.
//! - **The next turn waits.** The latest reply handed the story back before another turn began
//!   (`sylvia-agent`'s `hand_back`), and the player hasn't had their say since.
//!
//! Both are read from what is saved, so they are the same after a restart. The first comes before
//! the second: a player with nobody left in play isn't asked to let a turn begin.

use crate::decision_scope::players_out_of_play;
use sylvia_base::JsonMap;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// `{kind: "out_of_play", names, says}` or `{kind: "next_turn"}`; `None` when the page has nothing to say.
pub async fn whats_next(
    store: &StoreHandle,
    session_id: &str,
    campaign_id: &str,
) -> StoreResult<Option<JsonMap>> {
    let _operation = store.operation()?;
    let (session, campaign) = (session_id.to_owned(), campaign_id.to_owned());
    store.call(move |store| on(store, &session, &campaign)).await
}

fn on(store: &AuthorityStore, session_id: &str, campaign_id: &str) -> StoreResult<Option<JsonMap>> {
    let state = store.campaign_head(campaign_id)?.state;
    let mut next = JsonMap::new();
    if let Some(declared) = super::content_reads::decision_scope_declaration(store, &state)? {
        let names = players_out_of_play(&state, &declared);
        if !names.is_empty() {
            let form = if names.len() == 1 { "one" } else { "several" };
            next.insert("kind".into(), "out_of_play".into());
            next.insert("says".into(), declared["out_of_play"]["says"][form].clone());
            next.insert("names".into(), names.into());
            return Ok(Some(next));
        }
    }
    if store.story_went_back(session_id)? {
        next.insert("kind".into(), "next_turn".into());
        return Ok(Some(next));
    }
    Ok(None)
}
