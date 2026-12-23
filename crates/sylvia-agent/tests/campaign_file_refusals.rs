//! What the Game Master is told when the Ruleset refuses a Campaign File change, and how the turn
//! can end after it: with the update corrected, or with the player told that it didn't happen, in a
//! new scene or in a passage after the one they have already read.

mod common;

use common::{replay, session_context, session_record, tool, turn_state, Recorded};
use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_agent::owner_port::{AuthorityFailure, AuthorityRefusal, OpeningReads, TurnOwner};
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_agent::provider_turn::state::{ProviderTurnState, ShownRefusal};
use sylvia_agent::provider_turn::tool_batch::execute_tool_batch;
use sylvia_agent::provider_turn::tool_checks::record_campaign_file_rejection;
use sylvia_agent::provider_turn::{TurnEvents, TurnResult};
use sylvia_agent::session_loop::{ProviderControl, ProviderEvent, SessionProviderInput};
use sylvia_base::JsonMap;
use sylvia_domain::error::{DomainError, MechanicsDetails, MechanicsValidationIssue};
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

const TOO_DEAR: &str = "Correct gave: 20 coins is more than she carries (15).";

/// The call's result after the Campaign File authority refuses it with `error`.
fn told(error: &DomainError) -> J {
    let mut state = ProviderTurnState::default();
    state.locals.assembly.call_id = "call-1".into();
    record_campaign_file_rejection(&mut state, AuthorityRefusal::of_domain(error).unwrap()).unwrap();
    assert!(state.locals.local_tool_failures.contains("call-1"), "the call still counts as refused");
    J::Object(state.locals.local_tool_results["call-1"].clone())
}

#[test]
fn a_change_the_rules_refuse_comes_back_with_their_reason() {
    let error = DomainError::ruleset_precondition_rejected(TOO_DEAR, &[]).unwrap();
    let result = told(&error);
    assert_eq!(result["reason"], json!(TOO_DEAR));
    assert_eq!(result["state_changed"], json!(false));
    assert!(result.get("reasons").is_none(), "one reason is said once");
}

#[test]
fn every_reason_the_rules_give_is_passed_on() {
    let second = "Correct received: she can carry no more.";
    let error = DomainError::ruleset_precondition_rejected(TOO_DEAR, &[second.to_owned()]).unwrap();
    assert_eq!(told(&error)["reasons"], json!([TOO_DEAR, second]));
}

/// Issues name each field and what is wrong with it, so the general message adds nothing.
#[test]
fn a_change_with_field_issues_is_explained_by_them() {
    let issue =
        MechanicsValidationIssue { path: "gave".into(), kind: "too_short".into(), ..Default::default() };
    let details = MechanicsDetails { validation_issues: vec![issue], ..Default::default() };
    let error =
        DomainError::mechanics_rejected("The update is invalid.", "campaign_file_update_invalid", details)
            .unwrap();
    let result = told(&error);
    assert!(result.get("reason").is_none());
    assert_eq!(result["validation"]["issues"][0]["path"], json!("gave"));
}

/// A provider the batch never calls.
struct Unused;

