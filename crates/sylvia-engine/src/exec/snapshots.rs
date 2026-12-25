//! A rule reads a creature from a snapshot; a step that changes one takes the snapshots again.

use super::context::ExecutionContext;
use super::error::ExecError;
use crate::expr::value::Value;

/// Reads every entity the rule has named again, and the names it knows them by.
pub(crate) fn refresh_entity_snapshots(ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let Some(bridge) = ctx.state_bridge.as_deref() else {
        return Ok(());
    };
    let ids: Vec<String> = ctx.entities.keys().cloned().collect();
    for id in ids {
        if !bridge.entity_exists(&id) {
            continue;
        }
        let snapshot = bridge.get_entity(&id)?;
        ctx.budget.given(&id);
        ctx.entities.insert(id.clone(), snapshot.clone());
        let names: Vec<String> = ctx
            .params
            .iter()
            .filter(|(name, value)| {
                ctx.extras.entity_parameter_names.contains(*name)
                    && matches!(value, Value::Str(v) if **v == *id)
                    && ctx.vars.contains_key(*name)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            ctx.budget.given(&name);
            ctx.vars.insert(name, snapshot.clone());
        }
    }
    refresh_participant_snapshots(ctx)
}

/// The same for the characters' own records.
pub(crate) fn refresh_participant_snapshots(ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let Some(bridge) = ctx.state_bridge.as_deref() else {
        return Ok(());
    };
    let names: Vec<String> = ctx.extras.participant_parameter_names.iter().cloned().collect();
    for name in names {
        let id = match ctx.params.get(&name) {
            None | Some(Value::None) => continue,
            Some(Value::Str(id)) => id.to_string(),
            Some(other) => {
                return Err(ExecError::type_error(format!("unhashable type: '{}'", other.type_name())))
            }
        };
        let snapshot = bridge.get_participant(&id)?;
        ctx.budget.given(&name);
        ctx.vars.insert(name, snapshot.clone());
        if !bridge.entity_exists(&id) {
            ctx.entities.insert(id, snapshot);
        }
    }
    Ok(())
}
