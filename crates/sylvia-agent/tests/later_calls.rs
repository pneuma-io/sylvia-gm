//! Several state-changing calls in one reply, run by `execute_tool_batch` on a traced batch of two
//! calls of one mechanic. A later call runs only while the GM still decides for the same actor,
//! every earlier call was carried out and the freshly listed catalog still offers it. A call that
//! is not run tells the model why and changes nothing, and a refused call leaves the round to be
//! corrected, so the turn goes on rather than ending half done.

mod common;

use common::{replay, session_context, session_record, tool, turn_state, Recorded};
use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_agent::owner_port::{OpeningReads, TurnOwner};
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_agent::provider_turn::decisions::tool_round_needs_correction;
use sylvia_agent::provider_turn::state::{ProviderTurnState, ToolCallAssembly};
use sylvia_agent::provider_turn::tool_batch::{execute_tool_batch, prepare_tool_batch, reconcile_tool_batch};
use sylvia_agent::provider_turn::{TurnEvents, TurnResult};
use sylvia_agent::session_loop::{ProviderControl, ProviderEvent, SessionProviderInput};
use sylvia_base::JsonMap;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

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

/// The session loop's side: every event kept, and each action answered in turn (`None`: it
/// committed; a map: the refusal written back).
struct Sink {
    events: Vec<J>,
    answers: Vec<Option<JsonMap>>,
}

impl TurnEvents for Sink {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, TurnResult<()>> {
        self.events.push(replay::event_json(&event));
        if let ProviderEvent::Action { feedback: Some(feedback), .. } = &event {
            assert!(!self.answers.is_empty(), "an action the case does not expect");
            feedback.set_rejection(self.answers.remove(0));
        }
        Box::pin(async { Ok(()) })
    }
}

impl Sink {
    fn actions(&self) -> Vec<&J> {
        self.events.iter().filter(|event| event["kind"] == "action").collect()
    }
}

const IDS: [&str; 5] = [
    "00000000000000000000000000000a01",
    "00000000000000000000000000000a02",
    "00000000000000000000000000000a03",
    "00000000000000000000000000000a04",
    "00000000000000000000000000000a05",
];
const FIRST_ACTION: &str = "action-00000000000000000000000000000a01";
const SECOND_CALL: &str = "standin-mechanic-2-variant-1";
const ACTOR: &str = "participant-ea75078be7d24b5219d86dea";

/// The traced batch: two calls of `d20_test` from one reply, the second superseded.
fn traced() -> J {
    replay::cases(include_str!("vectors/batch_vectors.json"))
        .into_iter()
        .find(|case| {
            case["phase"] == "execute_tool_batch"
                && case["variant"] == "two calls of the first tool"
                && case["after"]["locals"]["local_tool_results"][SECOND_CALL]["status"]
                    == "superseded_by_catalog_refresh"
        })
        .expect("the traced batch of two calls")
}

fn gm_boundary(actor: &str, revision: i64) -> J {
    json!({
        "owner": "gm", "actor_id": actor, "actor_name": "Actor", "actor_state": {},
        "campaign_revision": revision, "active_side_id": null, "focused_actor_id": actor,
        "eligible_actors": [{"actor_id": actor, "actor_name": "Actor", "actor_state": {}}],
        "preparation": null,
    })
}

fn call(name: &str, args: J, result: J) -> J {
    json!({"event": "call", "name": name, "args": args, "kwargs": {}, "result": result})
}

/// What one case changes: whether the round is a GM actor's decision, the owner reads after the
/// first call, the session loop's answers and whether the catalog still lists the mechanic.
struct Case {
    gm_actor_turn: bool,
    reads_after_first: Vec<J>,
    answers: Vec<Option<JsonMap>>,
    still_listed: bool,
}

struct Ran {
    state: ProviderTurnState,
    sink: Sink,
    adapter: ProviderSessionAdapter,
    input: SessionProviderInput,
    owner: Arc<Recorded>,
}

/// The traced head read the first call makes.
fn head(traced: &J) -> J {
    traced["events"].as_array().unwrap().iter().find(|event| event["name"] == "snapshot").unwrap().clone()
}

/// The traced head with `revision` and, as the action's canonical events, the first call's
/// committed terminal event.
fn head_after_commit(traced: &J, revision: i64) -> J {
    let mut read = head(traced);
    read["result"]["revision"] = json!(revision);
    let turn_id = traced["turn_id"].clone();
    read["result"]["events"] = json!([{
        "sequence": 1, "event_type": "action_committed", "turn_id": turn_id,
        "action_id": FIRST_ACTION, "safe_payload": {}, "visibility": "player_safe",
        "attempt_id": null, "attempt_ordinal": null,
    }]);
    read
}

