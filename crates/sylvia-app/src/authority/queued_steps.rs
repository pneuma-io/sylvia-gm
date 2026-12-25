//! What the steps the player has already queued leave for the next one.
//!
//! The options and the availability check take the queue's steps that haven't run. Each one runs, in
//! order, on a copy of the campaign the decisions read (what the player knows of it), so what it
//! spends and what it gives (movement, another action, a resource) both count for the steps behind
//! it. Nothing is saved, and no dice are rolled:
//!
//! - a step that rolls, asks for a choice or hands the decision to someone else can't be known
//!   before it runs, so only its declared cost is taken, by the same plan the engine pays with;
//! - a move someone may react to is taken as if nobody did, so no answer tells who may;
//! - when such a step moves its creature, what a later step works out from where the creature stands
//!   is left to the run;
//! - after a queued step of its own, a character's measured facts (how far, what is in the way)
//!   are left to the run, since the step may move it;
//! - after a queued switch of what it holds, only costs decide, since the rest of an answer may be
//!   about what it holds now;
//! - after the turn's queued end, nothing more can be queued.

use super::content_reads::{admitted_on, CatalogTool};
use crate::common::{rejected, rejected_with};
use crate::package_mechanic::{PlayerActionChecker, Seen};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::json_read::python_text;
use sylvia_domain::DomainError;
use sylvia_engine::exec::spending::Cost;
use sylvia_store::catalog_reads::CatalogBasis;

/// What the player reads when the rules withdraw a tool and none of its conditions says why.
pub(super) const NOT_NOW: &str = "This action isn't available right now";

/// The queue as the next option meets it.
pub(super) struct Queued {
    /// The campaign's tools, and what its turn admits.
    basis: CatalogBasis,
    /// The campaign's records once every queued step has run, as far as that can be known.
    after: Seen,
    /// Each creature with a step of its own, and what those leave uncertain about it.
    creatures: BTreeMap<String, Uncertain>,
    /// Whether every step ran on the copy, so an answer has counted all of them.
    counted: bool,
    /// The records with the queued switches of what a creature holds run as well, once there is one:
    /// what a control behind them is called.
    held: Option<Seen>,
    /// The queued step that ends the turn, as the player reads it.
    turn_end: Option<String>,
}

/// What a creature's queued steps leave to the run.
#[derive(Debug, Clone, Copy, Default)]
struct Uncertain {
    /// A step switches what it holds.
    held: bool,
    /// A step moves it, to where can't be known yet.
    place: bool,
}

/// A step or an option, resolved: its tool, what it is called with, and who acts.
pub(super) struct Resolved<'a> {
    pub(super) tool: &'a CatalogTool,
    pub(super) parameters: &'a sylvia_base::JsonMap,
    pub(super) actor_parameter: Option<&'a str>,
    pub(super) label: &'a str,
}

impl Resolved<'_> {
    /// The creature that acts.
    pub(super) fn actor(&self) -> Option<String> {
        self.parameters.get(self.actor_parameter?).map(python_text)
    }

    /// Whether it takes its creature along a route.
    pub(super) fn moves(&self) -> bool {
        self.tool.check_player_action.as_ref().is_some_and(PlayerActionChecker::moves)
    }

    /// The records once this has run on `seen`, or `None` when that can't be known before it runs.
    pub(super) fn ran(&self, seen: &Seen) -> Option<Seen> {
        self.tool.check_player_action.as_ref()?.ran(self.parameters, seen)
    }
}

impl Queued {
    /// A queue with nothing in it yet.
    pub(super) fn empty(now: &Seen, basis: CatalogBasis) -> Self {
        Self {
            basis,
            after: now.clone(),
            creatures: BTreeMap::new(),
            counted: true,
            held: None,
            turn_end: None,
        }
    }

    /// The campaign's records behind the steps taken so far.
    pub(super) fn after(&self) -> &Seen {
        &self.after
    }

    /// The campaign's records as the names of the controls behind the queue read them.
    pub(super) fn named_from(&self) -> &Seen {
        self.held.as_ref().unwrap_or(&self.after)
    }

