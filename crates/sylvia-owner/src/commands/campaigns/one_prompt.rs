//! One-prompt No Ruleset campaigns (`docs/design/one-prompt-campaigns.md`): the world file a No
//! Ruleset Plan's handoff reads beside the Plan, what the build screen shows while the
//! Interview's Plan chat works, and saving the character cards the player keeps from Builder's
//! proposal. Builder writes in the Plan chat's own workspace; the Start copies the Plan and
//! world file into the Draft's.

use super::common::domain_failure;
use crate::commands::params::{params, rejected, store_error, Param};
use crate::dispatch_types::DispatchContext;
use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::no_ruleset_world::{parse_world, MAX_WORLD_BYTES};

/// Builder's proposal in the Plan chat's workspace (`sylvia_agent::builder::no_ruleset_tools`).
const PROPOSAL_FILE: &str = "campaign-setup-proposal.json";
const PLAN_FILE: &str = "campaign-plan.json";
const WORLD_FILE: &str = sylvia_domain::no_ruleset_world::WORLD_FILE;
const RESEARCH_NOTES: &str = "research/notes.md";

/// The Interview's latest No Ruleset Plan chat, as its session id and workspace, for the
/// campaign and Interview (`builder_session_id`); `None` before one is launched.
async fn plan_chat(
    ctx: &DispatchContext,
    campaign_id: String,
    builder_session_id: &str,
) -> CodedResult<(String, Option<(String, PathBuf)>)> {
    let id = campaign_id.clone();
    ctx.store.call(move |store| store.snapshot(&id)).await.map_err(store_error)?;
    let chat = super::guided::no_ruleset_plan_chat(ctx, &campaign_id, builder_session_id).await?;
    Ok((campaign_id, chat))
}

fn read_json(path: &Path, limit: u64) -> Option<JsonMap> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    match sylvia_base::json::loads(&std::fs::read_to_string(path).ok()?) {
        Ok(Json::Object(map)) => Some(map),
        _ => None,
    }
}

fn count(map: Option<&JsonMap>, key: &str) -> usize {
    map.and_then(|map| map.get(key)).and_then(Json::as_array).map_or(0, Vec::len)
}

params! {
    pub(crate) struct OnePromptBuildStatus { campaign_id: String, builder_session_id: String }
}

/// The stage and counts of a one-prompt build, read from the files Builder writes in the
/// Interview's Plan chat, so it reads the same whichever web tools Builder used. `not_started`
/// before the chat is launched.
pub(crate) async fn handle_one_prompt_build_status(
    ctx: &DispatchContext,
    p: OnePromptBuildStatus,
) -> CodedResult<Json> {
    let (campaign_id, chat) = plan_chat(ctx, p.campaign_id, &p.builder_session_id).await?;
    let Some((session_id, root)) = chat else {
        return Ok(json!({
            "campaign_id": campaign_id, "session_id": null, "one_prompt": false, "stage": "not_started",
            "turn": null,
        }));
    };
    let context = ctx.store.session_context(&session_id).await.map_err(store_error)?;
    let turn = latest_turn(&context.messages);
    // Whether the chat was launched from one prompt, not from "Create a new Campaign Plan".
    let one_prompt = context.messages.iter().any(|message| {
        let content = message.content();
        content.get("kind").and_then(Json::as_str) == Some("builder_launch_context")
            && matches!(content.get("one_prompt"), Some(Json::Object(_)))
    });
    let world = read_json(&root.join(WORLD_FILE), sylvia_domain::no_ruleset_world::MAX_WORLD_BYTES as u64);
    let plan = read_json(&root.join(PLAN_FILE), 1024 * 1024);
    let proposal = read_json(&root.join(PROPOSAL_FILE), 8 * 1024 * 1024);
    let notes = root.join(RESEARCH_NOTES).is_file();
    let acts = count(plan.as_ref(), "structure");
    let stage = if proposal.is_some() {
        "proposed"
    } else if plan.is_some() {
        "writing_plan"
    } else if count(world.as_ref(), "entities") > 0 {
        "building_world"
    } else {
        "researching"
    };
    Ok(json!({
        "campaign_id": campaign_id,
        "session_id": session_id,
        "one_prompt": one_prompt,
        "stage": stage,
        "sources": count(world.as_ref(), "sources"),
        "research_notes": notes,
        "world_entities": count(world.as_ref(), "entities"),
        "world_notes": count(world.as_ref(), "facts"),
        "plan_written": plan.is_some(),
        "acts": acts,
        "proposal": proposal.map_or(Json::Null, Json::Object),
        "turn": turn,
    }))
}