fn refusal() -> JsonMap {
    json!({
        "status": "rejected", "code": "ruleset_precondition_failed", "state_changed": false,
        "reason": "The target is out of reach.",
    })
    .as_object()
    .cloned()
    .unwrap()
}

async fn run(case: Case) -> Ran {
    let mut ran = batch(case);
    let traced = traced();
    let turn_id = traced["turn_id"].as_str().unwrap();
    execute_tool_batch(&ran.adapter, &mut ran.state, &ran.input, turn_id, &mut ran.sink)
        .await
        .expect("the batch runs");
    assert!(ran.sink.answers.is_empty(), "an expected action was never submitted");
    ran
}

/// The traced batch before its calls are run.
fn batch(case: Case) -> Ran {
    let traced = traced();
    let mut reads = vec![head(&traced)];
    reads.extend(case.reads_after_first);
    let owner = Arc::new(Recorded::from_reads(reads));
    let ids = Arc::new(Mutex::new(IDS.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>()));
    let adapter = ProviderSessionAdapter::new(
        Arc::clone(&owner) as Arc<dyn OpeningReads>,
        Arc::new(Unused),
        traced["adapter"]["owner_id"].as_str().unwrap(),
        None,
        120.0,
        None,
        None,
        None,
        &common::traced_environment(Vec::new(), None),
    )
    .expect("an adapter")
    .with_turn_owner(Arc::clone(&owner) as Arc<dyn TurnOwner>, Arc::new(|_, _| Ok(Vec::new())))
    .with_record_warning(Arc::new(|_: &str| {}))
    .with_ids(Arc::new(move || {
        let mut ids = ids.lock().unwrap();
        assert!(!ids.is_empty(), "more identities drawn than the case gives");
        ids.remove(0)
    }));
    let mut before = traced["before"].clone();
    before["locals"].as_object_mut().unwrap().shift_remove("snapshot");
    if case.gm_actor_turn {
        before["decisions"]["gm_boundary_decision"] = json!(true);
        before["locals"]["decision_boundary"] = gm_boundary(ACTOR, 5);
    }
    let listed: Vec<_> = before["locals"]["current_catalog"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|listed| case.still_listed || listed["name"] != "d20_test")
        .map(tool)
        .collect();
    let recorded = &traced["input"];
    let input = SessionProviderInput::new(
        session_record(&recorded["session"]),
        session_context(&recorded["history"]),
        listed,
        Arc::new(ProviderControl::new()),
    );
    let state = turn_state::load(&before);
    let sink = Sink { events: Vec::new(), answers: case.answers };
    Ran { state, sink, adapter, input, owner }
}

/// The second call's result, which must say it was not run and changed nothing.
fn not_run(ran: &Ran) -> &JsonMap {
    let result = ran.state.locals.local_tool_results.get(SECOND_CALL).expect("the second call's result");
    assert_eq!(result["status"], "superseded_by_catalog_refresh");
    assert_eq!(result["state_changed"], false);
    assert!(!ran.state.locals.local_tool_failures.contains(SECOND_CALL), "not running is not a refusal");
    result
}

#[tokio::test]
async fn a_later_call_runs_while_the_same_actor_decides() {
    let traced = traced();
    let ran = run(Case {
        gm_actor_turn: true,
        reads_after_first: vec![
            call(
                "snapshot",
                json!([traced["before"]["locals"]["campaign_id"]]),
                head_after_commit(&traced, 6)["result"].clone(),
            ),
            call(
                "model_decision_boundary",
                json!([traced["before"]["locals"]["campaign_id"]]),
                gm_boundary(ACTOR, 6),
            ),
            call(
                "snapshot",
                json!([traced["before"]["locals"]["campaign_id"]]),
                head_after_commit(&traced, 6)["result"].clone(),
            ),
        ],
        answers: vec![None, None],
        still_listed: true,
    })
    .await;
    ran.owner.check("a later call runs");
    let actions = ran.sink.actions();
    assert_eq!(actions.len(), 2, "both calls of the reply ran");
    // The second ran against the state the first left, not the reply's snapshot.
    assert_eq!(actions[0]["action_command"]["expected_revision"], 5);
    assert_eq!(actions[1]["action_command"]["expected_revision"], 6);
    assert!(ran.state.locals.local_tool_results.is_empty(), "nothing was superseded");
}

