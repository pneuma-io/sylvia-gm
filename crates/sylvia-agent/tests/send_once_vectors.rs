//! The GM's request sends each thing once. These tests check the request Sylvia builds:
//! a repeated part is left out (or sent as a change), and every reset that drops the earlier
//! copy from the request brings back the full form.

use serde_json::{json, Value as Json};
use std::sync::{Arc, Mutex};
use sylvia_agent::context_ledger::journal::native_record;
use sylvia_agent::context_ledger::ledger::{ContextLedger, WireFrame, CARRY_EACH_PART};
use sylvia_agent::context_ledger::tools::{CALLABLE_ADDED, CALLABLE_CHANGE_NOTE, CALLABLE_REMOVED};
use sylvia_agent::context_ledger::{Deferral, Tagged, LEDGER_KEY, STABLE_KEY};
use sylvia_agent::provider_session::control_texts::gm_decision_control_message;
use sylvia_agent::tool_loader::{read_result, tool_name};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ModelDecisionActor, ModelDecisionBoundary, ModelDecisionOwner};

fn map(value: Json) -> JsonMap {
    value.as_object().cloned().expect("an object")
}

fn decision(actor_state: Json, eligible: &[(&str, Json)]) -> ModelDecisionBoundary {
    ModelDecisionBoundary {
        owner: ModelDecisionOwner::Gm,
        actor_id: Some("npc-1".into()),
        actor_name: Some("Npc One".into()),
        actor_state: map(actor_state),
        campaign_revision: 4,
        active_side_id: Some("side-npc".into()),
        focused_actor_id: Some("npc-1".into()),
        eligible_actors: eligible
            .iter()
            .map(|(id, state)| ModelDecisionActor {
                actor_id: (*id).into(),
                actor_name: format!("Name of {id}"),
                actor_state: map(state.clone()),
            })
            .collect(),
        preparation: None,
    }
}

/// The JSON part of a control message: the text between its first line and its instruction.
fn data_of(message: &JsonMap) -> Json {
    let content = message["content"].as_str().expect("a text message");
    let start = content.find('{').expect("a JSON part");
    let mut stream = serde_json::Deserializer::from_str(&content[start..]).into_iter::<Json>();
    stream.next().expect("one value").expect("valid JSON")
}

#[test]
fn decision_request_sends_the_acting_creatures_state_once() {
    let state = json!({"hit_points": 7, "conditions": ["prone"], "position": {"x": 3, "y": 4}});
    let message = gm_decision_control_message(&decision(state.clone(), &[("npc-1", state.clone())]));
    let data = data_of(&message);
    assert!(data.get("actor_state").is_none(), "the top-level copy is left out: {data}");
    assert_eq!(data["actor_id"], "npc-1");
    assert_eq!(data["eligible_actors"][0]["actor_state"], state, "the eligible actor keeps its state");
    let content = message["content"].as_str().unwrap();
    assert_eq!(content.matches("\"hit_points\"").count(), 1, "the state is in the message once");
}

#[test]
fn decision_request_keeps_a_state_no_eligible_actor_carries() {
    let state = json!({"hit_points": 7, "conditions": ["prone"]});
    // The active actor is not eligible.
    let data = data_of(&gm_decision_control_message(&decision(state.clone(), &[("npc-2", json!({}))])));
    assert_eq!(data["actor_state"], state);
    // The active actor is eligible, but its eligible view differs (a narrower view).
    let data = data_of(&gm_decision_control_message(&decision(
        state.clone(),
        &[("npc-1", json!({"hit_points": 7}))],
    )));
    assert_eq!(data["actor_state"], state);
    assert_eq!(data["eligible_actors"][0]["actor_state"], json!({"hit_points": 7}));
    // No eligible actors at all.
    let data = data_of(&gm_decision_control_message(&decision(state.clone(), &[])));
    assert_eq!(data["actor_state"], state);
}

// ── the callable-tools record (change 4) ──────────────────────────────────────────────────

const CALLABLE: &str = "SYLVIA_GM_CALLABLE_TOOLS";

fn tool(name: &str) -> JsonMap {
    map(json!({"type": "function", "function": {
        "name": name, "description": format!("Operation {name}."),
        "parameters": {"type": "object", "properties": {}},
    }}))
}

/// Forty listed tools, as a long Ruleset list is, with names as long as a Ruleset's.
fn catalog() -> Vec<JsonMap> {
    (0..40).map(|index| tool(&format!("tool_5e1d_resolve_{index:02}_operation"))).collect()
}

/// The catalog without the tools numbered in `withheld`.
fn offered(withheld: &[usize]) -> Vec<JsonMap> {
    catalog()
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !withheld.contains(index))
        .map(|(_, tool)| tool)
        .collect()
}

/// Half the catalog callable (20 of 40, so the full record names twenty tools), and `also`
/// withheld besides.
fn half(also: &[usize]) -> Vec<JsonMap> {
    let mut withheld: Vec<usize> = (20..40).collect();
    withheld.extend_from_slice(also);
    offered(&withheld)
}

fn canonical(turns: usize) -> Vec<Tagged> {
    let mut messages = vec![Tagged::with(
        map(json!({"role": "system", "content": "You are the Game Master."})),
        STABLE_KEY,
        json!(true),
    )];
    for turn in 0..turns {
        messages.push(Tagged::plain(map(json!({"role": "user", "content": format!("Player turn {turn}.")}))));
    }
    messages
}

/// A route's ledger and the journal records it has saved.
struct Route {
    ledger: ContextLedger,
    saved: Arc<Mutex<Vec<Json>>>,
    fixed: bool,
}

impl Route {
    fn new(transport: &str, fixed: Option<Vec<JsonMap>>, deferral: Option<Deferral>) -> Self {
        Self::with_saved(transport, fixed, deferral, Arc::default())
    }

