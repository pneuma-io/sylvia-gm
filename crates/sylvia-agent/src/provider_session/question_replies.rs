//! The calls of a reply that ended at the rules' question to the player.
//!
//! Such a reply is over as soon as the question is on the page, so its last round has calls and no
//! saved results. In later requests each of those calls is followed by what became of it, read from
//! the saved campaign: what the player answered and what came of it, that the action was dropped, or
//! that the question is still open. The last is read again for each request of the same reply.

use super::context::ProviderSessionAdapter;
use super::tagged::Tagged;
use crate::provider_turn::tool_batch::for_the_model;
use serde_json::{json, Value as Json};
use std::collections::{HashMap, HashSet};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::authority::{ActionStatus, CanonicalEventType, PendingMechanicsAction};
use sylvia_domain::session::{ContentKind, SessionMessage, SessionMessageKind};
use sylvia_store::actions::SettledAction;

/// A model call's basis message and inference.
pub(super) type InferenceKey = (String, String);

const AWAITING: &str = "awaiting_choice";
const STILL_OPEN: &str =
    "The rules asked the player this question and the reply ended there. The player has not answered yet.";
const NOT_KEPT: &str =
    "The reply ended at a question from the rules before this call's result was kept. The current \
                        campaign state shows what holds now.";

/// What later requests carry of the replies that ended at a question.
#[derive(Default)]
pub(super) struct AnsweredRounds {
    /// Each round's basis message, its place, and the assistant's calls with a result for each.
    pub segments: Vec<(String, i64, Vec<JsonMap>)>,
    /// The saved words that are only the text of such a question, by their place in the Story. A Retry
    /// that ends at a question has them, and so has a message sent on from a stopped reply: the
    /// unfinished reply they answer needs something to end with. The question is told with its call.
    pub question_texts: HashSet<i64>,
}

/// One round of a finished reply whose results were never saved.
pub(super) struct UnansweredRound {
    pub key: InferenceKey,
    pub sequence: i64,
    pub assistant: JsonMap,
}

fn text<'a>(content: &'a JsonMap, key: &str) -> Option<&'a str> {
    content.get(key).and_then(Json::as_str)
}

/// The Game Master's replies as saved: which message each one answers, and which are finished. A Retry
/// answers the message whose reply failed, under an attempt of its own.
#[derive(Default)]
pub(super) struct Replies<'a> {
    /// The message, opening or player's action behind each attempt.
    answers: HashMap<&'a str, &'a str>,
    /// The attempts that ended as they should: with narration, or at a question from the rules. An
    /// interrupted reply is not among them.
    finished: HashSet<&'a str>,
}

impl<'a> Replies<'a> {
    pub(super) fn of(messages: &[&'a SessionMessage]) -> Self {
        let mut replies = Self::default();
        for message in messages {
            let content = message.content();
            // What a reply saves on its way names it too, so its words are found when its end couldn't be
            // recorded.
            if let Some(activity) = content.get("activity").and_then(Json::as_object) {
                if let (Some(attempt), Some(answers)) =
                    (text(activity, "attempt_id"), text(activity, "basis_message_id"))
                {
                    replies.answers.insert(attempt, answers);
                }
            }
            let Some(attempt) = text(content, "attempt_id") else { continue };
            let ended = matches!(text(content, "activity"), Some("turn_completed" | "campaign_opened"));
            let answers = match (message.kind(), message.content_kind()) {
                (SessionMessageKind::User, _) => Some(message.message_id()),
                (SessionMessageKind::Evidence, Some(ContentKind::GmTurnActivity)) if ended => {
                    replies.finished.insert(attempt);
                    text(content, "basis_message_id")
                }
                (SessionMessageKind::Evidence, Some(ContentKind::SessionAttemptTerminal)) => {
                    text(content, "message_id")
                }
                _ => None,
            };
            if let Some(answers) = answers {
                replies.answers.insert(attempt, answers);
            }
        }
        replies
    }

    /// Whether the reply that saved `evidence` is finished.
    pub(super) fn finished(&self, evidence: &SessionMessage) -> bool {
        let activity = evidence.content().get("activity").and_then(Json::as_object);
        activity
            .and_then(|activity| text(activity, "attempt_id"))
            .is_some_and(|attempt| self.finished.contains(attempt))
    }

    /// The messages, openings and player's actions with a finished reply.
    pub(super) fn answered(&self) -> HashSet<&'a str> {
        self.finished.iter().filter_map(|attempt| self.answers.get(attempt).copied()).collect()
    }

    /// The words the player read in answer to each message, in order: those of a reply that failed and
    /// those of its Retry are one answer.
    pub(super) fn words(&self, narration: &[JsonMap]) -> HashMap<&'a str, String> {
        let mut words: HashMap<&'a str, String> = HashMap::new();
        for record in narration {
            let message = text(record, "attempt_id").and_then(|attempt| self.answers.get(attempt));
            if let (Some(&message), Some(said)) = (message, text(record, "text")) {
                words.entry(message).or_default().push_str(said);
            }
        }
        words
    }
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

