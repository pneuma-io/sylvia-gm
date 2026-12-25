//! The calls of a reply that ended at the rules' question to the player.
//!
//! Such a reply is over as soon as the question is on the page, so its last round has calls and no
//! saved results. In later requests each of those calls is followed by what became of it, read from
//! the saved campaign: what the player answered and what came of it, that the action was dropped, or
//! that the question is still open.

use super::context::ProviderSessionAdapter;
use crate::provider_turn::tool_batch::for_the_model;
use serde_json::{json, Value as Json};
use std::collections::{HashMap, HashSet};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::authority::{ActionStatus, CanonicalEventType};
use sylvia_domain::session::{ContentKind, SessionMessage, SessionMessageKind};

/// A model call's basis message and inference.
pub(super) type InferenceKey = (String, String);

const STILL_OPEN: &str =
    "The rules asked the player this question and the reply ended there. The player has not answered yet.";
const NOT_KEPT: &str =
    "The reply ended at a question from the rules before this call's result was kept. The current \
                        campaign state shows what holds now.";

/// One round of a finished reply whose results were never saved.
pub(super) struct UnansweredRound {
    pub key: InferenceKey,
    pub sequence: i64,
    pub assistant: JsonMap,
}

fn text<'a>(content: &'a JsonMap, key: &str) -> Option<&'a str> {
    content.get(key).and_then(Json::as_str)
}

/// The replies that ended as they should, by attempt: with narration, or at a question from the rules.
/// An interrupted reply is not among them.
pub(super) fn finished_attempts<'a>(messages: &[&'a SessionMessage]) -> HashSet<&'a str> {
    messages
        .iter()
        .filter(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content_kind() == Some(ContentKind::GmTurnActivity)
                && text(message.content(), "activity") == Some("turn_completed")
        })
        .filter_map(|message| text(message.content(), "attempt_id"))
        .collect()
}

/// Whether the reply that saved `evidence` is one of `finished`.
pub(super) fn of_a_finished_reply(evidence: &SessionMessage, finished: &HashSet<&str>) -> bool {
    let activity = evidence.content().get("activity").and_then(Json::as_object);
    activity.and_then(|activity| text(activity, "attempt_id")).is_some_and(|id| finished.contains(id))
}

/// The action each call of `rounds` started, by inference and call.
fn actions_started<'a>(
    messages: &[&'a SessionMessage],
    rounds: &[UnansweredRound],
) -> HashMap<(&'a str, &'a str), &'a str> {
    let inferences: HashSet<&str> = rounds.iter().map(|round| round.key.1.as_str()).collect();
    messages
        .iter()
        .filter(|message| message.content_kind() == Some(ContentKind::ProviderMechanicsActionContract))
        .filter_map(|message| {
            let inference = text(message.content(), "inference_id").filter(|id| inferences.contains(id))?;
            let call = message.message_id().strip_prefix(inference)?.strip_prefix('-')?;
            let call = call.strip_suffix("-mechanics-contract")?;
            Some(((inference, call), text(message.content(), "action_id")?))
        })
        .collect()
}

impl ProviderSessionAdapter {
    /// `rounds` as the segments a later request carries: the assistant's calls, then a result for each.
    pub(super) async fn answered_rounds(
        &self,
        campaign_id: &str,
        messages: &[&SessionMessage],
        rounds: Vec<UnansweredRound>,
    ) -> CodedResult<Vec<(String, i64, Vec<JsonMap>)>> {
        if rounds.is_empty() {
            return Ok(Vec::new());
        }
        let owner = self.turn_owner()?;
        let started = actions_started(messages, &rounds);
        let mut action_ids: Vec<String> = started.values().map(|id| (*id).to_owned()).collect();
        action_ids.sort_unstable();
        let settled = owner.settled_actions(campaign_id, action_ids).await?;
        let open = owner.open_question(campaign_id).await?;
        let outcome = |action_id: Option<&str>| {
            if let Some(action) =
                settled.iter().find(|action| Some(action.receipt.action_id.as_str()) == action_id)
            {
                let committed = action.receipt.status == ActionStatus::Committed;
                let event = if committed {
                    CanonicalEventType::ActionCommitted
                } else {
                    CanonicalEventType::ActionFailed
                };
                let mut result = json!({
                    "status": event.as_str(),
                    "action_id": action.receipt.action_id,
                    "result": for_the_model(&Json::Object(action.receipt.result.clone()), committed),
                });
                if let Some((question, answer)) = &action.answer {
                    result["player_answer"] = json!({"question": question, "answer": answer});
                }
                return result;
            }
            match open.as_ref().filter(|question| Some(question.action_id.as_str()) == action_id) {
                Some(question) => json!({
                    "status": "awaiting_choice",
                    "question": question.choice.prompt,
                    "instruction": STILL_OPEN,
                }),
                None => json!({"status": "result_not_kept", "instruction": NOT_KEPT}),
            }
        };
        let mut segments = Vec::with_capacity(rounds.len());
        for UnansweredRound { key: (basis, inference), sequence, assistant } in rounds {
            let calls = assistant.get("tool_calls").and_then(Json::as_array).cloned().unwrap_or_default();
            let mut segment = vec![assistant];
            for call in &calls {
                let id = call["id"].as_str().unwrap_or_default();
                let result = outcome(started.get(&(inference.as_str(), id)).copied());
                let result = json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "name": call["function"]["name"],
                    "content": json::dumps(&result, Dump::CANONICAL),
                });
                segment.extend(result.as_object().cloned());
            }
            segments.push((basis, sequence, segment));
        }
        Ok(segments)
    }
}