    fn with_saved(
        transport: &str,
        fixed: Option<Vec<JsonMap>>,
        deferral: Option<Deferral>,
        saved: Arc<Mutex<Vec<Json>>>,
    ) -> Self {
        let fixed_given = fixed.is_some();
        let core = deferral.map(|_| ["tool_5e1d_resolve_00_operation".to_owned()].into_iter().collect());
        let counter = Arc::new(Mutex::new(0_u32));
        let ledger = ContextLedger::new(
            "session-968",
            None,
            Some(transport.to_owned()),
            fixed,
            core,
            deferral,
            Arc::new(move || {
                let mut next = counter.lock().unwrap();
                *next += 1;
                format!("journal-record-{next}")
            }),
        );
        Self { ledger, saved, fixed: fixed_given }
    }

    /// A route whose list grows with what each request offers (no fixed catalog).
    fn fixed_free(&self) -> bool {
        !self.fixed
    }

    /// One request offering `tools`; its record is saved and the frame committed.
    fn request(&mut self, context: &str, turns: usize, tools: &[JsonMap]) -> WireFrame {
        self.request_with(context, &canonical(turns), tools)
    }

    /// One request of `messages` offering `tools`; its record is saved and the frame committed.
    fn request_with(&mut self, context: &str, messages: &[Tagged], tools: &[JsonMap]) -> WireFrame {
        let saved = Arc::clone(&self.saved);
        let records = move || saved.lock().unwrap().clone();
        let frame = self.ledger.plan(messages, context, &records, Some(tools), true, false).expect("a frame");
        if let Some(record) = &frame.record {
            self.saved.lock().unwrap().push(Json::Object(record.clone()));
        }
        self.ledger.commit(&frame);
        if self.ledger.transport.as_deref() == Some("claude_code") {
            // The kept Claude Code process's records for this request, collected and saved as
            // the route does (`ledger_route`), so the next request continues the generation.
            let boundary = frame.state.entries.len();
            let saved =
                native_record(&frame.state, "native-968", None, boundary, "collected", None, &[], None);
            self.saved.lock().unwrap().push(Json::Object(saved));
            let mut native = JsonMap::new();
            native.insert("status".into(), "collected".into());
            native.insert("records".into(), Json::Array(Vec::new()));
            self.ledger.state.as_mut().unwrap().native.insert(boundary as i64, native);
        }
        frame
    }
}

/// The callable-tools records a frame appended, in order.
fn callable_records(frame: &WireFrame, before: usize) -> Vec<String> {
    frame.state.entries[before..]
        .iter()
        .filter(|entry| entry.get("l").and_then(Json::as_str) == Some(CALLABLE))
        .map(|entry| entry["m"]["content"].as_str().unwrap().to_owned())
        .collect()
}

fn is_change(record: &str) -> bool {
    record.contains(CALLABLE_CHANGE_NOTE)
}

/// Every route the ledger serves a callable record on: plain API (system role), a lifting
/// transport (sealed user record), a fixed catalog with argument choices, and Sylvia's loader
/// (Claude Code's kept process and local models).
fn routes() -> Vec<(&'static str, Route)> {
    vec![
        ("openai_responses", Route::new("openai_responses", None, None)),
        ("anthropic_messages", Route::new("anthropic_messages", None, None)),
        ("chatgpt fixed catalog", Route::new("codex_app_server", Some(catalog()), None)),
        ("claude_code loader", Route::new("claude_code", Some(catalog()), Some(Deferral::Loader))),
        ("ollama loader", Route::new("ollama_native", Some(catalog()), Some(Deferral::Loader))),
    ]
}

/// Ten of the forty callable (the full record names those ten), without the ones in `also`.
fn ten(also: &[usize]) -> Vec<JsonMap> {
    first(10, &[])
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !also.contains(index))
        .map(|(_, tool)| tool)
        .collect()
}

#[test]
fn callable_tools_after_the_first_full_list_are_sent_as_a_change() {
    for (name, mut route) in routes() {
        // The whole catalog offered once, so a route whose list grows with what it is offered
        // lists all forty, as a fixed catalog does.
        let all = route.request("context-1", 1, &catalog());
        let before = all.state.entries.len();
        let opening = route.request("context-1", 1, &ten(&[]));
        let records = callable_records(&opening, before);
        assert_eq!(records.len(), 1, "{name}: one full record");
        assert!(!is_change(&records[0]), "{name}: the first record is full: {}", records[0]);
        let full_len = records[0].len();

        let before = opening.state.entries.len();
        let second = route.request("context-1", 2, &ten(&[7]));
        let records = callable_records(&second, before);
        assert_eq!(records.len(), 1, "{name}: one record for the change");
        assert!(is_change(&records[0]), "{name}: sent as a change: {}", records[0]);
        assert!(records[0].contains(CALLABLE_REMOVED), "{name}: {}", records[0]);
        assert!(records[0].contains("07_operation"), "{name}: {}", records[0]);
        assert!(!records[0].contains(CALLABLE_ADDED), "{name}: {}", records[0]);
        assert!(records[0].len() < full_len, "{name}: the change is shorter than the list: {}", records[0]);

        // Unchanged: nothing is appended.
        let before = second.state.entries.len();
        let same = route.request("context-1", 3, &ten(&[7]));
        assert!(callable_records(&same, before).is_empty(), "{name}: unchanged sends nothing");

        // The next change builds on the change before it: 7 is callable again, 9 is withdrawn.
        let before = same.state.entries.len();
        let third = route.request("context-1", 4, &ten(&[9]));
        let records = callable_records(&third, before);
        assert_eq!(records.len(), 1, "{name}");
        assert!(is_change(&records[0]), "{name}: {}", records[0]);
        assert_eq!(named(&records[0], CALLABLE_ADDED), ["07"], "{name}: {}", records[0]);
        assert_eq!(named(&records[0], CALLABLE_REMOVED), ["09"], "{name}: {}", records[0]);
        // A tool the full list withheld is named as added.
        let before = third.state.entries.len();
        let fourth = route.request("context-1", 5, &first(10, &[20]));
        let records = callable_records(&fourth, before);
        assert!(is_change(&records[0]), "{name}: {}", records[0]);
        assert_eq!(named(&records[0], CALLABLE_ADDED), ["09", "20"], "{name}: {}", records[0]);
    }
}

