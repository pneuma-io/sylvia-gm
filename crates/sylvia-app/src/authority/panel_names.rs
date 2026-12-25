//! The names the panels show for a Ruleset's own ids. A Ruleset declares them by kind in a panel's
//! source (`ruleset_check::rules_panel_names`), mostly as the path of a table in its definitions;
//! here each path becomes the table's names, so the page shows what the rules call a thing and
//! never makes a name of its id.

use super::actions::ActionError;
use super::content_reads::{catalog_on, CatalogTool};
use crate::package_mechanic::{ControlNames, PlayerActionChecker};
use crate::ruleset_check::rules_panel_names::{declared_names, worked_out, DeclaredNames, PANEL_NAMES};
use sylvia_base::{Json, JsonMap};
use sylvia_store::AuthorityStore;

/// Put the names of every surface that declares some in its data. `tools` are the player's tools
/// now; a tool that can't be called now reads the definitions as well.
pub(super) fn fill(
    surfaces: &mut [JsonMap],
    store: &AuthorityStore,
    campaign_id: &str,
    tools: &[CatalogTool],
) -> Result<(), ActionError> {
    let mut every: Option<Vec<CatalogTool>> = None;
    for surface in surfaces {
        let Some(declared) = surface.get("source").and_then(declared_names) else { continue };
        let declared: DeclaredNames = serde_json::from_value(declared.clone()).unwrap_or_default();
        if every.is_none() && checkers(tools).next().is_none() {
            every = Some(catalog_on(store, campaign_id, false, true)?);
        }
        let tools = every.as_deref().unwrap_or(tools);
        let none = ControlNames::new();
        let names = worked_out(&declared, &|path| {
            checkers(tools).find_map(|checker| checker.evaluate(path, &none).filter(Json::is_object))
        });
        if let Some(data) = surface.get_mut("data") {
            data[PANEL_NAMES] = serde_json::to_value(names).unwrap_or(Json::Null);
        }
    }
    Ok(())
}

fn checkers(tools: &[CatalogTool]) -> impl Iterator<Item = &PlayerActionChecker> {
    tools.iter().filter_map(|tool| tool.check_player_action.as_ref())
}