/// The chat's latest Builder turn, from its own messages: `{attempt_id, status}`, where status is
/// `running` until the attempt's terminal record (`completed`, `interrupted`, ...) is written;
/// `null` before Builder's start. A turn the owner lost without a terminal record (the app
/// closed mid-build) still reads `running`; the build screen, which has no stream for it, shows
/// it as interrupted.
fn latest_turn(messages: &[sylvia_domain::session::SessionMessage]) -> Json {
    use sylvia_domain::session::SessionMessageKind;
    let attempt = messages.iter().rev().find_map(|message| {
        let content = message.content();
        let input = message.kind() == SessionMessageKind::User
            || content.get("kind").and_then(Json::as_str) == Some("builder_start");
        input.then(|| content.get("attempt_id").and_then(Json::as_str)).flatten()
    });
    let Some(attempt) = attempt else { return Json::Null };
    let status = messages
        .iter()
        .find(|message| {
            let content = message.content();
            content.get("kind").and_then(Json::as_str) == Some("builder_attempt_terminal")
                && content.get("attempt_id").and_then(Json::as_str) == Some(attempt)
        })
        .and_then(|message| message.content().get("status").and_then(Json::as_str))
        .unwrap_or("running");
    json!({"attempt_id": attempt, "status": status})
}

/// The proposal card a choice names: `player_character`, `alternatives/<n>` or `companions/<n>`.
fn chosen_card<'a>(proposal: &'a JsonMap, choice: &str) -> Option<&'a Json> {
    match choice.split_once('/') {
        None if choice == "player_character" => proposal.get("player_character"),
        Some((list @ ("alternatives" | "companions"), index)) => {
            proposal.get(list)?.as_array()?.get(index.parse::<usize>().ok()?)
        }
        _ => None,
    }
}

/// One to nine proposal cards, as sent.
pub(crate) struct Choices(Vec<Json>);

impl Param for Choices {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        let Some(Json::Array(choices)) = value else {
            return Err(rejected("choices must be a list of proposal cards"));
        };
        if choices.is_empty() || choices.len() > 9 {
            return Err(rejected("Choose 1 to 9 proposal cards"));
        }
        Ok(Self(choices.clone()))
    }
}

params! {
    pub(crate) struct AdoptProposedCharacters {
        operation_id: String, choices: Choices, campaign_id: String, builder_session_id: String,
    }
}

/// Save the cards the player kept from Builder's proposal as character cards, and answer their
/// ids for the party step. Cards the player didn't keep are never saved. The same operation
/// saves the same cards again.
pub(crate) async fn handle_adopt_proposed_characters(
    ctx: &DispatchContext,
    p: AdoptProposedCharacters,
) -> CodedResult<Json> {
    let (operation_id, choices) = (p.operation_id, p.choices.0);
    let (campaign_id, chat) = plan_chat(ctx, p.campaign_id, &p.builder_session_id).await?;
    let proposal = chat.and_then(|(_, root)| read_json(&root.join(PROPOSAL_FILE), 8 * 1024 * 1024));
    let Some(proposal) = proposal else {
        return Err(rejected("Builder has not proposed a setup for this campaign"));
    };
    let mut adopted = Vec::new();
    let mut seen = Vec::new();
    for choice in &choices {
        let Some(choice) = choice.as_str() else {
            return Err(rejected("Each choice names one proposal card"));
        };
        if seen.contains(&choice) {
            return Err(rejected("A proposal card can be chosen once"));
        }
        seen.push(choice);
        let Some(card) = chosen_card(&proposal, choice) else {
            return Err(rejected(&format!("The proposal has no card {choice}")));
        };
        let bytes = serde_json::to_vec(card).map_err(|error| rejected(&error.to_string()))?;
        let (storage_root, operation) = (ctx.storage_root.clone(), format!("{operation_id}:{choice}"));
        let saved = tokio::task::spawn_blocking(move || {
            sylvia_app::character_profiles::save_character_profile(&storage_root, &operation, &bytes)
        })
        .await
        .map_err(|error| sylvia_base::CodedError::new("internal_error", error.to_string()))?
        .map_err(domain_failure)?;
        adopted.push(json!({
            "choice": choice,
            "artifact_id": saved.artifact_id,
            "content_sha256": saved.content_sha256,
            "name": saved.profile["name"],
        }));
    }
    Ok(json!({"campaign_id": campaign_id, "adopted": adopted}))
}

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
