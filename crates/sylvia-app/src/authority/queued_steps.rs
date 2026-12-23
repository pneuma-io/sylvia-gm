//! What the steps the player has already queued leave for the next one.
//!
//! The options and the availability check take the queue's steps that haven't run. Each one's
//! declared cost is charged, in order, on a copy of the campaign the decisions read, by the same
//! plan the engine pays with; an option the campaign allows and that copy can't pay for is refused,
//! and says it is because of the queue. Nothing here simulates a step's effects:
//!
//! - after a queued step of its own, a character's measured facts (how far, what is in the way)
//!   are left to the run, since the step may move it;
//! - after a queued switch of what it holds, only costs decide, since the rest of an answer may be
//!   about what it holds now;
//! - after the turn's queued end, nothing more can be queued.

use super::direct_actions::{self, Failure, Moment};
use crate::action_sequences::ResolvedControl;
use crate::common::rejected;
use crate::package_mechanic::Seen;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::authority::CampaignSnapshot;
use sylvia_domain::json_read::python_text;
use sylvia_engine::exec::spending::Cost;
use sylvia_store::AuthorityStore;

/// The queue as the next option meets it.
pub(super) struct Queued {
    /// The campaign's records once every queued cost is taken.
    after: Seen,
    /// Each creature with a step of its own, and whether one switches what it holds.
    switches: BTreeMap<String, bool>,
    /// The queued step that ends the turn, as the player reads it.
    turn_end: Option<String>,
}

/// The queue's panel steps, resolved as the run will resolve them. A step that doesn't resolve now
/// costs nothing here; the run says why.
pub(super) fn queued(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    now: &Seen,
    steps: &[Json],
) -> Result<Queued, Failure> {
    let mut queue = Queued { after: now.clone(), switches: BTreeMap::new(), turn_end: None };
    let surfaces = direct_actions::player_surfaces(store, &snapshot.state.campaign_id)?;
    for step in steps {
        let (source, selection) = (&step["source"], &step["selection"]);
        if source["kind"] != "panel" {
            continue;
        }
        let Ok(control) = direct_actions::resolve_panel_control(store, snapshot, source, selection, true)
        else {
            continue;
        };
        if control.tool.execute.ends_turn() {
            queue.turn_end = Some(control.label.clone());
        }
        if let Some(actor) = actor_of(&control) {
            let switch = surfaces
                .iter()
                .find(|surface| surface.get("id") == Some(direct_actions::panel_of(source)))
                .is_some_and(|surface| switches(surface.get("source"), &source["action_id"]));
            *queue.switches.entry(actor).or_default() |= switch;
        }
        if let Some(checker) = &control.tool.check_player_action {
            let open = direct_actions::open_facts(&control);
            if let Some(after) = checker.paid(&control.parameters, &queue.after, &open) {
                queue.after = after;
            }
        }
    }
    Ok(queue)
}

fn actor_of(control: &ResolvedControl) -> Option<String> {
    control.parameters.get(control.actor_parameter.as_deref()?).map(python_text)
}

/// Whether a panel's equipment declares this action as one that puts a set in hand.
fn switches(source: Option<&Json>, action: &Json) -> bool {
    let sets = source.and_then(|source| source.pointer("/fields/equipment/value/sets")?.as_array());
    sets.into_iter().flatten().any(|set| [&set["switch_action"], &set["prepare_action"]].contains(&action))
}

/// [`direct_actions::decide_resolved`] with the queue's steps ahead of it.
pub(super) fn decide(
    control: ResolvedControl,
    moment: &Moment<'_>,
    open: &BTreeSet<String>,
) -> Result<Vec<Cost>, Failure> {
    let Some(queue) = &moment.queued else {
        return direct_actions::decide_resolved(control, moment, open);
    };
    if let Some(turn_end) = &queue.turn_end {
        return Err(rejected(format!("{turn_end} is already queued.")));
    }
    let Some(switched) = actor_of(&control).and_then(|actor| queue.switches.get(&actor)) else {
        return direct_actions::decide_resolved(control, moment, open);
    };
    let mut open = open.clone();
    open.extend(direct_actions::open_facts(&control));
    let now = direct_actions::decide_resolved(control.clone(), moment, &open);
    if now.is_err() && !switched {
        return now;
    }
    let Some(checker) = &control.tool.check_player_action else { return now };
    let then = checker.decide(&control.parameters, &queue.after, &open);
    match then.reason {
        Some(reason) if now.is_ok() || then.unpaid => {
            Err(rejected(format!("{} after the steps already queued.", reason.trim_end_matches('.'))))
        }
        _ => Ok(then.cost),
    }
}
