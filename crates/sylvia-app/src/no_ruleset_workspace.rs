//! A No Ruleset campaign workspace's Plan and world file read and checked together (#722): the
//! check Builder runs while building (`check_no_ruleset_plan`), and the one the Plan subflow's
//! return and the Start make once the world file joins them.

use std::path::Path;
use sylvia_base::{json, Json, JsonMap};
use sylvia_domain::campaign_plan::{validate_campaign_plan, CampaignPlanExpectations};
use sylvia_domain::no_ruleset_world::{
    parse_world, refuse_plan_directives, validate_world, WorldIds, WORLD_FILE,
};
use sylvia_domain::{DomainError, DomainResult};

/// The structured Plan's file in a campaign workspace.
pub const PLAN_FILE: &str = "campaign-plan.json";
/// The readable Plan's file.
pub const PLAN_MARKDOWN_FILE: &str = "campaign-plan.md";
/// The largest Plan file (the owner's usability limit).
pub const MAX_PLAN_FILE_BYTES: u64 = 1024 * 1024;

/// A workspace's No Ruleset Plan, readable Plan and world file, read but not yet checked.
#[derive(Debug, Clone)]
pub struct NoRulesetWorkspace {
    pub plan: JsonMap,
    pub markdown: String,
    pub world: Option<JsonMap>,
}

fn refused(message: impl Into<String>) -> DomainError {
    DomainError::value(message.into())
}

fn read_text(path: &Path, label: &str, limit: u64) -> DomainResult<Option<String>> {
    let Ok(metadata) = std::fs::metadata(path) else { return Ok(None) };
    if !metadata.is_file() {
        return Err(refused(format!("{label} is not a file")));
    }
    if metadata.len() > limit {
        return Err(refused(format!("{label} is larger than {} MB", limit / (1024 * 1024))));
    }
    let bytes = std::fs::read(path).map_err(|_| refused(format!("{label} is not readable")))?;
    String::from_utf8(bytes).map(Some).map_err(|_| refused(format!("{label} is not UTF-8 text")))
}

/// Read the workspace's files. `Ok(None)` when Builder has not written `campaign-plan.json`.
pub fn read_no_ruleset_workspace(workspace: &Path) -> DomainResult<Option<NoRulesetWorkspace>> {
    let Some(plan_text) = read_text(&workspace.join(PLAN_FILE), PLAN_FILE, MAX_PLAN_FILE_BYTES)? else {
        return Ok(None);
    };
    let plan = match json::loads(&plan_text) {
        Ok(Json::Object(plan)) => plan,
        Ok(_) => return Err(refused(format!("{PLAN_FILE} must be a JSON object"))),
        Err(error) => return Err(refused(format!("{PLAN_FILE} is not valid JSON ({})", error.message))),
    };
    let markdown = read_text(&workspace.join(PLAN_MARKDOWN_FILE), PLAN_MARKDOWN_FILE, MAX_PLAN_FILE_BYTES)?
        .unwrap_or_default();
    let world = match std::fs::read(workspace.join(WORLD_FILE)) {
        Ok(bytes) => Some(parse_world(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(refused(format!("{WORLD_FILE} is not readable"))),
    };
    Ok(Some(NoRulesetWorkspace { plan, markdown, world }))
}

/// Refuse a party whose record ids a world file already uses: they would be seeded in the same
/// handoff (#722).
pub fn check_party_against_world(
    records: &[crate::no_ruleset_party::PartyRecord],
    world: &WorldIds,
) -> DomainResult<()> {
    for record in records {
        if world.entities.contains(&record.record_id) || world.facts.contains(&record.record_id) {
            return Err(DomainError::command_rejected_with(
                format!(
                    "The campaign's world already has a record called {}; choose the party again",
                    record.record_id
                ),
                "no_ruleset_party_invalid",
                Vec::new(),
            ));
        }
    }
    Ok(())
}

/// What a passing check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoRulesetCheck {
    pub acts: usize,
    pub plan_entities: usize,
    pub world: WorldIds,
    pub sources: usize,
}

impl NoRulesetCheck {
    /// The check's answer for Builder.
    pub fn payload(&self) -> JsonMap {
        let mut answer = JsonMap::new();
        answer.insert("success".into(), Json::Bool(true));
        answer.insert("acts".into(), Json::from(self.acts));
        answer.insert("plan_entities".into(), Json::from(self.plan_entities));
        answer.insert("world_entities".into(), Json::from(self.world.entities.len()));
        answer.insert("world_notes".into(), Json::from(self.world.facts.len()));
        answer.insert("sources".into(), Json::from(self.sources));
        answer
    }
}

/// Check the Plan, its readable copy and its world file together, exactly as starting the
/// campaign will: the world file's own rules, the Plan against the empty closure with the world
/// file's records referenceable, and no text that tries to instruct the model.
pub fn check_no_ruleset_workspace(
    files: &NoRulesetWorkspace,
    closure_sha256: &str,
) -> DomainResult<NoRulesetCheck> {
    let empty = JsonMap::new();
    let world = files.world.as_ref().unwrap_or(&empty);
    let ids = if files.world.is_some() { validate_world(world, &files.plan)? } else { WorldIds::default() };
    let paths = ids.paths();
    let knowledge = std::collections::BTreeSet::new();
    validate_campaign_plan(
        &Json::Object(files.plan.clone()),
        &files.markdown,
        CampaignPlanExpectations {
            expected_ruleset: None,
            expected_setting: None,
            expected_closure_sha256: closure_sha256,
            setting_paths: &paths,
            setting_knowledge_ids: &knowledge,
        },
    )?;
    refuse_plan_directives(&files.plan, &files.markdown)?;
    let count = |value: Option<&Json>| value.and_then(Json::as_array).map_or(0, Vec::len);
    Ok(NoRulesetCheck {
        acts: count(files.plan.get("structure")),
        plan_entities: count(files.plan.get("initial_state").and_then(|state| state.get("entities"))),
        world: ids,
        sources: count(world.get("sources")),
    })
}
