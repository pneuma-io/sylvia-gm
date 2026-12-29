//! The player sets an open question from the rules aside instead of answering it.
//!
//! One rule decides what happens to the action that was waiting, from what the Ruleset declares on
//! the question. A question with a `decline` option is an offer raised inside an action that goes on
//! without it: that option is taken, and the action goes on. Any other question belongs to the
//! action that asked it, and that action has not happened. An offer whose "no" is refused as well
//! drops the action too, so the player always gets past the question.
//!
//! A roll the player has seen is never taken back. Once the action has rolled dice, dropping it
//! would be a free second roll, so it is refused while the rules take any answer; when they take
//! none, the action is dropped after all. Where the question sits decides this, whatever its Ruleset
//! calls it: the action is carried out again up to its question, and either rolled by then or not.
//!
//! An action writes nothing until its questions are settled, so a dropped action has nothing to
//! give back: no slot, use or movement was spent, and its dice count for nothing. The saved result
//! keeps the question, the dice and what became of the action under `set_aside`, which the story
//! shows as its own entry and never as an answer.

use super::{
    admit, answered_on, choice_work, continued, earlier_answers, locked_package, owner_lane, refused,
    resolve_on, resumed_on, ActionError, ActionExecution, Answered, Decided, ExecuteFailure,
    ResolveMechanicsChoiceCommand,
};
use crate::authority::common::campaign_work;
use crate::authority::direct_actions::append_references;
use crate::common::rejected_with;
use crate::package_mechanic::RunNotes;
use serde_json::json;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    validate_authority_identity, ActionStatus, MechanicOutcome, MechanicsChoiceResolution,
    PendingMechanicsAction, SetMechanicsChoiceAsideCommand,
};
use sylvia_domain::mechanics_choices::{choice_payload, question_set_aside, SET_ASIDE_CODE};
use sylvia_engine::dice::RolledDie;
use sylvia_store::action_execution::ActionBasis;
use sylvia_store::actions::{ChoiceCommit, ChoiceEnd, CommitAction};
use sylvia_store::mechanics_choices::awaiting_receipt;
use sylvia_store::narration::NarrationState;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

/// What the Game Master reads of the action that was dropped.
const DROPPED_REASON: &str = "The player set this action's question aside, so the action has not happened. Nothing \
     was spent, nothing changed and its dice no longer count. Go on from here. Start this action again only if the \
     player asks for it or play cannot go on without it.";

/// What the player reads after "The question was not set aside: ", and the Game Master as the reason.
const ROLL_STANDS: &str =
    "The dice are already rolled, so the roll stands. Choose one of the answers to go on";

/// End the campaign's open question without an answer. The receipt is the action's: committed when
/// an offer was declined, failed when the action was dropped, or awaiting the next question the
/// action comes to. The same request again returns what it already did.
pub async fn set_mechanics_choice_aside(
    store: &StoreHandle,
    owner_id: &str,
    command: &SetMechanicsChoiceAsideCommand,
) -> Result<ActionExecution, ActionError> {
    let _operation = store.operation()?;
    let _work = choice_work(store, &command.campaign_id).await?;
    set_aside(store, owner_id, command).await
}

/// `question` set aside in the Game Master's own turn, because the player asked for it in words
/// instead of using the card. A question that has been settled since is left as it is.
pub async fn set_open_question_aside(
    store: &StoreHandle,
    owner_id: &str,
    session_id: &str,
    request_id: &str,
    question: &PendingMechanicsAction,
) -> Result<ActionExecution, ActionError> {
    let _operation = store.operation()?;
    let _work = campaign_work(store, &question.campaign_id).await?;
    let command = SetMechanicsChoiceAsideCommand {
        campaign_id: question.campaign_id.clone(),
        action_id: question.action_id.clone(),
        request_id: request_id.to_owned(),
        owner_id: owner_id.to_owned(),
        choice_id: question.choice.choice_id.clone(),
        choice_sequence: question.prior_answers.len() as i64,
        session_id: Some(session_id.to_owned()),
    };
    set_aside(store, owner_id, &command).await
}

