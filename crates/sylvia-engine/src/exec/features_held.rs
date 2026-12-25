//! The features a character can use now, for the buttons a page shows.

use super::bridge::StateBridge;
use super::context::{Combat, NestedMode};
use super::error::ExecError;
use super::moments::{as_holder, level_held, Features, HeldBySource};
use super::tool::{build_context, ToolHost};
use crate::dice::Dice;
use crate::expr::value::Dict;
use crate::expr::ExecutionBudget;
use std::collections::BTreeSet;

/// The ids of the features `holder` has and can use, as the records stand.
pub fn held(
    host: &dyn ToolHost,
    bridge: &mut (dyn StateBridge + 'static),
    holder: &str,
) -> Result<BTreeSet<String>, ExecError> {
    let Some(declared) = host.features().map(Features::declared) else { return Ok(BTreeSet::new()) };
    let tool = declared.uses.as_ref().and_then(|uses| host.tool(&uses.tool));
    let Some(tool) = tool else { return Ok(BTreeSet::new()) };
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
        for (id, feature) in declared.features.iter().filter(|(_, feature)| feature.used.is_some()) {
            if level_held(declared, feature, &mut by_source, ctx)?.is_some() {
                ids.insert(id.clone());
            }
        }
        Ok(ids)
    })
}