impl Provider for Unused {
    fn model_info(&self) -> Option<&ModelInfo> {
        None
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!()
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!()
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct Quiet;

impl TurnEvents for Quiet {
    fn emit(&mut self, _event: ProviderEvent) -> BoxFuture<'_, TurnResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

const BOUGHT: &str = "She counts out twenty coins and takes the sword.";
const NOT_BOUGHT: &str = "She counts her coins, sighs and puts the sword back.";

/// One traced Campaign File round of a player's turn, and its owner reads.
fn traced(variant: &str) -> J {
    replay::cases(include_str!("vectors/batch_vectors.json"))
        .into_iter()
        .find(|case| {
            case["phase"] == "execute_tool_batch"
                && case["variant"] == variant
                && case["before"]["locals"]["opening_request"] == false
        })
        .expect("the traced round")
}

fn reads(case: &J) -> Vec<J> {
    let all = case["events"].as_array().unwrap();
    all.iter().filter(|event| event["name"] != "narrative_writer").cloned().collect()
}

fn unchanged(scene: Option<&str>) -> J {
    let mut call = json!({"state_change": "unchanged", "state_change_summary": "Nothing changed hands."});
    if let Some(scene) = scene {
        call["revised_player_facing_response"] = json!([{"kind": "narration", "text": scene}]);
    }
    call
}

/// A turn whose change the Campaign File authority refuses with `refusal`, then the same turn's
/// next call: that call's result, and the turn it leaves. The scene of the first call is held.
async fn after_refusal(refusal: DomainError, next: J, accepted: bool) -> (JsonMap, ProviderTurnState) {
    refused_then(refusal, Scene::Held, next, accepted).await
}

/// Where the scene that tells the refused change is.
#[derive(Clone, Copy, PartialEq)]
enum Scene {
    /// Sylvia holds it: the player hasn't read it.
    Held,
    /// The player has read it, and nothing more.
    Shown,
    /// The player has read it, then a passage the GM showed after the refusal.
    Continued,
}

async fn refused_then(
    refusal: DomainError,
    scene: Scene,
    next: J,
    accepted: bool,
) -> (JsonMap, ProviderTurnState) {
    let change = traced("an update that records a change");
    let review = traced("an unchanged review after an attempted change");
    let settled = replay::cases(include_str!("vectors/batch_vectors.json"))
        .into_iter()
        .find(|case| {
            case["phase"] == "execute_tool_batch"
                && case["variant"].is_null()
                && case["turn_id"] == change["turn_id"]
                && case["before"]["locals"]["opening_request"] == false
        })
        .expect("the traced settled round");
    let mut all = reads(&change);
    if scene != Scene::Held {
        // A call with no words has no speakers to check, so it reads the campaign once less.
        let boundary = all.iter().position(|read| read["name"] == "campaign_preparation_boundary").unwrap();
        assert_eq!(all.remove(boundary + 1)["name"], json!("snapshot"));
    }
    all.extend(reads(if accepted { &settled } else { &review }));
    let owner = Arc::new(Recorded::from_reads(all));
    let adapter = ProviderSessionAdapter::new(
        Arc::clone(&owner) as Arc<dyn OpeningReads>,
        Arc::new(Unused),
        change["adapter"]["owner_id"].as_str().unwrap(),
        None,
        120.0,
        None,
        None,
        None,
        &common::traced_environment(Vec::new(), None),
    )
    .expect("an adapter")
    .with_turn_owner(Arc::clone(&owner) as Arc<dyn TurnOwner>, Arc::new(|_, _| Ok(Vec::new())))
    .with_record_warning(Arc::new(|_: &str| {}));
    let mut state = turn_state::load(&change["before"]);
    let listed = change["before"]["locals"]["current_catalog"].as_array().unwrap().iter().map(tool).collect();
    let mut input = SessionProviderInput::new(
        session_record(&change["input"]["session"]),
        session_context(&change["input"]["history"]),
        listed,
        Arc::new(ProviderControl::new()),
    );
    let answers = Arc::new(Mutex::new(vec![
        Err(AuthorityFailure::Domain(refusal)),
        Ok(json!({"status": "campaign_file_unchanged", "state_changed": false})
            .as_object()
            .cloned()
            .unwrap()),
    ]));
    let left = Arc::clone(&answers);
    input.narrative_writer = Some(Arc::new(move |_parameters: JsonMap| {
        let answer = left.lock().unwrap().remove(0);
        Box::pin(async move { answer })
    }));
    // The next request holds the scene or has shown it, so words are offered and not required.
    let words_not_required = |state: &mut ProviderTurnState| {
        for schema in state.locals.provider_tool_schemas.values_mut() {
            if let Some(J::Array(required)) = schema.get_mut("required") {
                required.retain(|field| field != "revised_player_facing_response");
            }
        }
    };
    if scene != Scene::Held {
        state.locals.closing_words_shown = true;
        state.locals.buffered_narration = None;
        let call = &mut state.locals.ordered[0];
        let mut wordless: J = serde_json::from_str(&call.arguments).unwrap();
        wordless.as_object_mut().unwrap().remove("revised_player_facing_response");
        call.arguments = wordless.to_string();
        words_not_required(&mut state);
    }
    let turn_id = change["turn_id"].as_str().unwrap();
    execute_tool_batch(&adapter, &mut state, &input, turn_id, &mut Quiet).await.expect("the first call runs");
    let refused = state.locals.local_tool_results.values().next().unwrap();
    assert_eq!(refused["status"], json!("rejected"), "the first call is refused");
    let by_rules = refused["code"] == json!("ruleset_precondition_failed");
    if scene != Scene::Held && by_rules {
        assert_eq!(refused["closing_scene_already_shown"], json!(true));
        let instruction = refused["instruction"].as_str().unwrap();
        assert!(instruction.contains("correct the update"), "{instruction}");
        assert!(instruction.contains("continue the scene"), "{instruction}");
        assert!(instruction.contains("send again every other change the rules allow"), "{instruction}");
    }

    state.locals.local_tool_results.clear();
    state.locals.local_tool_failures.clear();
    match scene {
        Scene::Held => state.locals.buffered_narration = Some(BOUGHT.into()),
        Scene::Shown => {}
        Scene::Continued => state.locals.shown_refusal = ShownRefusal::Told,
    }
    words_not_required(&mut state);
    state.locals.ordered[0].call_id = "call-2".into();
    state.locals.ordered[0].arguments = next.to_string();
    execute_tool_batch(&adapter, &mut state, &input, turn_id, &mut Quiet).await.expect("the next call runs");
    assert_eq!(answers.lock().unwrap().is_empty(), accepted, "the review reaches the file only if accepted");
    (state.locals.local_tool_results["call-2"].clone(), state)
}

fn refused_by_the_rules() -> DomainError {
    DomainError::ruleset_precondition_rejected(TOO_DEAR, &[]).unwrap()
}

#[tokio::test]
async fn a_new_scene_without_the_refused_change_ends_the_turn() {
    let (result, state) = after_refusal(refused_by_the_rules(), unchanged(Some(NOT_BOUGHT)), true).await;
    assert_eq!(result["status"], json!("campaign_file_unchanged"));
    assert!(state.locals.local_tool_failures.is_empty());
    assert_eq!(
        state.locals.buffered_narration.as_deref(),
        Some(NOT_BOUGHT),
        "the player reads the new scene"
    );
}

#[tokio::test]
async fn nothing_changed_without_a_new_scene_is_refused_with_both_ways_out() {
    let (result, state) = after_refusal(refused_by_the_rules(), unchanged(None), false).await;
    assert_eq!(result["code"], json!("campaign_file_unchanged_after_rejected_update"));
    let instruction = result["instruction"].as_str().unwrap();
    assert!(instruction.contains("correct the update"), "{instruction}");
    assert!(instruction.contains("tell the whole scene again without the refused change"), "{instruction}");
    assert!(state.locals.local_tool_failures.contains("call-2"));
}

/// The player has read the scene in which it happened, so the turn ends with a passage after it.
#[tokio::test]
async fn a_passage_after_the_shown_scene_ends_the_turn() {
    let (result, state) =
        refused_then(refused_by_the_rules(), Scene::Shown, unchanged(Some(NOT_BOUGHT)), true).await;
    assert_eq!(result["status"], json!("campaign_file_unchanged"));
    assert!(state.locals.closing_words_shown, "the scene the player read stays");
    assert_eq!(state.locals.buffered_narration.as_deref(), Some(NOT_BOUGHT), "the passage is still to show");
}

#[tokio::test]
async fn nothing_changed_after_the_shown_scene_needs_a_passage() {
    let (result, _) = refused_then(refused_by_the_rules(), Scene::Shown, unchanged(None), false).await;
    let instruction = result["instruction"].as_str().unwrap();
    assert!(instruction.contains("correct the update"), "{instruction}");
    assert!(instruction.contains("continue the scene"), "{instruction}");
    assert!(instruction.contains("send again every other change the rules allow"), "{instruction}");
}

/// A passage the GM already showed after the refusal is not asked for twice.
#[tokio::test]
async fn a_passage_already_shown_is_enough() {
    let (result, state) = refused_then(refused_by_the_rules(), Scene::Continued, unchanged(None), true).await;
    assert_eq!(result["status"], json!("campaign_file_unchanged"));
    assert!(state.locals.buffered_narration.is_none(), "nothing more is shown");
}

fn refused_for_its_shape() -> DomainError {
    let issue =
        MechanicsValidationIssue { path: "memories".into(), kind: "too_short".into(), ..Default::default() };
    let details = MechanicsDetails { validation_issues: vec![issue], ..Default::default() };
    DomainError::mechanics_rejected("The update is invalid.", "campaign_file_update_invalid", details)
        .unwrap()
}

/// After any other refusal the shown scene can't be added to: the update is corrected.
#[tokio::test]
async fn only_a_rules_refusal_lets_a_passage_follow_the_shown_scene() {
    let (result, _) =
        refused_then(refused_for_its_shape(), Scene::Shown, unchanged(Some(NOT_BOUGHT)), false).await;
    assert_eq!(result["code"], json!("campaign_file_scene_already_shown"));
    let (result, _) = refused_then(refused_for_its_shape(), Scene::Shown, unchanged(None), false).await;
    assert_eq!(result["code"], json!("campaign_file_unchanged_after_rejected_update"));
    assert!(result["instruction"].as_str().unwrap().starts_with("The decided outcome already led you"));
}

/// The change can still be recorded once its arguments are right, so it must be.
#[tokio::test]
async fn a_change_refused_for_its_shape_must_still_be_corrected() {
    let (result, _) = after_refusal(refused_for_its_shape(), unchanged(Some(NOT_BOUGHT)), false).await;
    assert_eq!(result["code"], json!("campaign_file_unchanged_after_rejected_update"));
    let instruction = result["instruction"].as_str().unwrap();
    assert!(instruction.starts_with("The decided outcome already led you"), "{instruction}");
}