/// The operation whose question was set aside, while that is the last thing the rules did.
///
/// The app takes an automatic step as soon as it is due. One whose question was just set aside
/// would only ask it again, so whoever takes those steps leaves this one to the Game Master until
/// something else has happened.
pub async fn dropped_last(store: &StoreHandle, campaign_id: &str) -> StoreResult<Option<String>> {
    let campaign_id = campaign_id.to_owned();
    store
        .call(move |store| {
            let last = store.last_action(&campaign_id)?;
            Ok(last.and_then(|(tool, receipt)| question_set_aside(&receipt).then_some(tool)))
        })
        .await
}

async fn set_aside(
    store: &StoreHandle,
    owner_id: &str,
    command: &SetMechanicsChoiceAsideCommand,
) -> Result<ActionExecution, ActionError> {
    checked(command)?;
    let _lane = owner_lane(store, &command.campaign_id).await;
    if command.owner_id != owner_id {
        return Err(refused(
            "WrongOwner",
            "wrong_owner",
            "Command owner does not hold this application authority",
        ));
    }
    let (owned, handle) = (command.clone(), store.clone());
    let execution = store
        .call(move |store| Ok(set_aside_on(store, handle.narration(), &owned)))
        .await?
        .map_err(|failure| match failure {
            ExecuteFailure::Domain(error) => ActionError::from(error),
            ExecuteFailure::Store(error) => error.into(),
        })?;
    if let ActionExecution::Receipt(receipt) = &execution {
        append_references(store, command.session_id.as_deref(), receipt).await?;
    }
    Ok(execution)
}

fn checked(command: &SetMechanicsChoiceAsideCommand) -> Result<(), ActionError> {
    let invalid =
        || rejected_with("Mechanics choice authority identity is invalid", "invalid_authority_identity");
    if !(0..64).contains(&command.choice_sequence) {
        return Err(invalid());
    }
    let mut identities = vec![
        (&command.campaign_id, "Campaign identity"),
        (&command.action_id, "Action identity"),
        (&command.request_id, "Mechanics choice resolution identity"),
        (&command.owner_id, "Application owner identity"),
        (&command.choice_id, "Mechanics choice identity"),
    ];
    identities.extend(command.session_id.iter().map(|session| (session, "Agent session identity")));
    for (value, label) in identities {
        validate_authority_identity(value, label, false).map_err(|_| invalid())?;
    }
    Ok(())
}

fn set_aside_on(
    store: &AuthorityStore,
    narration: &NarrationState,
    command: &SetMechanicsChoiceAsideCommand,
) -> Result<ActionExecution, ExecuteFailure> {
    if let Some(hit) = store.action_hit(&command.campaign_id, &command.action_id)? {
        let done = hit.receipt.result.get("set_aside").and_then(|record| record.get("request_id"));
        if done.and_then(Json::as_str) == Some(command.request_id.as_str())
            || declined_before(&hit.receipt.result, &command.request_id)
        {
            return Ok(ActionExecution::Receipt(hit.receipt));
        }
        return Err(settled());
    }
    let pending = store.pending_mechanics_action(&command.campaign_id)?;
    let Some(pending) = pending.filter(|pending| pending.action_id == command.action_id) else {
        return Err(settled());
    };
    if pending.prior_answers.iter().any(|answer| answer.resolution_id == command.request_id) {
        return Ok(ActionExecution::AwaitingChoice(awaiting_receipt(&pending)));
    }
    if pending.prior_answers.len() as i64 != command.choice_sequence
        || pending.choice.choice_id != command.choice_id
    {
        return Err(settled());
    }
    let basis = store.action_basis(&pending.campaign_id, &pending.turn_id)?;
    let mut notes = RunNotes::default();
    let declined = declined(store, command, &pending, &basis, &mut notes);
    notes.keep_ran_out(narration, &pending.package_id, &pending.tool_name);
    let refusal = match declined? {
        Declined::Done(execution) => return Ok(execution),
        Declined::NotAnOffer => None,
        Declined::Refused(reason) => Some(reason),
    };
    dropped(store, command, &pending, &basis, refusal)
}

/// The question on the card has already been settled.
fn settled() -> ExecuteFailure {
    ExecuteFailure::Domain(rejected_with(
        "This question has already been settled",
        "mechanics_choice_unavailable",
    ))
}

/// Whether a finished action's earlier questions include the offer `request_id` set aside.
fn declined_before(result: &JsonMap, request_id: &str) -> bool {
    result
        .get("mechanics_choice_answers")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .any(|answer| answer.get("resolution_id").and_then(Json::as_str) == Some(request_id))
}

