//! Running offers through the real action queue, the player's way out afterwards, and the Game
//! Master stand-in for a decision only the GM makes. Each case starts from its situation's saved
//! campaign, restored into one open store.

use crate::common::{
    answer_pending, gm_call, message, revision, state, GmCall, ALLY, CAMPAIGN, ENEMY, HERO, OWNER, SESSION,
};
use crate::offers::{panel_source, Offer};
use crate::roles::Roles;
use crate::situations::{active_actor, active_participant, turn_open, Fixture};
use serde_json::{json, Value as J};
use std::path::Path;
use sylvia_app::action_sequences::{
    action_sequence, compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
};
use sylvia_app::authority::content_reads::catalog;
use sylvia_app::authority::direct_actions::player_action_availability;
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_base::JsonMap;
use sylvia_store::StoreHandle;

/// Model behaviours that stop the queue for a decision the Game Master makes.
const GM_DECISIONS: [&str; 2] = ["required_engine_transition", "required_ruleset_decision"];
/// How many value combinations the stand-in tries for one decision.
const STAND_IN_TRIES: usize = 64;
/// How many GM decisions in a row the stand-in makes before it calls the state a jam.
const STAND_IN_ROUNDS: usize = 6;

/// Whether a replay is printing what each step of the way out sees.
pub static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn trace(text: impl FnOnce() -> String) {
    if TRACE.load(std::sync::atomic::Ordering::Relaxed) {
        println!("  trace: {}", text());
    }
}

/// Puts the saved campaign back: the store stays open, its bytes are the fixture's again.
pub async fn restore(store: &StoreHandle, fixture: &Path) -> Result<(), String> {
    let fixture = fixture.to_owned();
    store
        .call(move |store| {
            let mut connection = rusqlite::Connection::open(store.database_path())?;
            connection.restore(rusqlite::MAIN_DB, &fixture, None::<fn(rusqlite::backup::Progress)>)?;
            Ok(())
        })
        .await
        .map_err(|error| format!("restoring the saved campaign: {error}"))
}

/// What one queue run left.
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub compose_refused: Option<String>,
    pub status: String,
    pub pause_reason: Option<String>,
    pub pause_summary: Option<String>,
    pub error: Option<String>,
    /// (status, error) per step.
    pub steps: Vec<(String, Option<String>)>,
    pub version: J,
}

fn read_run(queue: &JsonMap) -> Run {
    let text = |value: Option<&J>| value.and_then(J::as_str).map(str::to_owned);
    Run {
        compose_refused: None,
        status: text(queue.get("status")).unwrap_or_default(),
        pause_reason: text(queue.get("pause_reason")),
        pause_summary: text(queue.get("pause_summary")),
        error: text(queue.get("error")),
        steps: queue
            .get("steps")
            .and_then(J::as_array)
            .into_iter()
            .flatten()
            .map(|step| (text(step.get("status")).unwrap_or_default(), text(step.get("error"))))
            .collect(),
        version: queue.get("version").cloned().unwrap_or(J::Null),
    }
}

impl Run {
    /// The words the page shows for a stopped queue: none for a stop for the Game Master's
    /// decision (the page words that itself), otherwise the summary, or else the reason.
    pub fn shown_pause(&self) -> Option<&str> {
        let reason = self.pause_reason.as_deref()?;
        if reason.starts_with("Required Ruleset decision:") {
            return None;
        }
        self.pause_summary.as_deref().or(Some(reason))
    }

    pub fn committed(&self) -> usize {
        self.steps.iter().take_while(|(status, _)| status == "committed").count()
    }
}

