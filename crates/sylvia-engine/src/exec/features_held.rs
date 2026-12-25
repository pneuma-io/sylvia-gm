//! The features a character has now, for the buttons a page shows.

use super::bridge::StateBridge;
use super::context::{Combat, NestedMode};
use super::error::ExecError;
use super::moments::{as_holder, level_held, Features, HeldBySource};
use super::tool::{build_context, ToolHost};
use crate::dice::Dice;
use crate::expr::value::Dict;
use crate::expr::ExecutionBudget;
use crate::ruleset::character_features::Feature;
use std::collections::BTreeSet;

/// The ids of the features of `kind` that `holder` has, as the records stand, asked for `tool`.
pub fn held(
    host: &dyn ToolHost,
    bridge: &mut (dyn StateBridge + 'static),
    tool: &str,
    holder: &str,
    kind: impl Fn(&Feature) -> bool,
) -> Result<BTreeSet<String>, ExecError> {
    let Some(declared) = host.features().map(Features::declared) else { return Ok(BTreeSet::new()) };
    let Some(tool) = host.tool(tool) else { return Ok(BTreeSet::new()) };
    let (budget, mut dice) = (ExecutionBudget::default(), Dice::new());
    let mut ctx = build_context(
        tool,
        &Dict::new(),
        Some(bridge),
        host,
        Combat::Bridge,
        &budget,
        &mut dice,
        None,
        None,
        NestedMode::Preflight,
    );
    as_holder(holder, Dict::new(), &mut ctx, |ctx| {
        let (mut by_source, mut ids) = (HeldBySource::new(), BTreeSet::new());
        for (id, feature) in declared.features.iter().filter(|(_, feature)| kind(feature)) {
            if level_held(declared, feature, &mut by_source, ctx)?.is_some() {
                ids.insert(id.clone());
            }
        }
        Ok(ids)
    })
}