    pub(super) fn basis(&self) -> &CatalogBasis {
        &self.basis
    }

    /// Whether the Ruleset has `tool` to use once the steps taken so far have run: one it doesn't
    /// offer now can wait behind a step that brings it.
    pub(super) fn offers(&self, tool: &CatalogTool) -> bool {
        admitted_on(&self.basis, &self.after.state, &tool.name)
    }

    /// Whether an answer has counted every queued step, and not only what each is declared to cost.
    pub(super) fn counted(&self) -> bool {
        self.counted
    }

    /// Notes a queued step nothing is known of: it doesn't resolve now, and the run says why.
    pub(super) fn add_unknown(&mut self) {
        self.counted = false;
    }

    /// Takes one queued step: the records it leaves (`ran`), or its declared cost alone when they
    /// can't be known. `open` names the facts that aren't measured yet.
    pub(super) fn add(
        &mut self,
        step: &Resolved<'_>,
        switches: bool,
        open: &BTreeSet<String>,
        ran: Option<Seen>,
    ) {
        if step.tool.execute.ends_turn() {
            self.turn_end = Some(step.label.to_owned());
        }
        if switches || self.held.is_some() {
            self.held = step.ran(self.named_from()).or_else(|| self.held.take());
        }
        let checker = step.tool.check_player_action.as_ref();
        if let Some(actor) = step.actor() {
            let creature = self.creatures.entry(actor).or_default();
            creature.held |= switches;
            creature.place |= ran.is_none() && step.moves();
        }
        self.counted &= ran.is_some();
        let paid = || checker.and_then(|checker| checker.paid(step.parameters, &self.after, open));
        if let Some(after) = ran.or_else(paid) {
            self.after = after;
        }
    }

    /// Refuses everything behind the turn's queued end.
    pub(super) fn before_the_end<E: From<DomainError>>(&self) -> Result<(), E> {
        match &self.turn_end {
            Some(turn_end) => Err(rejected(format!("{turn_end} is already queued."))),
            None => Ok(()),
        }
    }

    /// Whether `option`'s creature has a queued step of its own.
    pub(super) fn acts_before(&self, option: &Resolved<'_>) -> bool {
        option.actor().is_some_and(|actor| self.creatures.contains_key(&actor))
    }

    /// The answer for `option` behind the queue. `now` is the campaign as it stands: a refusal it
    /// already gives keeps its words, and any other says that it comes after the queue.
    pub(super) fn decide<E: From<DomainError>>(
        &self,
        option: &Resolved<'_>,
        now: &Seen,
        open: &BTreeSet<String>,
    ) -> Result<Vec<Cost>, E> {
        let Some(checker) = &option.tool.check_player_action else { return Ok(Vec::new()) };
        let creature =
            option.actor().and_then(|actor| self.creatures.get(&actor)).copied().unwrap_or_default();
        let then = checker.decide_from(option.parameters, &self.after, open, !creature.place);
        let reason = match then.reason {
            Some(reason) => reason,
            None if self.offers(option.tool) => return Ok(then.cost),
            None => NOT_NOW.to_owned(),
        };
        let after_the_queue = || {
            Err(rejected(match reason.trim_end_matches('.') {
                whole if whole.contains(". ") => format!("After the steps already queued: {reason}"),
                one => format!("{one} after the steps already queued."),
            }))
        };
        match checker.decide_from(option.parameters, now, open, !creature.place).reason {
            None => after_the_queue(),
            Some(refused) if !creature.held && refused != reason => after_the_queue(),
            Some(refused) if !creature.held => Err(rejected_with(&refused, "player_action_unavailable")),
            Some(_) if then.unpaid => after_the_queue(),
            Some(_) => Ok(then.cost),
        }
    }
}

/// Whether a panel's equipment declares this action as one that puts a set in hand.
pub(super) fn switches(source: Option<&Json>, action: &Json) -> bool {
    let sets = source.and_then(|source| source.pointer("/fields/equipment/value/sets")?.as_array());
    sets.into_iter().flatten().any(|set| [&set["switch_action"], &set["prepare_action"]].contains(&action))
}