pub async fn run_queue(store: &StoreHandle, sequence_id: &str, version: J, steps: Vec<J>) -> Run {
    let owner = AuthoritySequences::new(store, OWNER);
    let composed = compose_action_sequence(
        &owner,
        &ComposeRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: SESSION.into(),
            sequence_id: sequence_id.into(),
            expected_revision: J::from(revision(store).await),
            steps: J::Array(steps),
            expected_version: version,
        },
        false,
    )
    .await;
    let composed = match composed {
        Ok(composed) => composed,
        Err(error) => return Run { compose_refused: Some(message(&error)), ..Run::default() },
    };
    let ran = execute_action_sequence(
        &owner,
        &ExecuteRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: SESSION.into(),
            sequence_id: sequence_id.into(),
            expected_version: composed.get("version").cloned().unwrap_or(J::Null),
            confirmation: composed.get("confirmation").and_then(J::as_str).map(str::to_owned),
        },
        false,
    )
    .await;
    let run = match ran {
        Ok(queue) => read_run(&queue),
        Err(error) => {
            Run { error: Some(format!("execute refused: {}", message(&error))), ..read_run(&composed) }
        }
    };
    trace(|| {
        format!(
            "queue {sequence_id}: {} ({}) steps {:?} {}",
            run.status,
            run.pause_reason.clone().unwrap_or_default(),
            run.steps,
            run.error.clone().unwrap_or_default()
        )
    });
    run
}

async fn queue_now(store: &StoreHandle, sequence_id: &str) -> Result<Run, String> {
    let owner = AuthoritySequences::new(store, OWNER);
    action_sequence(&owner, SESSION, Some(sequence_id))
        .await
        .map(|queue| read_run(&queue.unwrap_or_default()))
        .map_err(|error| format!("reading the queue: {}", message(&error)))
}

/// The owner's availability verdict for each offer: (available, reason).
pub async fn availability(store: &StoreHandle, list: &[&Offer]) -> Result<Vec<(bool, String)>, String> {
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let requests: Vec<J> = list.iter().map(|offer| offer.request()).collect();
    let answer = player_action_availability(
        store,
        CAMPAIGN,
        revision(store).await,
        &J::Array(requests),
        &J::Array(Vec::new()),
    )
    .await
    .map_err(|error| message(&error))?;
    Ok(answer["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|result| (result["available"] == true, result["reason"].as_str().unwrap_or_default().to_owned()))
        .collect())
}

/// The End turn step, from the `end_turn_control` role, if the panels show that control.
pub fn end_turn_step(roles: &Roles, surfaces: &[J], id: &str) -> Option<J> {
    let control = roles.get("end_turn_control")?;
    let shown = surfaces.iter().any(|surface| {
        surface["id"] == control["surface"]
            && surface["actions"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|action| action["id"] == control["action"]))
    });
    shown.then(|| {
        json!({"step_id": id, "source": panel_source(&control["surface"], &control["action"]), "selection": {}})
    })
}

/// Whether an offer is the End turn control itself.
pub fn is_end_turn(roles: &Roles, offer: &Offer) -> bool {
    roles
        .get("end_turn_control")
        .is_some_and(|control| control["surface"] == offer.surface && control["action"] == offer.action)
}

/// Whether a step is the End turn control.
fn step_ends_turn(roles: &Roles, step: &J) -> bool {
    roles
        .get("end_turn_control")
        .is_some_and(|control| step["source"] == panel_source(&control["surface"], &control["action"]))
}

/// Whether the End turn control is lit.
pub fn end_turn_lit(roles: &Roles, surfaces: &[J]) -> bool {
    let Some(control) = roles.get("end_turn_control") else { return false };
    surfaces.iter().filter(|surface| surface["id"] == control["surface"]).any(|surface| {
        surface["actions"].as_array().is_some_and(|actions| {
            actions.iter().any(|action| action["id"] == control["action"] && action["available"] == true)
        })
    })
}

/// Whether the character's own turn is open.
pub async fn hero_turn_open(store: &StoreHandle, roles: &Roles) -> bool {
    let (_, now) = state(store).await;
    // With no turn_open role, the character's turn is open when it is asked to decide.
    active_participant(roles, &now) == Some(json!(HERO)) && turn_open(roles, &now) != Some(false)
}

/// How a run's way out went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exit {
    /// Nothing to leave: the run ended where it should.
    Clear,
    /// The player's own controls left it.
    Player,
    /// Only a Game Master decision left it (the tool named).
    NeedsGm(String),
    /// Nothing left it.
    Jam(String),
}

