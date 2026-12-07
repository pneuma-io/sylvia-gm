//! One-prompt No Ruleset campaigns (#722, `docs/design/one-prompt-campaigns.md`): the world file
//! a No Ruleset Plan's handoff reads beside the Plan.

use super::common::rejected;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::no_ruleset_world::{parse_world, MAX_WORLD_BYTES, WORLD_FILE};

/// The Draft's `campaign-world.json`, or `None` when it has none. Its rules are checked by the
/// handoff with the Plan it belongs to.
pub(super) fn workspace_world(
    storage_root: &std::path::Path,
    campaign_id: &str,
) -> CodedResult<Option<JsonMap>> {
    let path = storage_root.join("campaigns").join(campaign_id).join(WORLD_FILE);
    let Ok(metadata) = std::fs::metadata(&path) else { return Ok(None) };
    if !metadata.is_file() || metadata.len() > MAX_WORLD_BYTES as u64 {
        return Err(rejected("The campaign's world file exceeds the usability limit"));
    }
    let bytes = std::fs::read(&path).map_err(|_| rejected("The campaign's world file is not readable"))?;
    parse_world(&bytes).map(Some).map_err(|error| rejected(error.message()))
}