/// The tool numbers a change record names after `opening`.
fn named(record: &str, opening: &str) -> Vec<String> {
    let Some(start) = record.find(opening) else { return Vec::new() };
    let list = &record[start + opening.len()..];
    list[..list.find('.').unwrap_or(list.len())]
        .split(", ")
        .map(|name| name.trim_start_matches("tool_5e1d_resolve_").trim_end_matches("_operation").to_owned())
        .collect()
}

#[test]
fn a_tool_added_then_withdrawn_is_named_as_withdrawn() {
    for (name, mut route) in routes() {
        route.request("context-1", 1, &catalog());
        let full = route.request("context-1", 1, &ten(&[]));
        let before = full.state.entries.len();
        let added = route.request("context-1", 2, &first(10, &[20]));
        let records = callable_records(&added, before);
        assert_eq!(named(&records[0], CALLABLE_ADDED), ["20"], "{name}: {}", records[0]);
        // Back to the full record's set: a short change that withdraws the added tool, never
        // the full list again and never silence.
        let before = added.state.entries.len();
        let back = route.request("context-1", 3, &ten(&[]));
        let records = callable_records(&back, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert!(is_change(&records[0]), "{name}: {}", records[0]);
        assert_eq!(named(&records[0], CALLABLE_REMOVED), ["20"], "{name}: {}", records[0]);
        assert!(!records[0].contains(CALLABLE_ADDED), "{name}: {}", records[0]);
    }
}

#[test]
fn a_change_bigger_than_the_list_sends_the_list() {
    let mut route = Route::new("openai_responses", None, None);
    let first = route.request("context-1", 1, &offered(&[]));
    let before = first.state.entries.len();
    // Thirty withdrawn: the full record names the ten still callable, shorter than a change.
    let withheld: Vec<usize> = (10..40).collect();
    let next = route.request("context-1", 2, &offered(&withheld));
    let records = callable_records(&next, before);
    assert_eq!(records.len(), 1);
    assert!(!is_change(&records[0]), "the full list: {}", records[0]);
    assert!(records[0].contains("only these listed tools can be called"));
    // The new full record is the base of the next change.
    let before = next.state.entries.len();
    let after = route.request("context-1", 3, &offered(&(11..40).collect::<Vec<_>>()));
    let records = callable_records(&after, before);
    assert!(is_change(&records[0]) || records[0].len() < 400, "{}", records[0]);
}

/// The first `count` catalog tools, and the ones numbered in `also`.
fn first(count: usize, also: &[usize]) -> Vec<JsonMap> {
    catalog()
        .into_iter()
        .enumerate()
        .filter(|(index, _)| *index < count || also.contains(index))
        .map(|(_, tool)| tool)
        .collect()
}

#[test]
fn a_longer_list_keeps_the_change_only_under_a_record_that_names_the_callable() {
    for (name, mut route) in routes().into_iter().filter(|(_, route)| route.fixed_free()) {
        // The list grows as tools are offered (the API's appended definitions).
        route.request("context-1", 1, &first(20, &[]));
        let base = route.request("context-1", 2, &first(5, &[]));
        let records = callable_records(&base, 0);
        let full = records.last().unwrap();
        assert!(full.contains("only these listed tools can be called"), "{name}: {full}");
        // A newly listed tool that is callable: the record named only the callable, so it still
        // holds for the longer list and the new tool is named as added.
        // Both later steps belong to the same response (no new player message).
        let before = base.state.entries.len();
        let longer = route.request("context-1", 2, &first(5, &[20]));
        let records = callable_records(&longer, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert!(is_change(&records[0]), "{name}: {}", records[0]);
        assert!(
            records[0].contains(CALLABLE_ADDED) && records[0].contains("20_operation"),
            "{name}: {}",
            records[0]
        );
        // The list grows again in the same response: the change builds on the one before (its
        // full record still names only the callable), so it names the new tool.
        let before = longer.state.entries.len();
        let again = route.request("context-1", 2, &first(5, &[20, 21]));
        let records = callable_records(&again, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert!(is_change(&records[0]), "{name}: {}", records[0]);
        assert_eq!(named(&records[0], CALLABLE_ADDED), ["21"], "{name}: {}", records[0]);
    }
    for (name, mut route) in routes().into_iter().filter(|(_, route)| route.fixed_free()) {
        // A record that says "every listed tool ... except" would let a newly listed tool read as
        // callable, so a longer list sends the full record.
        let base = route.request("context-1", 1, &first(20, &[]));
        assert!(callable_records(&base, 0).last().unwrap().contains("every tool listed"), "{name}");
        let before = base.state.entries.len();
        let longer = route.request("context-1", 2, &first(18, &[20]));
        let records = callable_records(&longer, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert!(!is_change(&records[0]), "{name}: the full list: {}", records[0]);
    }
}

#[test]
fn every_reset_brings_back_the_full_list() {
    // A new epoch (another request context).
    let mut route = Route::new("openai_responses", None, None);
    route.request("context-1", 1, &offered(&[]));
    let frame = route.request("context-2", 1, &offered(&[7]));
    let records = callable_records(&frame, 0);
    assert_eq!(records.len(), 1);
    assert!(!is_change(&records[0]), "a new epoch sends the full list: {}", records[0]);

    // A new generation (compaction or a rebase restarts the journal).
    let mut route = Route::new("openai_responses", None, None);
    route.request("context-1", 1, &offered(&[]));
    route.ledger.request_rebase();
    let frame = route.request("context-1", 2, &offered(&[7]));
    let records = callable_records(&frame, 0);
    assert!(
        !records.is_empty() && !is_change(&records[0]),
        "a new generation sends the full list: {records:?}"
    );

    // A fresh Claude Code process whose rebuilt request has lost the base list: the
    // kept process's records are lost, so a new generation starts with the full list.
    let mut route = Route::new("claude_code", Some(catalog()), Some(Deferral::Loader));
    route.request("context-1", 1, &catalog());
    route.request("context-1", 1, &ten(&[]));
    let kept = route.request("context-1", 2, &ten(&[7]));
    let before = kept.state.entries.len();
    assert!(is_change(callable_records(&kept, 0).last().unwrap()), "the kept process gets the change");
    route.ledger.state.as_mut().unwrap().native.clear();
    let fresh = route.request("context-1", 3, &ten(&[9]));
    let records = callable_records(&fresh, 0);
    assert!(fresh.state.entries.len() <= before, "a new generation");
    assert!(
        !records.is_empty() && !is_change(&records[0]),
        "a fresh process gets the full list: {records:?}"
    );
    // The new generation offers this request's tools, as a first request offering them does:
    // not every tool sent so far, which on the loader would offer `call_mechanic` itself.
    let mut first = Route::new("claude_code", Some(catalog()), Some(Deferral::Loader));
    let clean = first.request("context-1", 3, &ten(&[9]));
    assert_eq!(records, callable_records(&clean, 0), "a fresh process offers what this request offers");

    // A journal reload keeps the base it saved: the change still applies to a list the
    // reloaded request holds.
    let saved: Arc<Mutex<Vec<Json>>> = Arc::default();
    let mut route = Route::with_saved("openai_responses", None, None, Arc::clone(&saved));
    route.request("context-1", 1, &half(&[]));
    let mut reloaded = Route::with_saved("openai_responses", None, None, saved);
    let frame = reloaded.request("context-1", 2, &half(&[7]));
    let records = callable_records(&frame, 0);
    assert_eq!(records.len(), 2, "the reloaded request holds the full list and the change: {records:?}");
    assert!(!is_change(&records[0]) && is_change(&records[1]), "{records:?}");

    // A journal saved before views were kept has no view on its entries: the full list again.
    let mut route = Route::new("openai_responses", None, None);
    let first = route.request("context-1", 1, &half(&[]));
    let mut state = first.state.clone();
    for entry in &mut state.entries {
        entry.shift_remove("v");
        entry.shift_remove("d");
    }
    route.ledger.state = Some(state);
    let before = first.state.entries.len();
    let saved: Vec<Json> = Vec::new();
    let records_fn = move || saved.clone();
    let frame = route
        .ledger
        .plan(&canonical(2), "context-1", &records_fn, Some(&half(&[7])), false, false)
        .expect("a frame");
    let records = callable_records(&frame, before);
    assert_eq!(records.len(), 1);
    assert!(!is_change(&records[0]), "an old journal sends the full list: {}", records[0]);
}

// ── creature records the request already holds (change 5) ─────────────────────────────────

fn goblin(hit_points: u32) -> Json {
    json!({"name": "Goblin", "hit_points": hit_points, "position": {"x": 2, "y": 5}, "conditions": []})
}

/// The request's campaign state, holding `entities`.
fn state_record(entities: Json) -> Tagged {
    let state = json!({"campaign": {"revision": 4}, "campaign_state": {"ruleset_owned_values": {"srd.entities": entities}}});
    Tagged::plain(map(json!({
        "role": "system",
        "content": format!("SYLVIA_GM_FRESH_CAMPAIGN_STATE (application data):\n{}", serde_json::to_string(&state).unwrap()),
    })))
}

/// A player turn, the GM's mechanic call and its result carrying `current_entities`, then any
/// `more` host records and the campaign state.
fn after_a_result(current_entities: Json, state: Json, more: Vec<Tagged>) -> Vec<Tagged> {
    let mut messages = canonical(1);
    messages.push(Tagged::plain(map(json!({"role": "assistant", "content": null, "tool_calls": [
        {"id": "call-1", "type": "function", "function": {"name": "tool_5e1d_resolve_01_operation", "arguments": "{}"}},
    ]}))));
    let result = json!({"action_id": "action-1", "campaign_revision": 4, "current_entities": current_entities, "result": {"status": "committed"}});
    messages.push(Tagged::plain(map(json!({
        "role": "tool", "tool_call_id": "call-1", "name": "tool_5e1d_resolve_01_operation",
        "content": serde_json::to_string(&result).unwrap(),
    }))));
    messages.extend(more);
    messages.push(state_record(state));
    messages
}

/// The `current_entities` of the journaled mechanic result (`null` when left out).
fn journaled_entities(frame: &WireFrame) -> Json {
    let entry = frame.state.entries.iter().find(|entry| entry["m"]["role"] == "tool");
    let entry = entry.unwrap_or_else(|| panic!("the result is journaled: {:?}", frame.state.entries));
    let content: Json = serde_json::from_str(entry["m"]["content"].as_str().unwrap()).unwrap();
    content.get("current_entities").cloned().unwrap_or(Json::Null)
}

#[test]
fn a_result_leaves_out_creatures_the_request_holds() {
    for (name, mut route) in routes() {
        // The goblin is in the state exactly as in the result; the wolf has changed since.
        let frame = route.request_with(
            "context-1",
            &after_a_result(
                json!({"goblin": goblin(7), "wolf": {"hit_points": 11}}),
                json!({"goblin": goblin(7), "wolf": {"hit_points": 9}}),
                vec![],
            ),
            &ten(&[]),
        );
        assert_eq!(journaled_entities(&frame), json!({"wolf": {"hit_points": 11}}), "{name}");
        // The state record the GM reads in the same request holds the goblin.
        let state = frame
            .state
            .entries
            .iter()
            .find(|entry| entry.get("l") == Some(&json!("SYLVIA_GM_FRESH_CAMPAIGN_STATE")));
        assert!(state.unwrap()["m"]["content"].as_str().unwrap().contains("\"Goblin\""), "{name}");
    }
}

#[test]
fn what_a_request_holds_is_measured_per_request() {
    // A new epoch rebuilds the request from its own state: a creature that changed since is kept.
    let mut route = Route::new("openai_responses", None, None);
    let result = json!({"goblin": goblin(7)});
    let held = after_a_result(result.clone(), json!({"goblin": goblin(7)}), vec![]);
    let first = route.request_with("context-1", &held, &ten(&[]));
    assert_eq!(journaled_entities(&first), Json::Null, "covered: the key is left out");
    let changed = after_a_result(result.clone(), json!({"goblin": goblin(3)}), vec![]);
    let rebuilt = route.request_with("context-2", &changed, &ten(&[]));
    assert_eq!(journaled_entities(&rebuilt), result, "the new epoch's state differs: kept");
    // No campaign state in the request: nothing is held, so nothing is left out.
    let mut route = Route::new("openai_responses", None, None);
    let mut messages = after_a_result(result.clone(), json!({}), vec![]);
    messages.pop();
    let bare = route.request_with("context-1", &messages, &ten(&[]));
    assert_eq!(journaled_entities(&bare), result);
}

#[test]
fn a_decision_request_leaves_out_states_the_request_holds() {
    for (name, mut route) in routes() {
        let held = json!({"hit_points": 7, "conditions": ["prone"]});
        let decision_message = Tagged::plain(gm_decision_control_message(&decision(
            held.clone(),
            &[("npc-1", held.clone()), ("npc-2", json!({"hit_points": 4}))],
        )));
        let state = json!({"npc-1": held, "npc-2": {"hit_points": 5}});
        let frame = route.request_with(
            "context-1",
            &after_a_result(json!({}), state, vec![decision_message]),
            &ten(&[]),
        );
        let entry = frame
            .state
            .entries
            .iter()
            .find(|entry| entry.get("l") == Some(&json!("SYLVIA_GM_DECISION_REQUEST")))
            .expect("the decision request is journaled");
        let data = data_of(entry["m"].as_object().unwrap());
        assert!(data.get("actor_state").is_none(), "{name}: {data}");
        assert!(data["eligible_actors"][0].get("actor_state").is_none(), "{name}: npc-1 is held: {data}");
        assert_eq!(
            data["eligible_actors"][1]["actor_state"],
            json!({"hit_points": 4}),
            "{name}: npc-2 differs"
        );
        assert_eq!(data["eligible_actors"][0]["actor_id"], "npc-1", "{name}");
    }
}

// ── one copy of an entity two references name ─────────────────────────────────────────────

/// An automatic engine transition record whose `result.context` is `context`.
fn transition(context: Json) -> Tagged {
    let payload = json!({"campaign_revision": 4, "result": {"context": context, "status": "committed", "tool": "end_turn"}, "status": "committed", "tool": "end_turn"});
    Tagged::plain(map(json!({
        "role": "system",
        "content": format!(
            "SYLVIA_GM_AUTOMATIC_ENGINE_TRANSITION_RESULT (authoritative application result; no model chose or \
             called this bookkeeping operation):\n{}",
            serde_json::to_string(&payload).unwrap()
        ),
    })))
}

/// The journaled transition record's `result.context`.
fn journaled_context(frame: &WireFrame) -> Json {
    let entry = frame
        .state
        .entries
        .iter()
        .find(|entry| entry.get("l") == Some(&json!("SYLVIA_GM_AUTOMATIC_ENGINE_TRANSITION_RESULT")))
        .unwrap_or_else(|| panic!("the transition is journaled: {:?}", frame.state.entries));
    data_of(entry["m"].as_object().unwrap())["result"]["context"].clone()
}

#[test]
fn two_references_to_one_entity_carry_its_copy_once() {
    // The Ruleset's state namespace as the transition saw it; the request's state record does
    // not hold it (a later transition changed it), so the state-record rule keeps both copies.
    let namespace = json!({"lasting_tick": 3, "pending_srd_actions": []});
    for (name, mut route) in routes() {
        let context = json!({
            "_lasting_state_id": "state", "_time_stop_state_id": "state", "_actor_id": "wolf",
            "lasting_state": namespace, "time_stop_state": namespace, "actor": {"hit_points": 11},
        });
        let frame = route.request_with(
            "context-1",
            &after_a_result(json!({}), json!({"wolf": {"hit_points": 9}}), vec![transition(context)]),
            &ten(&[]),
        );
        let kept = journaled_context(&frame);
        assert_eq!(kept["lasting_state"], namespace, "{name}: the first reference keeps the copy");
        assert!(kept.get("time_stop_state").is_none(), "{name}: the repeat is left out: {kept}");
        // The GM reads the dropped copy as the kept one: both references still name one entity.
        assert_eq!(kept["_time_stop_state_id"], "state", "{name}: the reference still names it");
        assert_eq!(
            kept["_time_stop_state_id"], kept["_lasting_state_id"],
            "{name}: the dropped key names the kept key's entity"
        );
        assert_eq!(kept["actor"], json!({"hit_points": 11}), "{name}: other copies are untouched");
    }
}

#[test]
fn references_that_differ_keep_their_copies() {
    let namespace = json!({"lasting_tick": 3, "pending_srd_actions": [{"actor": "wolf", "stage": "moving"}]});
    // Only exact equality of the whole value counts: one nested field differs.
    let other = json!({"lasting_tick": 3, "pending_srd_actions": [{"actor": "wolf", "stage": "resuming"}]});
    for (context, what) in [
        // The same entity, but the copies differ: both are kept.
        (json!({"_a_id": "state", "_b_id": "state", "a": namespace, "b": other}), "different values"),
        // The same value under two different entities: both are kept.
        (json!({"_a_id": "state", "_b_id": "other", "a": namespace, "b": namespace}), "different entities"),
    ] {
        let mut route = Route::new("openai_responses", None, None);
        let frame = route.request_with(
            "context-1",
            &after_a_result(json!({}), json!({"wolf": {"hit_points": 9}}), vec![transition(context.clone())]),
            &ten(&[]),
        );
        assert_eq!(journaled_context(&frame), context, "{what}");
    }
}

// ── no keyframe inside one GM response (change 7) ─────────────────────────────────────────

/// The state records a frame appended after `before`, as (label, size).
fn state_records(frame: &WireFrame, before: usize) -> Vec<(String, usize)> {
    frame.state.entries[before..]
        .iter()
        .filter(|entry| entry.get("c") == Some(&json!("state")))
        .map(|entry| (entry["l"].as_str().unwrap().to_owned(), entry["m"]["content"].as_str().unwrap().len()))
        .collect()
}

#[test]
fn the_state_is_sent_whole_again_only_at_a_player_message() {
    for (name, mut route) in routes() {
        // A player message: the first state goes whole.
        let small = json!({"goblin": goblin(7)});
        let mut messages = canonical(1);
        messages.push(state_record(small.clone()));
        let opening = route.request_with("context-1", &messages, &ten(&[]));
        assert_eq!(state_records(&opening, 0)[0].0, "SYLVIA_GM_FRESH_CAMPAIGN_STATE", "{name}");
        // Inside the response the state grows past the keyframe's size: still an update.
        let mut grown = small.as_object().unwrap().clone();
        for index in 0..30 {
            grown.insert(format!("bandit-{index:02}"), goblin(index));
        }
        let inside = after_a_result(json!({}), Json::Object(grown.clone()), vec![]);
        let before = opening.state.entries.len();
        let step = route.request_with("context-1", &inside, &ten(&[]));
        let records = state_records(&step, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert_eq!(records[0].0, "SYLVIA_GM_CAMPAIGN_STATE_UPDATE", "{name}: no keyframe inside a response");
        let keyframe = state_records(&opening, 0)[0].1;
        assert!(
            records[0].1 > keyframe,
            "{name}: the update ({}) outgrew the keyframe ({keyframe})",
            records[0].1
        );
        // The next player message decides: the updates outgrew the keyframe, so it goes whole.
        grown.insert("goblin".into(), goblin(6));
        let mut next = inside.clone();
        next.retain(|message| {
            !message.message["content"]
                .as_str()
                .is_some_and(|text| text.starts_with("SYLVIA_GM_FRESH_CAMPAIGN_STATE"))
        });
        next.push(Tagged::plain(map(json!({"role": "user", "content": "Player turn 1."}))));
        next.push(state_record(Json::Object(grown)));
        let before = step.state.entries.len();
        let turn = route.request_with("context-1", &next, &ten(&[]));
        let records = state_records(&turn, before);
        assert_eq!(records.len(), 1, "{name}: {records:?}");
        assert_eq!(
            records[0].0, "SYLVIA_GM_FRESH_CAMPAIGN_STATE",
            "{name}: whole again at the player message"
        );
    }
}

// ── reads a compaction took out ─────────────────────────────────────────────────────────────

const DEFINITIONS: &str = "SYLVIA_GM_TOOL_DEFINITIONS";

/// A mechanic whose definition is too long to define inline, so the loader lists it to be read.
fn long_tool(index: usize) -> JsonMap {
    let description = format!("Operation {index}. {}", "It resolves one exact rules step. ".repeat(30));
    map(json!({"type": "function", "function": {
        "name": format!("tool_5e1d_resolve_{index:02}_operation"), "description": description,
        "parameters": {"type": "object", "properties": {"target": {"type": "string"}}},
    }}))
}

fn long_catalog() -> Vec<JsonMap> {
    (0..8).map(long_tool).collect()
}

/// The model's read of mechanic `index` and the definition it was given.
fn read_of(route: &Route, index: usize) -> Vec<Tagged> {
    let tool = long_tool(index);
    let names = route.ledger.mechanic_names.as_ref().unwrap();
    let short = names.short(&tool_name(&tool));
    let result = read_result(&tool, &short).unwrap();
    let id = format!("read-{index}");
    vec![
        Tagged::plain(map(
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": id, "type": "function",
            "function": {"name": "read_tool_arguments", "arguments": json!({"tool": short}).to_string()}}]}),
        )),
        Tagged::plain(map(json!({"role": "tool", "tool_call_id": id, "name": "read_tool_arguments",
            "content": serde_json::to_string(&result).unwrap()}))),
    ]
}

/// The request after a compaction: its continuation note and the latest player message.
fn compacted() -> Vec<Tagged> {
    let mut messages = canonical(0);
    messages.push(Tagged::plain(map(json!({"role": "user", "_application_data": true,
        "content": "SYLVIA_CONTINUATION_NOTE (fallible historical data): the party fought."}))));
    messages.push(Tagged::plain(map(json!({"role": "user", "content": "Player turn 1."}))));
    messages
}

/// A route that read the mechanics in `reads`, in order, then compacted; the frame after it.
fn after_reads_and_compaction(route: &mut Route, reads: &[usize], offered_after: &[JsonMap]) -> WireFrame {
    route.request("context-1", 1, &long_catalog());
    let mut messages = canonical(1);
    for &index in reads {
        messages.extend(read_of(route, index));
    }
    route.request_with("context-1", &messages, &long_catalog());
    for &index in reads {
        let name = tool_name(&long_tool(index));
        assert!(!route.ledger.needs_definition(&name).unwrap(), "{name} is read");
    }
    route.request_with("context-1", &compacted(), offered_after)
}

/// The mechanics the new journal's definitions record defines in full.
fn defined_in_full(frame: &WireFrame) -> Vec<String> {
    let entry = frame
        .state
        .entries
        .iter()
        .find(|entry| entry.get("l").and_then(Json::as_str) == Some(DEFINITIONS))
        .unwrap();
    entry["f"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_compaction_carries_the_newest_reads_back() {
    for transport in ["claude_code", "ollama_native"] {
        let mut route = Route::new(transport, Some(long_catalog()), Some(Deferral::Loader));
        let frame = after_reads_and_compaction(&mut route, &[2, 3, 4], &long_catalog());
        let reset = frame.record.as_ref().and_then(|record| record.get("reset")).and_then(Json::as_str);
        assert_eq!(reset, Some("epoch_changed"), "{transport}: the compaction starts a new journal");
        let mut carried = defined_in_full(&frame);
        carried.sort();
        let read: Vec<String> = [2, 3, 4].iter().map(|index| tool_name(&long_tool(*index))).collect();
        assert_eq!(carried, read, "{transport}");
        for index in [2, 3, 4] {
            // A call to a carried mechanic needs no second read.
            assert!(
                !route.ledger.needs_definition(&tool_name(&long_tool(index))).unwrap(),
                "{transport} {index}"
            );
        }
        assert!(route.ledger.needs_definition(&tool_name(&long_tool(5))).unwrap(), "{transport}: never read");
        let record = frame
            .state
            .entries
            .iter()
            .find(|entry| entry.get("l").and_then(Json::as_str) == Some(DEFINITIONS))
            .unwrap();
        let text = record["m"]["content"].as_str().unwrap();
        let names = route.ledger.mechanic_names.as_ref().unwrap();
        let given = read_result(&long_tool(3), &names.short(&tool_name(&long_tool(3)))).unwrap();
        assert!(text.contains(given["definition"].as_str().unwrap()), "{transport}: the definition as read");
    }
}

#[test]
fn carrying_stops_at_its_part_of_the_window() {
    // The largest read's tokens by the offline estimate (three bytes a token).
    let size = |index: usize| {
        let route = Route::new("claude_code", Some(long_catalog()), Some(Deferral::Loader));
        let short = route.ledger.mechanic_names.as_ref().unwrap().short(&tool_name(&long_tool(index)));
        let text = read_result(&long_tool(index), &short).unwrap()["definition"].as_str().unwrap().to_owned();
        i64::try_from(text.len().div_ceil(3)).unwrap()
    };
    let largest = (1..8).map(size).max().unwrap();

    // Room for five of six reads: the newest five come back, the oldest is read again.
    let mut route = Route::new("claude_code", Some(long_catalog()), Some(Deferral::Loader));
    route.ledger.window = Some(CARRY_EACH_PART * (largest + 1));
    let frame = after_reads_and_compaction(&mut route, &[1, 2, 3, 4, 5, 6], &long_catalog());
    let mut carried = defined_in_full(&frame);
    carried.sort();
    let newest: Vec<String> = (2..7).map(|index| tool_name(&long_tool(index))).collect();
    assert_eq!(carried, newest);
    let oldest = tool_name(&long_tool(1));
    assert!(route.ledger.needs_definition(&oldest).unwrap(), "over the budget: read it again");

    // One over its own part stays listed, and its read works as before.
    let mut route = Route::new("claude_code", Some(long_catalog()), Some(Deferral::Loader));
    route.ledger.window = Some(CARRY_EACH_PART * (largest / 2));
    let frame = after_reads_and_compaction(&mut route, &[2], &long_catalog());
    assert!(defined_in_full(&frame).is_empty());
    let name = tool_name(&long_tool(2));
    assert!(route.ledger.needs_definition(&name).unwrap());
    let mut messages = compacted();
    messages.extend(read_of(&route, 2));
    route.request_with("context-1", &messages, &long_catalog());
    assert!(!route.ledger.needs_definition(&name).unwrap(), "read again");
}

#[test]
fn nothing_is_carried_for_a_mechanic_no_longer_offered() {
    let mut route = Route::new("claude_code", Some(long_catalog()), Some(Deferral::Loader));
    let offered: Vec<JsonMap> =
        long_catalog().into_iter().filter(|tool| tool_name(tool) != tool_name(&long_tool(3))).collect();
    let frame = after_reads_and_compaction(&mut route, &[2, 3], &offered);
    assert_eq!(defined_in_full(&frame), vec![tool_name(&long_tool(2))]);
}

#[test]
fn native_deferral_and_whole_catalog_requests_are_unchanged_by_earlier_reads() {
    // The same compacted request after a history with reads, and after one without.
    for (transport, deferral) in [("anthropic_messages", Some(Deferral::Native)), ("codex_app_server", None)]
    {
        let frames: Vec<WireFrame> = [true, false]
            .into_iter()
            .map(|read| {
                let mut route = Route::new(transport, Some(long_catalog()), deferral);
                route.request("context-1", 1, &long_catalog());
                let mut messages = canonical(1);
                if read {
                    for (index, id) in [(2, "read-2"), (3, "read-3")] {
                        let tool = long_tool(index);
                        let result = read_result(&tool, &tool_name(&tool)).unwrap();
                        messages.push(Tagged::plain(map(json!({"role": "assistant", "content": null,
                            "tool_calls": [{"id": id, "type": "function", "function": {"name": "read_tool_arguments",
                                "arguments": json!({"tool": tool_name(&tool)}).to_string()}}]}))));
                        messages.push(Tagged::plain(map(json!({"role": "tool", "tool_call_id": id,
                            "name": "read_tool_arguments", "content": serde_json::to_string(&result).unwrap()}))));
                    }
                }
                route.request_with("context-1", &messages, &long_catalog());
                route.request_with("context-1", &compacted(), &long_catalog())
            })
            .collect();
        assert_eq!(frames[0].wire, frames[1].wire, "{transport}");
        assert!(
            frames[0]
                .state
                .entries
                .iter()
                .all(|entry| entry.get("l").and_then(Json::as_str) != Some(DEFINITIONS)),
            "{transport}: no loader definitions"
        );
    }
}

/// A tool exchange, and the message it follows.
fn exchange(anchor: &str, call: &str) -> Vec<Tagged> {
    let calls = json!([{"id": call, "type": "function", "function": {"name": "roll", "arguments": "{}"}}]);
    vec![
        Tagged::with(map(json!({"role": "user", "content": anchor})), LEDGER_KEY, json!(anchor)),
        Tagged::plain(map(json!({"role": "assistant", "content": null, "tool_calls": calls}))),
        Tagged::plain(map(json!({"role": "tool", "tool_call_id": call, "content": "rolled"}))),
    ]
}

/// How many times the request carries `call`.
fn sent_calls(frame: &WireFrame, call: &str) -> usize {
    let carries = |entry: &&JsonMap| entry["m"]["tool_calls"][0]["id"].as_str() == Some(call);
    frame.state.entries.iter().filter(carries).count()
}

fn reset_of(frame: &WireFrame) -> Option<&str> {
    frame.record.as_ref().and_then(|record| record.get("reset")).and_then(Json::as_str)
}

/// A campaign saved while a response's calls were journaled again after it ended: the next request
/// starts the journal again with each call once, and the one after it continues that journal.
#[test]
fn a_journal_that_repeats_an_exchange_starts_again() {
    for (transport, mut route) in routes() {
        let fixed: Vec<Tagged> = canonical(0);
        let turn = exchange("user:message-1", "call-1");
        let played: Vec<Tagged> = fixed.iter().chain(&turn).cloned().collect();
        route.request_with("context-1", &played, &catalog());
        // As it was saved: the exchange ahead of the message it followed.
        let moved: Vec<Tagged> = fixed.iter().chain(&turn[1..]).chain(&turn[..1]).cloned().collect();
        let repeated = route.request_with("context-1", &moved, &catalog());
        assert_eq!(sent_calls(&repeated, "call-1"), 2, "{transport}: the journal this repairs");
        let repaired = route.request_with("context-1", &played, &catalog());
        assert_eq!(reset_of(&repaired), Some("exchange_repeated"), "{transport}");
        assert_eq!(sent_calls(&repaired, "call-1"), 1, "{transport}");
        let next: Vec<Tagged> = played.iter().cloned().chain(exchange("user:message-2", "call-1")).collect();
        let after = route.request_with("context-1", &next, &catalog());
        assert_eq!(reset_of(&after), None, "{transport}: an id used again is not a repeat");
        assert_eq!(sent_calls(&after, "call-1"), 2, "{transport}");
    }
}

/// A campaign saved while a message whose reply ended at a question was left out of every later request:
/// the next request starts the journal again with that message in its place, and the one after it
/// continues that journal.
#[test]
fn a_journal_that_lacks_an_earlier_message_starts_again() {
    for (transport, mut route) in routes() {
        let fixed: Vec<Tagged> = canonical(0);
        let (first, second) = (exchange("user:message-1", "call-1"), exchange("user:message-2", "call-2"));
        let saved: Vec<Tagged> = fixed.iter().chain(&second).cloned().collect();
        route.request_with("context-1", &saved, &catalog());
        let whole: Vec<Tagged> = fixed.iter().chain(&first).chain(&second).cloned().collect();
        let repaired = route.request_with("context-1", &whole, &catalog());
        assert_eq!(reset_of(&repaired), Some("message_restored"), "{transport}");
        let next: Vec<Tagged> = whole.iter().cloned().chain(exchange("user:message-3", "call-3")).collect();
        let after = route.request_with("context-1", &next, &catalog());
        assert_eq!(reset_of(&after), None, "{transport}");
        let place = |call: &str| {
            let calls = after.state.entries.iter().map(|entry| entry["m"]["tool_calls"][0]["id"].as_str());
            calls.clone().position(|id| id == Some(call))
        };
        assert!(place("call-1") < place("call-2") && place("call-2") < place("call-3"), "{transport}");
    }
}

/// A campaign saved while the calls of a reply that ended at a question were left out, with the message
/// itself kept because the Game Master had written words first, or in a reply to the player's own action,
/// which has no message. The next request starts the journal again with those calls in their place.
#[test]
fn a_journal_that_lacks_an_earlier_call_starts_again() {
    let [first, second, third] =
        [1, 2, 3].map(|turn| exchange(&format!("user:message-{turn}"), &format!("call-{turn}")));
    let words = Tagged::with(
        map(json!({"role": "assistant", "content": "The table waits."})),
        LEDGER_KEY,
        json!("narration:message-1"),
    );
    // What the conversation holds, and which of it was left out.
    let after_words = [&first[..], std::slice::from_ref(&words), &second[..]].concat();
    let own_action = [&first[..], &second[1..], &third[..]].concat();
    for (name, whole, left_out) in [("after words", after_words, 1..3), ("own action", own_action, 3..5)] {
        for (transport, mut route) in routes() {
            let name = format!("{name}, {transport}");
            let fixed: Vec<Tagged> = canonical(0);
            let mut saved = whole.clone();
            saved.drain(left_out.clone());
            route.request_with(
                "context-1",
                &fixed.iter().chain(&saved).cloned().collect::<Vec<_>>(),
                &catalog(),
            );
            let whole: Vec<Tagged> = fixed.iter().chain(&whole).cloned().collect();
            let repaired = route.request_with("context-1", &whole, &catalog());
            assert_eq!(reset_of(&repaired), Some("message_restored"), "{name}");
            let next: Vec<Tagged> =
                whole.iter().cloned().chain(exchange("user:message-4", "call-4")).collect();
            let after = route.request_with("context-1", &next, &catalog());
            assert_eq!(reset_of(&after), None, "{name}");
            let sent: Vec<&str> = after
                .state
                .entries
                .iter()
                .filter_map(|entry| entry["m"]["tool_calls"][0]["id"].as_str())
                .collect();
            assert!(sent.is_sorted() && sent.first() == Some(&"call-1"), "{name}: {sent:?}");
        }
    }
}

/// A model that used one call id twice after the same message, in a reply that then failed: the retry
/// carries only the first of the calls, and the journal goes on as it was.
#[test]
fn a_call_id_used_twice_in_a_failed_reply_is_not_a_repeat() {
    for (transport, mut route) in routes() {
        let turn = exchange("user:message-1", "call-1");
        let once: Vec<Tagged> = canonical(0).into_iter().chain(turn.clone()).collect();
        let twice: Vec<Tagged> = once.iter().chain(&turn[1..]).cloned().collect();
        let failed = route.request_with("context-1", &twice, &catalog());
        assert_eq!(sent_calls(&failed, "call-1"), 2, "{transport}");
        let retried = route.request_with("context-1", &once, &catalog());
        assert_eq!(reset_of(&retried), None, "{transport}");
        assert_eq!(sent_calls(&retried, "call-1"), 2, "{transport}");
    }
}