/// Values the stand-in tries for one parameter, from its declared type, or `None` if it can't
/// make one.
fn parameter_values(schema: &J, creatures: &[&str]) -> Option<Vec<J>> {
    if let Some(choices) = schema["enum"].as_array() {
        return Some(choices.clone());
    }
    if schema.get("x-sylvia-gm-reference").is_some() {
        return Some(creatures.iter().map(|id| json!(id)).collect());
    }
    match schema["type"].as_str()? {
        "boolean" => Some(vec![json!(true), json!(false)]),
        "integer" | "number" => Some(vec![schema.get("minimum").cloned().unwrap_or(json!(0))]),
        "array" => Some(vec![json!([])]),
        _ => None,
    }
}

/// Parameter sets for a decision tool: every combination of the values of the required
/// parameters the Game Master fills (not those hidden from the model, which the owner fills),
/// at most [`STAND_IN_TRIES`], in a fixed order.
fn decision_parameters(input_schema: &JsonMap, creatures: &[&str]) -> Result<Vec<J>, String> {
    let properties = input_schema.get("properties").and_then(J::as_object).cloned().unwrap_or_default();
    let required: Vec<String> = input_schema
        .get("required")
        .and_then(J::as_array)
        .map(|list| list.iter().filter_map(J::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let mut sets = vec![JsonMap::new()];
    for name in required {
        let schema = properties.get(&name).cloned().unwrap_or(J::Null);
        if schema["x-sylvia-gm-model-hidden"] == true {
            continue;
        }
        let options = parameter_values(&schema, creatures)
            .ok_or_else(|| format!("the stand-in can't make a value for {name}"))?;
        let mut next = Vec::new();
        for set in &sets {
            for option in &options {
                let mut set = set.clone();
                set.insert(name.clone(), option.clone());
                next.push(set);
            }
        }
        next.truncate(STAND_IN_TRIES);
        sets = next;
    }
    Ok(sets.into_iter().map(J::Object).collect())
}

/// One Game Master decision the rules are waiting for, made through the owner as the GM would:
/// from the tools the GM is shown now, each waiting one in turn, with each value set, until one
/// commits. Names the tool.
async fn stand_in(
    store: &StoreHandle,
    sequence: &mut usize,
    roles: &Roles,
    creatures: &[&str],
    decided: &[String],
) -> Result<String, String> {
    let tools =
        catalog(store, CAMPAIGN, false).await.map_err(|error| format!("reading the catalog: {error}"))?;
    let mut waiting: Vec<_> =
        tools.iter().filter(|tool| GM_DECISIONS.contains(&tool.model_behavior.as_str())).collect();
    // A decision may stay open to be changed, such as which weapon a Reaction uses: go on to the next one first.
    waiting.sort_by_key(|tool| decided.iter().filter(|made| **made == tool.name).count());
    trace(|| {
        format!(
            "GM decisions waiting: {:?}",
            waiting.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>()
        )
    });
    if waiting.is_empty() {
        return Err("nothing is waiting for a Game Master decision".into());
    }
    let mut refusals = Vec::new();
    for tool in &waiting {
        let sets = match decision_parameters(&tool.input_schema, creatures) {
            Ok(sets) => sets,
            Err(reason) => {
                refusals.push(format!("{}: {reason}", tool.name));
                continue;
            }
        };
        let mut last = String::new();
        for parameters in sets {
            match gm_call(store, sequence, &roles.package, &tool.name, &parameters).await {
                GmCall::Committed => {
                    trace(|| format!("stand-in: {} {parameters} committed", tool.name));
                    return Ok(tool.name.clone());
                }
                GmCall::Refused(reason) => last = reason,
            }
        }
        refusals.push(format!("{} refused every value the stand-in tried: {last}", tool.name));
    }
    Err(refusals.join("; "))
}

/// After End turn: the Game Master's ordinary move to the next creature, made by the stand-in,
/// until another creature's turn is open or the fight is over.
async fn hand_over(
    store: &StoreHandle,
    sequence: &mut usize,
    roles: &Roles,
    creatures: &[&str],
) -> Result<Vec<String>, String> {
    let mut decided: Vec<String> = Vec::new();
    for round in 0..=STAND_IN_ROUNDS {
        let (_, now) = state(store).await;
        match active_participant(roles, &now) {
            None => return Ok(decided),
            Some(active) if active.is_null() => return Ok(decided),
            Some(active) if active != json!(HERO) && turn_open(roles, &now) != Some(false) => {
                return Ok(decided)
            }
            Some(_) => {}
        }
        if round == STAND_IN_ROUNDS {
            break;
        }
        let tool = match stand_in(store, sequence, roles, creatures, &decided).await {
            Ok(tool) => tool,
            Err(reason) if decided.is_empty() => return Err(reason),
            Err(reason) => return Err(format!("after {}: {reason}", decided.join(", "))),
        };
        decided.push(tool);
        answer_pending(store, "hand-over").await?;
    }
    Err(format!("after {}, no other creature's turn is open", decided.join(", ")))
}

/// The player's way out of what a run left, then the Game Master stand-in. `raw` is the steps
/// that ran (End turn last on the character's own turn).
pub async fn way_out(
    store: &StoreHandle,
    roles: &Roles,
    fixture: &Fixture,
    sequence_id: &str,
    raw: &[J],
    surfaces: &[J],
) -> Exit {
    let own_turn = fixture.situation.own_turn();
    let mut creatures = vec![HERO, ENEMY];
    if fixture.ally {
        creatures.push(ALLY);
    }
    let mut sequence = 1000;
    let not_reached =
        |reason: String| Exit::Jam(format!("End turn doesn't reach the next creature's turn: {reason}"));
    // End turn committed: what's left is the Game Master's ordinary move to the next creature.
    if own_turn && end_committed(store, roles, sequence_id, raw).await {
        return match hand_over(store, &mut sequence, roles, &creatures).await {
            Ok(_) => Exit::Clear,
            Err(reason) => not_reached(reason),
        };
    }
    let done = |store: &StoreHandle| is_done(store.clone(), roles.clone(), sequence_id.to_owned(), own_turn);
    if done(store).await {
        return Exit::Clear;
    }
    // The player: answer any pending choice, then End turn after the committed steps.
    match answer_pending(store, "way-out").await {
        Ok(answered) => trace(|| format!("the player answered {answered} pending choices")),
        Err(blocked) => return Exit::Jam(blocked),
    }
    let mut player_tried = String::new();
    // No End turn control: a turn ends with the move that ends it, and the player's way on from
    // an open turn is any lit control.
    // A queue stopped at a turn boundary (not for a Game Master decision) has its rest set aside,
    // as the page does; the player chooses again on their next turn.
    if own_turn && roles.get("end_turn_control").is_none() {
        let queue = queue_now(store, sequence_id).await.unwrap_or_default();
        let stopped = queue.status == "paused" && queue.committed() < queue.steps.len();
        let gm_decision = stopped
            && queue
                .pause_reason
                .as_deref()
                .is_some_and(|reason| reason.starts_with("Required Ruleset decision:"));
        if !gm_decision {
            if !hero_turn_open(store, roles).await {
                return Exit::Player;
            }
            let now = crate::offers::offers(store, roles, fixture).await;
            return if now.offers.iter().any(|offer| offer.lit) {
                Exit::Player
            } else {
                Exit::Jam("the character is asked to decide and nothing is lit".into())
            };
        }
    }
    if own_turn && roles.get("end_turn_control").is_some() {
        match finish(store, roles, sequence_id, raw, surfaces, false).await {
            Ok(()) => {
                return match hand_over(store, &mut sequence, roles, &creatures).await {
                    Ok(_) => Exit::Player,
                    Err(reason) => not_reached(reason),
                }
            }
            Err(blocked) => player_tried = blocked,
        }
    } else if done(store).await {
        return Exit::Player;
    }
    // The Game Master stand-in, for a decision the player can't get past.
    let mut decided: Vec<String> = Vec::new();
    for _ in 0..STAND_IN_ROUNDS {
        match stand_in(store, &mut sequence, roles, &creatures, &decided).await {
            Ok(tool) => decided.push(tool),
            Err(reason) => {
                return Exit::Jam(if player_tried.is_empty() {
                    reason
                } else {
                    format!("{player_tried}; {reason}")
                })
            }
        }
        if answer_pending(store, "stand-in").await.is_err() {
            break;
        }
        if own_turn && roles.get("end_turn_control").is_some() {
            // The rest of the queue and End turn, or, if the rest is refused now, End turn alone.
            let resumed = match finish(store, roles, sequence_id, raw, surfaces, true).await {
                Ok(()) => Ok(()),
                Err(_) => finish(store, roles, sequence_id, raw, surfaces, false).await,
            };
            if resumed.is_ok() {
                return match hand_over(store, &mut sequence, roles, &creatures).await {
                    Ok(_) => Exit::NeedsGm(decided.join(", ")),
                    Err(reason) => not_reached(reason),
                };
            }
        } else if done(store).await {
            return Exit::NeedsGm(decided.join(", "));
        }
    }
    Exit::Jam(format!("{player_tried}; after {}, still not out", decided.join(", ")))
}

/// Whether every step of the run committed, End turn last.
async fn end_committed(store: &StoreHandle, roles: &Roles, sequence_id: &str, raw: &[J]) -> bool {
    let ends_with_end = raw.last().is_some_and(|step| step_ends_turn(roles, step));
    let Ok(run) = queue_now(store, sequence_id).await else { return false };
    ends_with_end && run.steps.len() == raw.len() && run.committed() == raw.len()
}

/// Nothing is left for the player: no pending choice, no queue stopped with steps still to run
/// (a stop after the last step is the Game Master's to settle and the page shows nothing for
/// it), and on the character's own turn the turn has ended.
async fn is_done(store: StoreHandle, roles: Roles, sequence_id: String, own_turn: bool) -> bool {
    let pending = store.call(|store| store.pending_mechanics_action(CAMPAIGN)).await.ok().flatten();
    let queue = queue_now(&store, &sequence_id).await.unwrap_or_default();
    let stopped = queue.status == "paused" && queue.committed() < queue.steps.len();
    pending.is_none() && !stopped && !(own_turn && hero_turn_open(&store, &roles).await)
}

/// Queues End turn after the committed steps. With `resume`, the steps after them that haven't
/// run yet (no error) go first, as after a Game Master decision.
async fn finish(
    store: &StoreHandle,
    roles: &Roles,
    sequence_id: &str,
    raw: &[J],
    surfaces: &[J],
    resume: bool,
) -> Result<(), String> {
    let run = queue_now(store, sequence_id).await?;
    trace(|| format!("End turn after {} committed steps (resume {resume})", run.committed()));
    let end = end_turn_step(roles, surfaces, "way-out-end").ok_or("no End turn control")?;
    let committed = run.committed().min(raw.len());
    let mut steps: Vec<J> = raw[..committed].to_vec();
    if resume {
        for (index, step) in raw.iter().enumerate().skip(committed) {
            let unrun =
                run.steps.get(index).is_none_or(|(status, error)| status != "committed" && error.is_none());
            if unrun && step["source"] != end["source"] {
                steps.push(step.clone());
            }
        }
    }
    steps.push(end);
    let after = run_queue(store, sequence_id, run.version, steps).await;
    trace(|| format!("End turn composed: {}", after.compose_refused.clone().unwrap_or_else(|| "yes".into())));
    if let Some(refused) = after.compose_refused {
        return Err(format!("composing End turn: {refused}"));
    }
    if after.steps.last().is_some_and(|(status, _)| status == "committed") {
        return Ok(());
    }
    Err(format!(
        "End turn: queue {} {} {}",
        after.status,
        after.pause_reason.unwrap_or_default(),
        after.steps.iter().rev().find_map(|(_, error)| error.clone()).unwrap_or_default()
    ))
}

/// Whether the fight can still be ended by the Game Master (the `end_fight` role).
pub async fn fight_can_end(store: &StoreHandle, roles: &Roles) -> Result<(), String> {
    let Some(call) = roles.get("end_fight").cloned() else { return Ok(()) };
    let (_, now) = state(store).await;
    if active_actor(roles, &now).is_none_or(|active| active.is_null()) {
        return Ok(());
    }
    let mut sequence = 2000;
    match gm_call(
        store,
        &mut sequence,
        &roles.package,
        call["tool"].as_str().unwrap_or_default(),
        &call["parameters"],
    )
    .await
    {
        GmCall::Committed => Ok(()),
        GmCall::Refused(reason) => Err(format!("the fight can't be ended: {reason}")),
    }
}
