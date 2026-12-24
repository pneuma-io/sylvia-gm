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

use super::content_reads::CatalogTool;
use crate::common::rejected;
use crate::package_mechanic::Seen;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::json_read::python_text;
use sylvia_domain::DomainError;
use sylvia_engine::exec::spending::Cost;

/// The queue as the next option meets it.
pub(super) struct Queued {
    /// The campaign's records once every queued cost is taken.
    after: Seen,
    /// Each creature with a step of its own, and whether one switches what it holds.
    switches: BTreeMap<String, bool>,
    /// The queued step that ends the turn, as the player reads it.
    turn_end: Option<String>,
}

/// A step or an option, resolved: its tool, what it is called with, and who acts.
pub(super) struct Resolved<'a> {
    pub(super) tool: &'a CatalogTool,
    pub(super) parameters: &'a sylvia_base::JsonMap,
    pub(super) actor_parameter: Option<&'a str>,
    pub(super) label: &'a str,
}

impl Resolved<'_> {
    fn actor(&self) -> Option<String> {
        self.parameters.get(self.actor_parameter?).map(python_text)
    }
}

impl Queued {
    /// A queue with nothing in it yet.
    pub(super) fn empty(now: &Seen) -> Self {
        Self { after: now.clone(), switches: BTreeMap::new(), turn_end: None }
    }

    /// Takes one queued step's cost. `open` names the facts that aren't measured yet.
    pub(super) fn add(&mut self, step: &Resolved<'_>, switches: bool, open: &BTreeSet<String>) {
        if step.tool.execute.ends_turn() {
            self.turn_end = Some(step.label.to_owned());
        }
        if let Some(actor) = step.actor() {
            *self.switches.entry(actor).or_default() |= switches;
        }
        if let Some(checker) = &step.tool.check_player_action {
            if let Some(after) = checker.paid(step.parameters, &self.after, open) {
                self.after = after;
            }
        }
    }

    /// The answer for `option` with the queue ahead of it. `decide` answers it as the campaign
    /// stands, given the facts to leave open; `measured` names the option's own.
    pub(super) fn decide<E: From<DomainError>>(
        &self,
        option: &Resolved<'_>,
        open: &BTreeSet<String>,
        measured: BTreeSet<String>,
        decide: impl FnOnce(&BTreeSet<String>) -> Result<Vec<Cost>, E>,
    ) -> Result<Vec<Cost>, E> {
        if let Some(turn_end) = &self.turn_end {
            return Err(rejected(format!("{turn_end} is already queued.")));
        }
        let Some(switched) = option.actor().and_then(|actor| self.switches.get(&actor)) else {
            return decide(open);
        };
        let mut open = open.clone();
        open.extend(measured);
        let now = decide(&open);
        if now.is_err() && !switched {
            return now;
        }
        let Some(checker) = &option.tool.check_player_action else { return now };
        let then = checker.decide(option.parameters, &self.after, &open);
        match then.reason {
            Some(reason) if now.is_ok() || then.unpaid => {
                Err(rejected(format!("{} after the steps already queued.", reason.trim_end_matches('.'))))
            }
            _ => Ok(then.cost),
        }
    }
}

/// Whether a panel's equipment declares this action as one that puts a set in hand.
pub(super) fn switches(source: Option<&Json>, action: &Json) -> bool {
    let sets = source.and_then(|source| source.pointer("/fields/equipment/value/sets")?.as_array());
    sets.into_iter().flatten().any(|set| [&set["switch_action"], &set["prepare_action"]].contains(&action))
}