enum Declined {
    Done(ActionExecution),
    NotAnOffer,
    /// The rules would not take the offer's "no", with their reason.
    Refused(String),
}

/// An offer's own "no", taken as the player's answer would be.
fn declined(
    store: &AuthorityStore,
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    basis: &ActionBasis,
    notes: &mut RunNotes,
) -> Result<Declined, ExecuteFailure> {
    let Some(decline) = pending.choice.decline.clone() else { return Ok(Declined::NotAnOffer) };
    let mut attempt = || -> Result<ActionExecution, ExecuteFailure> {
        let package = locked_package(&pending.package_id, &basis.package_lock)?;
        if package.version() != pending.package_version
            || package.sha256() != pending.package_sha256
            || !store.question_still_fits(pending, basis.campaign.revision)?
        {
            return Err(refused::<sylvia_domain::DomainError>(
                "StaleRevision",
                "stale_revision",
                "The game has changed since this question was asked",
            )
            .into());
        }
        let synthetic = continued(pending, &command.owner_id, basis.campaign.revision);
        admit(&synthetic, &basis.campaign, basis.turn_status)?;
        let (resolve, resolution) = with_option(command, pending, &decline);
        let record = Some(record(command, pending, "declined", None, None));
        let decided =
            resolve_on(store, pending, &resolve, &synthetic, basis, &package, resolution, record, notes)?;
        Ok(match decided {
            Decided::Awaiting(receipt) => ActionExecution::AwaitingChoice(receipt),
            Decided::Commit(commit) => ActionExecution::Receipt(store.commit_action(&commit)?),
        })
    };
    match attempt() {
        Ok(execution) => Ok(Declined::Done(execution)),
        // Whatever the rules or their saved basis refuse leaves the question open: the action is
        // dropped instead. Only a failing database stops the player here.
        Err(ExecuteFailure::Domain(error)) => Ok(Declined::Refused(error.message().to_owned())),
        Err(ExecuteFailure::Store(StoreError::Coded(error))) => Ok(Declined::Refused(error.message)),
        Err(error) => Err(error),
    }
}

/// `option` as the answer to the open question.
fn with_option(
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    option: &str,
) -> (ResolveMechanicsChoiceCommand, MechanicsChoiceResolution) {
    let resolve = ResolveMechanicsChoiceCommand {
        campaign_id: pending.campaign_id.clone(),
        action_id: pending.action_id.clone(),
        resolution_id: command.request_id.clone(),
        owner_id: command.owner_id.clone(),
        expected_revision: pending.basis_revision,
        choice_id: pending.choice.choice_id.clone(),
        option_id: option.to_owned(),
        session_id: pending.initiating_session_id.clone(),
        choice_sequence: command.choice_sequence,
    };
    let resolution = MechanicsChoiceResolution {
        choice_id: pending.choice.choice_id.clone(),
        option_id: option.to_owned(),
        expected_request: pending.choice.clone(),
        prior_answers: pending.prior_answers.clone(),
    };
    (resolve, resolution)
}

