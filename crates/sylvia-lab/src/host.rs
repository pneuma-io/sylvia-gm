//! What answers the player in the Lab: the fight's own rules, where the desktop app has its Game
//! Master. A response is saved the way the app saves one, so the page shows it the same way: the
//! request, then each committed call shown as it lands, then the end of the response. It ends where the
//! app's does too: where the player is owed a say before another turn begins, the story goes back to
//! them, and **Go on** lets that turn begin.

use crate::fight::{Call, Fight};
use serde_json::json;
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::content_reads::{catalog, CatalogTool};
use sylvia_app::authority::narration_attempts::{
    complete_narration_attempt, emit_narration_token, present_narration_to_session, start_narration_attempt,
    NarrationStart,
};
use sylvia_app::authority::turn_end::{gm_turn_up, open_turn, TurnUp};
use sylvia_app::authority::{player_reads, snapshots};
use sylvia_app::package_mechanic::take_player_facing_lines;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_commands::params::{field, store_error};
use sylvia_commands::CommandHost;
use sylvia_domain::authority::{
    ActionCommand, ActionStatus, ModelToolBehavior, ProseChannel, ResolveMechanicsChoiceCommand, WriterRole,
};
use sylvia_domain::session::SessionMessageKind;

/// Calls one response may commit before it counts as stuck.
const CALLS: usize = 40;
/// Choices one call may ask for.
const CHOICES: usize = 16;

/// One response while it runs.
#[derive(Debug, Clone)]
pub struct Response {
    campaign_id: String,
    session_id: String,
    turn_id: String,
    attempt_id: String,
    /// How many responses came before it.
    answered: usize,
    calls: usize,
    /// The creatures' turns that have come up in it, in order.
    turns_up: Vec<TurnUp>,
    /// The story goes back to the player: no further turn begins in this response.
    story_goes_back: bool,
}

impl Response {
    /// The Game Master's own work while the fight is set up, before the player has acted.
    pub fn of_setup(campaign_id: &str, session_id: &str, turn_id: &str) -> Self {
        let own = str::to_owned;
        Self {
            campaign_id: own(campaign_id),
            session_id: own(session_id),
            turn_id: own(turn_id),
            attempt_id: own("setup"),
            answered: 0,
            calls: 0,
            turns_up: Vec::new(),
            story_goes_back: false,
        }
    }

    pub fn attempt_id(&self) -> &str {
        &self.attempt_id
    }

    /// The next call's identity, while the response may still make one.
    fn next_identity(&self) -> CodedResult<String> {
        if self.calls == CALLS {
            return Err(refused(format!("the enemy's turn made {CALLS} calls and never came back")));
        }
        Ok(format!("{}-{}", self.attempt_id, self.calls))
    }
}

fn action_error(error: ActionError) -> CodedError {
    error.into_coded()
}

fn refused(message: impl Into<String>) -> CodedError {
    CodedError::rejected(message)
}

/// The campaign's revision and state now.
async fn head(host: &CommandHost, campaign_id: &str) -> CodedResult<(i64, JsonMap)> {
    let head = snapshots::campaign_head(&host.store, campaign_id).await.map_err(store_error)?;
    Ok((head.state.revision, head.state.state))
}

/// How the fight ended, once it has.
pub async fn ending(host: &CommandHost, fight: &Fight, campaign_id: &str) -> CodedResult<Json> {
    let (_, state) = head(host, campaign_id).await?;
    Ok(fight.at(&state).ending().map_or(Json::Null, Json::from))
}

