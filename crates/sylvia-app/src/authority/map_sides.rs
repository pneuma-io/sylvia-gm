//! Whose side each creature on a map is on. A Ruleset that works sides out by a rule of its own
//! names that rule in the map's source (`ruleset_check::rules_map_sides`). It runs here on a copy
//! of the campaign, and its answer is what the map shows, so a token never shows one side while
//! the rules treat the creature as on another.

use super::content_reads::CatalogTool;
use super::direct_actions::seen_of;
use crate::package_mechanic::Seen;
use crate::ruleset_check::rules_map_sides::{declared_sides, MapSides};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::CampaignState;

/// Put the rule's sides on the map of every surface that declares them. A creature in neither of its
/// lists is neutral. A rule that can't be run leaves the map as it was saved.
pub(super) fn fill(surfaces: &mut [JsonMap], campaign: &CampaignState, tools: &[CatalogTool]) {
    let mut seen: Option<Seen> = None;
    for surface in surfaces {
        let Some(sides) = surface.get("source").and_then(declared_sides) else { continue };
        let Ok(sides) = serde_json::from_value::<MapSides>(sides.clone()) else { continue };
        let Some(Json::Array(entities)) = surface.get_mut("data").and_then(|data| data.get_mut("entities"))
        else {
            continue;
        };
        if seen.is_none() {
            seen = seen_of(campaign, false).ok();
        }
        let Some(seen) = &seen else { return };
        let worked_out = tools
            .iter()
            .filter_map(|tool| tool.check_player_action.as_ref())
            .find_map(|checker| checker.lists(&sides.rule, [&sides.ally, &sides.hostile], seen));
        let Some([ally, hostile]) = worked_out else { continue };
        for entity in entities {
            let Some(actor) = entity["actor_ref"].as_str() else { continue };
            let side = if ally.iter().any(|id| id == actor) {
                "ally"
            } else if hostile.iter().any(|id| id == actor) {
                "hostile"
            } else {
                "neutral"
            };
            entity["display"]["side"] = side.into();
        }
    }
}