/// Whether the rules and the save take at least one answer to the open question, whether that
/// settles the action or brings its next question. Nothing is saved.
fn an_answer_works(
    store: &AuthorityStore,
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    basis: &ActionBasis,
) -> Result<bool, ExecuteFailure> {
    let Ok(package) = locked_package(&pending.package_id, &basis.package_lock) else { return Ok(false) };
    if package.version() != pending.package_version
        || package.sha256() != pending.package_sha256
        || !store.question_still_fits(pending, basis.campaign.revision)?
    {
        return Ok(false);
    }
    let synthetic = continued(pending, &command.owner_id, basis.campaign.revision);
    if admit(&synthetic, &basis.campaign, basis.turn_status).is_err() {
        return Ok(false);
    }
    for option in &pending.choice.options {
        let (resolve, resolution) = with_option(command, pending, &option.option_id);
        let notes = &mut RunNotes::default();
        let tried =
            match answered_on(store, pending, &resolve, &synthetic, basis, &package, resolution, None, notes)
            {
                Ok(Answered::Asks { .. }) => return Ok(true),
                Ok(Answered::Settles(commit)) => {
                    store.try_commit_action(&commit).map_err(ExecuteFailure::from)
                }
                Err(error) => Err(error),
            };
        match tried {
            Ok(()) => return Ok(true),
            // This answer is refused; another may not be.
            Err(ExecuteFailure::Domain(_) | ExecuteFailure::Store(StoreError::Coded(_))) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// The action that asked, saved as one that did not happen.
///
/// A roll the player has seen is never taken back this way: once the action has rolled dice, it is
/// dropped only when no answer to its question works. Otherwise the question stays, and an answer is
/// the way on.
fn dropped(
    store: &AuthorityStore,
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    basis: &ActionBasis,
    refusal: Option<String>,
) -> Result<ActionExecution, ExecuteFailure> {
    let dice = dice_before(store, command, pending, basis);
    let rolled = dice.as_ref().is_some_and(|dice| !dice.is_empty());
    if rolled && an_answer_works(store, command, pending, basis)? {
        return Err(ExecuteFailure::Domain(rejected_with(ROLL_STANDS, "roll_stands")));
    }
    let outcome = MechanicOutcome {
        result: map(json!({"status": "failed", "code": SET_ASIDE_CODE, "reason": DROPPED_REASON})),
        ..MechanicOutcome::default()
    };
    // The player's click stays the origin of a player action that was dropped.
    let outcome =
        crate::player_actions::retain_player_action_origin(outcome, pending.player_action_origin.as_ref());
    let receipt = store.commit_action(&CommitAction {
        campaign_id: pending.campaign_id.clone(),
        action_id: pending.action_id.clone(),
        idempotency_key: "pending-choice-resolution".into(),
        payload_hash: pending.payload_hash.clone(),
        expected_revision: basis.campaign.revision,
        writer: pending.writer,
        turn_id: pending.turn_id.clone(),
        package_id: pending.package_id.clone(),
        package_version: pending.package_version.clone(),
        package_sha256: pending.package_sha256.clone(),
        tool_name: pending.tool_name.clone(),
        parameters: pending.parameters.clone(),
        outcome,
        status: ActionStatus::Failed,
        choice_resolution: Some(ChoiceCommit {
            resolution_id: command.request_id.clone(),
            end: ChoiceEnd::Dropped {
                question: pending.choice.clone(),
                prior_answers: pending.prior_answers.clone(),
                record: record(command, pending, "dropped", dice.as_deref(), refusal),
            },
            session_id: command.session_id.clone(),
        }),
        campaign_file_commands: Vec::new(),
    })?;
    Ok(ActionExecution::Receipt(receipt))
}

/// The dice the action had rolled when it asked; `None` when the rules now come to another
/// question, so what they roll now is not what the player saw.
fn dice_before(
    store: &AuthorityStore,
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    basis: &ActionBasis,
) -> Option<Vec<RolledDie>> {
    let package = locked_package(&pending.package_id, &basis.package_lock).ok()?;
    if package.version() != pending.package_version || package.sha256() != pending.package_sha256 {
        return None;
    }
    let synthetic = continued(pending, &command.owner_id, basis.campaign.revision);
    let resumed = resumed_on(store, pending, &synthetic, basis, &package, earlier_answers(pending)).ok()?;
    resumed.tool.execute.dice_before(&resumed.context, &pending.choice)
}

fn map(value: Json) -> JsonMap {
    match value {
        Json::Object(map) => map,
        _ => unreachable!("written as an object above"),
    }
}

/// What the saved result keeps of the question, for the story's entry.
fn record(
    command: &SetMechanicsChoiceAsideCommand,
    pending: &PendingMechanicsAction,
    action: &str,
    dice: Option<&[RolledDie]>,
    refusal: Option<String>,
) -> JsonMap {
    let mut record = map(json!({
        "request_id": command.request_id,
        "question": choice_payload(&pending.choice),
        "action": action,
    }));
    if let Some(dice) = dice {
        let dice: Vec<Json> = dice
            .iter()
            .filter_map(|die| {
                Some(
                    json!({"sides": i64::try_from(die.sides).ok()?, "value": i64::try_from(die.value).ok()?}),
                )
            })
            .collect();
        record.insert("dice".into(), Json::Array(dice));
    }
    if let Some(refusal) = refusal {
        record.insert("decline_refused".into(), refusal.into());
    }
    record
}