/// Begin the response `submit_session_input` asks for: an answer to the player's own saved action, or
/// the turn that waited for them. Nobody here reads a message, so one sent at any other time is refused.
pub async fn begin(host: &CommandHost, params: &JsonMap, answered: usize) -> CodedResult<Response> {
    let action_id: Option<String> = field(params, "player_action_id")?;
    let session_id: String = field(params, "session_id")?;
    let automatic: bool = field(params, "automatic_response")?;
    let turn_id = if let Some(action_id) = &action_id {
        let basis =
            player_reads::player_action_response_basis(&host.store, &session_id, action_id, automatic)
                .await
                .map_err(store_error)?;
        basis.get("turn_id").and_then(Json::as_str).unwrap_or_default().to_owned()
    } else {
        let session = session_id.clone();
        if !host.store.call(move |store| store.story_went_back(&session)).await.map_err(store_error)? {
            return Err(refused("This fight has no Game Master to read a message"));
        }
        field(params, "turn_id")?
    };
    let session = host.store.session_context(&session_id).await.map_err(store_error)?.session;
    let campaign_id = session.campaign_id().unwrap_or_default().to_owned();
    let mut response = Response {
        campaign_id: campaign_id.clone(),
        session_id: session_id.clone(),
        turn_id: turn_id.clone(),
        attempt_id: field(params, "attempt_id")?,
        answered,
        calls: 0,
        turns_up: Vec::new(),
        story_goes_back: false,
    };
    let from =
        snapshots::campaign_head(&host.store, &campaign_id).await.map_err(store_error)?.last_event_sequence;
    let mut request = json!({
        "canonical_start_sequence": from,
        "input_id": response.attempt_id,
        "attempt_id": response.attempt_id,
        "turn_id": turn_id,
    });
    let kind = if action_id.is_some() {
        let answered: Vec<Json> = player_reads::player_action_context(&host.store, &campaign_id)
            .await
            .map_err(store_error)?
            .iter()
            .filter_map(|record| record.get("action_id").cloned())
            .collect();
        for name in ["kind", "event", "input_kind"] {
            request[name] = "player_action_response".into();
        }
        request["player_action_id"] = json!(action_id);
        request["player_action_ids"] = answered.into();
        request["automatic_response"] = automatic.into();
        SessionMessageKind::Evidence
    } else {
        request["input_kind"] = "user".into();
        request["text"] = field::<String>(params, "user_text")?.into();
        SessionMessageKind::User
    };
    let message_id: String = field(params, "message_id")?;
    append(host, &session_id, message_id, kind, request).await?;
    open(host, &response).await?;
    automatic_steps(host, &mut response).await?;
    Ok(response)
}

/// Open the response, so the page shows each thing it does as it lands.
async fn open(host: &CommandHost, response: &Response) -> CodedResult<()> {
    let start = NarrationStart {
        campaign_id: response.campaign_id.clone(),
        attempt_id: response.attempt_id.clone(),
        turn_id: response.turn_id.clone(),
        cancel: Box::new(|| {}),
        last_action_id: None,
        interruption_id: None,
    };
    start_narration_attempt(&host.store, start).await.map_err(action_error)?;
    present(host, response).await
}

/// Set the fight up in a new campaign: its calls, the story's first words, then the enemy's turns
/// until the player's first.
pub async fn set_up(host: &CommandHost, fight: &Fight, mut response: Response) -> CodedResult<()> {
    for (index, call) in fight.setup.iter().enumerate() {
        let (revision, _) = head(host, &response.campaign_id).await?;
        execute(host, &fight.package, &response, call, &format!("setup-call-{index}"), revision)
            .await?
            .map_err(|reason| refused(format!("setup call {index}, {}: {reason}", call.tool)))?;
    }
    open(host, &response).await?;
    say(host, &response, &fight.opening, None).await?;
    present(host, &response).await?;
    automatic_steps(host, &mut response).await?;
    while step(host, fight, &mut response).await? {}
    finish(host, fight, &response).await?;
    Ok(())
}

async fn append(
    host: &CommandHost,
    session_id: &str,
    message_id: String,
    kind: SessionMessageKind,
    content: Json,
) -> CodedResult<()> {
    let _operation = host.operation()?;
    let session_id = session_id.to_owned();
    let content = content.as_object().cloned().unwrap_or_default();
    host.store
        .call(move |store| store.append_agent_message(&session_id, &message_id, kind, &content, None))
        .await
        .map_err(store_error)?;
    Ok(())
}

/// Words for the story, shown with the next [`present`].
async fn say(host: &CommandHost, response: &Response, text: &str, blocks: Option<&Json>) -> CodedResult<()> {
    let (campaign, attempt) = (&response.campaign_id, &response.attempt_id);
    emit_narration_token(&host.store, campaign, attempt, ProseChannel::Talk, text, blocks)
        .await
        .map_err(action_error)
}