/// What became of the actions behind a campaign's questions, read from the save.
struct Outcomes {
    settled: Vec<SettledAction>,
    open: Option<PendingMechanicsAction>,
}

impl Outcomes {
    /// Whether `action_id` asked the player a question.
    fn asked(&self, action_id: &str) -> bool {
        self.open.as_ref().is_some_and(|question| question.action_id == action_id)
            || self.settled.iter().any(|action| {
                action.receipt.action_id == action_id
                    && (action.answer.is_some() || action.receipt.result.contains_key("set_aside"))
            })
    }

    /// `action_id` as the result of the call that started it.
    fn result_of(&self, action_id: Option<&str>) -> Json {
        let settled = self.settled.iter().find(|action| Some(action.receipt.action_id.as_str()) == action_id);
        if let Some(action) = settled {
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
        match self.open.as_ref().filter(|question| Some(question.action_id.as_str()) == action_id) {
            Some(question) => json!({
                "status": AWAITING,
                "action_id": question.action_id,
                "question": question.choice.prompt,
                "instruction": STILL_OPEN,
            }),
            None => json!({"status": "result_not_kept", "instruction": NOT_KEPT}),
        }
    }
}

/// The action of a result that says its question is still open.
fn still_open(message: &JsonMap) -> Option<String> {
    let content = text(message, "content").filter(|_| text(message, "role") == Some("tool"))?;
    let result: JsonMap = serde_json::from_str(content).ok()?;
    let open = text(&result, "status") == Some(AWAITING) && text(&result, "instruction") == Some(STILL_OPEN);
    text(&result, "action_id").filter(|_| open).map(str::to_owned)
}

impl ProviderSessionAdapter {
    async fn outcomes(&self, campaign_id: &str, mut action_ids: Vec<String>) -> CodedResult<Outcomes> {
        action_ids.sort_unstable();
        let owner = self.turn_owner()?;
        let open = owner.open_question(campaign_id).await?;
        Ok(Outcomes { settled: owner.settled_actions(campaign_id, action_ids).await?, open })
    }

    /// Reads again every result in `messages` that says its question is still open: a question can be
    /// settled while the reply they were gathered for goes on, and the history keeps what it is sent.
    pub(super) async fn read_open_questions_again(
        &self,
        campaign_id: &str,
        messages: &mut [Tagged],
    ) -> CodedResult<()> {
        let open: Vec<(usize, String)> = messages
            .iter()
            .enumerate()
            .filter_map(|(index, message)| Some((index, still_open(&message.message)?)))
            .collect();
        if open.is_empty() {
            return Ok(());
        }
        let outcomes = self.outcomes(campaign_id, open.iter().map(|(_, id)| id.clone()).collect()).await?;
        for (index, action_id) in open {
            let result = json::dumps(&outcomes.result_of(Some(&action_id)), Dump::CANONICAL);
            messages[index].message.insert("content".into(), result.into());
        }
        Ok(())
    }

    /// The saved words that are only the question's text, of the replies whose `rounds` asked one.
    async fn question_texts(
        &self,
        campaign_id: &str,
        messages: &[&SessionMessage],
        asked: &HashSet<&str>,
    ) -> CodedResult<HashSet<i64>> {
        let attempts: HashSet<&str> = messages
            .iter()
            .filter(|message| text(message.content(), "inference_id").is_some_and(|id| asked.contains(id)))
            .filter_map(|message| {
                text(message.content().get("activity").and_then(Json::as_object)?, "attempt_id")
            })
            .collect();
        if attempts.is_empty() {
            return Ok(HashSet::new());
        }
        let cut_short = self.turn_owner()?.narration_interruptions(campaign_id).await?;
        Ok(cut_short
            .iter()
            .filter(|reply| reply.resolving_retry_id.as_deref().is_some_and(|id| attempts.contains(id)))
            .filter_map(|reply| reply.resolved_sequence)
            .collect())
    }

    /// `rounds` as a later request carries them.
    pub(super) async fn answered_rounds(
        &self,
        campaign_id: &str,
        messages: &[&SessionMessage],
        rounds: Vec<UnansweredRound>,
    ) -> CodedResult<AnsweredRounds> {
        if rounds.is_empty() {
            return Ok(AnsweredRounds::default());
        }
        let started = actions_started(messages, &rounds);
        let outcomes =
            self.outcomes(campaign_id, started.values().map(|id| (*id).to_owned()).collect()).await?;
        let asked: HashSet<&str> = started
            .iter()
            .filter(|(_, id)| outcomes.asked(id))
            .map(|((inference, _), _)| *inference)
            .collect();
        let question_texts = self.question_texts(campaign_id, messages, &asked).await?;
        let mut segments = Vec::with_capacity(rounds.len());
        for UnansweredRound { key: (basis, inference), sequence, assistant } in rounds {
            let calls = assistant.get("tool_calls").and_then(Json::as_array).cloned().unwrap_or_default();
            let mut segment = vec![assistant];
            for call in &calls {
                let id = call["id"].as_str().unwrap_or_default();
                let result = outcomes.result_of(started.get(&(inference.as_str(), id)).copied());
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
        Ok(AnsweredRounds { segments, question_texts })
    }
}