#[tokio::test]
async fn a_refused_call_stops_the_rest_of_the_reply_and_the_turn_goes_on() {
    let mut ran = run(Case {
        gm_actor_turn: true,
        reads_after_first: Vec::new(),
        answers: vec![Some(refusal())],
        still_listed: true,
    })
    .await;
    ran.owner.check("a refused call stops the reply");
    assert_eq!(ran.sink.actions().len(), 1, "nothing after the refused call ran");
    let result = not_run(&ran).clone();
    assert_eq!(result["reason"], "earlier_call_not_carried_out");
    let instruction = result["instruction"].as_str().unwrap();
    assert!(instruction.starts_with("Not run, and nothing changed"), "{instruction}");
    // Both results go back to the model, and the round is one to correct: the GM is asked
    // again, so the player is never handed a turn whose later calls silently never happened.
    let traced = traced();
    let turn_id = traced["turn_id"].as_str().unwrap();
    reconcile_tool_batch(&ran.adapter, &mut ran.state, &ran.input, turn_id, &mut ran.sink)
        .await
        .expect("the batch reconciles");
    assert!(tool_round_needs_correction(&ran.state));
    assert!(!ran.state.progress.any_commit_in_exchange);
    let results = ran.sink.events.last().unwrap()["evidence"]["results"].as_array().unwrap().clone();
    assert_eq!(results.len(), 2, "each call has a result for the model");
    let second: J = serde_json::from_str(results[1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(second["reason"], "earlier_call_not_carried_out");
}

#[tokio::test]
async fn a_later_call_is_not_run_once_the_decision_moves() {
    let traced = traced();
    let campaign = traced["before"]["locals"]["campaign_id"].clone();
    let ran = run(Case {
        gm_actor_turn: true,
        reads_after_first: vec![
            call("snapshot", json!([campaign]), head_after_commit(&traced, 6)["result"].clone()),
            call("model_decision_boundary", json!([campaign]), gm_boundary("participant-another", 6)),
        ],
        answers: vec![None],
        still_listed: true,
    })
    .await;
    ran.owner.check("the decision moved");
    assert_eq!(ran.sink.actions().len(), 1);
    assert_eq!(not_run(&ran)["reason"], "decision_moved");
}

#[tokio::test]
async fn a_later_call_no_longer_offered_is_not_run() {
    let traced = traced();
    let campaign = traced["before"]["locals"]["campaign_id"].clone();
    let ran = run(Case {
        gm_actor_turn: true,
        reads_after_first: vec![
            call("snapshot", json!([campaign]), head_after_commit(&traced, 6)["result"].clone()),
            call("model_decision_boundary", json!([campaign]), gm_boundary(ACTOR, 6)),
        ],
        answers: vec![None],
        still_listed: false,
    })
    .await;
    ran.owner.check("no longer offered");
    assert_eq!(ran.sink.actions().len(), 1);
    assert_eq!(not_run(&ran)["reason"], "no_longer_offered");
}

#[tokio::test]
async fn outside_a_gm_actors_decision_one_operation_runs_per_snapshot() {
    let ran = run(Case {
        gm_actor_turn: false,
        reads_after_first: Vec::new(),
        answers: vec![None],
        still_listed: true,
    })
    .await;
    ran.owner.check("one operation per snapshot");
    assert_eq!(ran.sink.actions().len(), 1);
    let result = not_run(&ran);
    assert!(result.get("reason").is_none(), "the original result is unchanged");
    assert!(result["instruction"].as_str().unwrap().starts_with("Only one state-changing operation"));
}

/// A model server that gives two calls of one reply the same id: each result is kept under its call's
/// id, so the second call gets its own and neither takes the other's result.
#[tokio::test]
async fn calls_of_one_reply_that_share_an_id_are_told_apart() {
    let mut ran = batch(Case {
        gm_actor_turn: true,
        reads_after_first: Vec::new(),
        answers: Vec::new(),
        still_listed: true,
    });
    let made = ran.state.locals.ordered.clone();
    ran.state.locals.assemblies = (0..)
        .zip(made)
        .map(|(at, call)| (at, ToolCallAssembly { call_id: "call_0".into(), ..call }))
        .collect();
    let traced = traced();
    let turn_id = traced["turn_id"].as_str().unwrap();
    prepare_tool_batch(&ran.adapter, &mut ran.state, &ran.input, turn_id, &mut ran.sink).await.unwrap();
    let ids: Vec<&str> = ran.state.locals.ordered.iter().map(|call| call.call_id.as_str()).collect();
    assert_eq!(ids, ["call_0", &format!("call-{}", IDS[0])]);
    // The reply is saved with the same ids.
    let saved = ran.sink.events.iter().map(J::to_string).collect::<String>();
    assert!(saved.contains(ids[1]), "{saved}");
}