async fn present(host: &CommandHost, response: &Response) -> CodedResult<()> {
    present_narration_to_session(
        &host.store,
        &response.campaign_id,
        &response.attempt_id,
        &response.session_id,
    )
    .await
    .map_err(action_error)?;
    Ok(())
}

/// The steps the Ruleset marks as the engine's own, like opening the next creature's turn. The app
/// takes them as soon as they are due, before its Game Master decides anything, so they are shown with
/// the call that led to them. None is taken once the story goes back to the player.
async fn automatic_steps(host: &CommandHost, response: &mut Response) -> CodedResult<()> {
    loop {
        check_second_turn(host, response).await?;
        if response.story_goes_back {
            return Ok(());
        }
        let mut due: Vec<CatalogTool> = catalog(&host.store, &response.campaign_id, false)
            .await
            .map_err(store_error)?
            .into_iter()
            .filter(|tool| tool.model_behavior == ModelToolBehavior::RequiredEngineTransition)
            .collect();
        let Some(tool) = due.pop() else { return Ok(()) };
        if !due.is_empty() {
            return Err(refused("the Ruleset has more than one automatic step due"));
        }
        let players_turn = players_open_turn(host, response).await?;
        let (revision, _) = head(host, &response.campaign_id).await?;
        let call = Call { tool: tool.name, parameters: json!({}) };
        let identity = response.next_identity()?;
        execute(host, &tool.package_id, response, &call, &identity, revision)
            .await?
            .map_err(|reason| refused(format!("{}: {reason}", call.tool)))?;
        response.calls += 1;
        if let Some(actor_id) = players_turn {
            if players_open_turn(host, response).await?.as_ref() != Some(&actor_id) {
                go_back(host, response, &actor_id).await?;
            }
        }
        present(host, response).await?;
    }
}

/// The character the player controls whose turn is open, if one's is.
async fn players_open_turn(host: &CommandHost, response: &Response) -> CodedResult<Option<String>> {
    let open = open_turn(&host.store, &response.campaign_id).await.map_err(store_error)?;
    Ok(open.filter(|turn| turn.is_the_players).map(|turn| turn.actor_id))
}

/// A creature's turn that has come up in a second round, with no say for the player between the two,
/// waits for them.
async fn check_second_turn(host: &CommandHost, response: &mut Response) -> CodedResult<()> {
    if response.story_goes_back {
        return Ok(());
    }
    let up = gm_turn_up(&host.store, &response.campaign_id).await.map_err(store_error)?;
    let Some(up) = up else { return Ok(()) };
    let before = response.turns_up.iter().rfind(|turn| turn.actor_id == up.actor_id);
    if before.is_some_and(|before| before.round != up.round) {
        return go_back(host, response, &up.actor_id).await;
    }
    if response.turns_up.last() != Some(&up) {
        response.turns_up.push(up);
    }
    Ok(())
}

/// The story goes back to the player, because of `actor_id`'s turn. Saved as the app saves it, which is
/// where the page reads that the next turn waits.
async fn go_back(host: &CommandHost, response: &mut Response, actor_id: &str) -> CodedResult<()> {
    response.story_goes_back = true;
    let message_id = format!("{}-story-goes-back", response.attempt_id);
    let record =
        json!({"kind": "provider_story_goes_back", "turn_id": response.turn_id, "actor_id": actor_id});
    append(host, &response.session_id, message_id, SessionMessageKind::Evidence, record).await
}

/// The response's next call and the automatic steps it leads to, saved and shown. `false` once no
/// rule applies, the story goes back to the player or the fight has ended.
pub async fn step(host: &CommandHost, fight: &Fight, response: &mut Response) -> CodedResult<bool> {
    if response.story_goes_back {
        return Ok(false);
    }
    let (_, state) = head(host, &response.campaign_id).await?;
    if fight.at(&state).ending().is_some() {
        return Ok(false);
    }
    let calls = fight.at(&state).next_calls();
    if calls.is_empty() {
        return Ok(false);
    }
    let identity = response.next_identity()?;
    let mut refusals = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        // A call that fails inside the Ruleset is saved as failed, which moves the campaign on.
        let (revision, _) = head(host, &response.campaign_id).await?;
        match execute(host, &fight.package, response, call, &format!("{identity}-{index}"), revision).await? {
            Ok(lines) => {
                response.calls += 1;
                if !lines.is_empty() {
                    say(host, response, &lines.join("\n\n"), None).await?;
                }
                present(host, response).await?;
                automatic_steps(host, response).await?;
                return Ok(true);
            }
            Err(reason) => refusals.push(format!("{}: {reason}", call.tool)),
        }
    }
    Err(refused(format!("the Ruleset accepted none of the fight's calls: {}", refusals.join("; "))))
}

/// End the response with the fight's closing words and answer the request that began it. A fight that
/// has ended stops where it is, for the page to say how it ended.
pub async fn finish(host: &CommandHost, fight: &Fight, response: &Response) -> CodedResult<Json> {
    let (_, state) = head(host, &response.campaign_id).await?;
    if fight.at(&state).ending().is_some() {
        return complete(host, response).await;
    }
    let text = &fight.at(&state).closing(response.answered);
    let block = json!([{"kind": "narration", "text": text}]);
    say(host, response, text, Some(&block)).await?;
    present(host, response).await?;
    complete(host, response).await
}

/// End the response with nothing more to say.
pub async fn complete(host: &CommandHost, response: &Response) -> CodedResult<Json> {
    complete_narration_attempt(&host.store, &response.campaign_id, &response.attempt_id)
        .await
        .map_err(action_error)?;
    // The page reads nothing else of the reply.
    Ok(json!({"interruption": null}))
}

/// One call as the campaign's Game Master makes it, each choice it asks for answered with the first
/// option. Gives the lines the Ruleset chose for the player, which the app shows before the call's
/// result; the inner error is the Ruleset's refusal.
pub async fn execute(
    host: &CommandHost,
    package_id: &str,
    response: &Response,
    call: &Call,
    identity: &str,
    revision: i64,
) -> CodedResult<Result<Vec<String>, String>> {
    let command = ActionCommand {
        campaign_id: response.campaign_id.clone(),
        action_id: identity.to_owned(),
        idempotency_key: identity.to_owned(),
        owner_id: host.owner_id.clone(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: response.turn_id.clone(),
        package_id: package_id.to_owned(),
        tool_name: call.tool.clone(),
        parameters: call.parameters.as_object().cloned().unwrap_or_default(),
        initiating_session_id: Some(response.session_id.clone()),
    };
    let mut execution = execute_action(&host.store, &host.owner_id, &command).await;
    for answer in 0..CHOICES {
        match execution {
            Ok(ActionExecution::Receipt(receipt)) if receipt.status == ActionStatus::Committed => {
                return Ok(Ok(take_player_facing_lines(&mut Json::Object(receipt.result))))
            }
            Ok(ActionExecution::Receipt(receipt)) => {
                return Ok(Err(Json::Object(receipt.result).to_string()))
            }
            Err(ActionError::Domain(error)) => return Ok(Err(error.message().to_owned())),
            Err(error) => return Err(action_error(error)),
            Ok(ActionExecution::AwaitingChoice(awaiting)) => {
                let Some(option) = awaiting.choice.options.first() else {
                    return Err(refused("a choice with no option"));
                };
                let resolution = ResolveMechanicsChoiceCommand {
                    campaign_id: response.campaign_id.clone(),
                    action_id: awaiting.action_id.clone(),
                    resolution_id: format!("{identity}-choice-{answer}"),
                    owner_id: host.owner_id.clone(),
                    expected_revision: head(host, &response.campaign_id).await?.0,
                    choice_id: awaiting.choice.choice_id.clone(),
                    option_id: option.option_id.clone(),
                    session_id: None,
                    choice_sequence: awaiting.choice_sequence,
                };
                execution = resolve_mechanics_choice(&host.store, &host.owner_id, &resolution).await;
            }
        }
    }
    Err(refused(format!("{} asked for more than {CHOICES} choices", call.tool)))
}
