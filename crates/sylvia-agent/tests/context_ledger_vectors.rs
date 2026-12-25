//! `ContextLedger` itself (L4a) against Python's own answers
//! (`tests/vectors/context_ledger_vectors.json`, written by
//! `generate_context_ledger_vectors.py`): each method call real ledger-mode GM requests make,
//! with every tool list. Each case rebuilds the ledger from the fields the call found, makes
//! the call, and compares its result and the ledger's fields after it.
//!
//! Every route sends one tool list for the session, so the traced calls Python made with a
//! per-round list (a ledger built with `one_tool_list` false and no fixed catalog) are not
//! replayed; the same calls with one tool list are. A frame keeps only what the request and the
//! next commit read, so its `appended`, `base_count`, `reset` and `observation` are not compared
//! (the record and state hold the same facts).

mod common;

use indexmap::IndexMap;
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sylvia_agent::context_ledger::journal::JournalState;
use sylvia_agent::context_ledger::ledger::{ContextLedger, WireFrame};
use sylvia_agent::context_ledger::{Deferral, Tagged};
use sylvia_base::testing::assert_same_json;
use sylvia_base::JsonMap;

fn object(value: &Json) -> JsonMap {
    value.as_object().cloned().unwrap_or_else(|| panic!("an object: {value}"))
}

fn text(value: &Json) -> &str {
    value.as_str().unwrap_or_else(|| panic!("text: {value}"))
}

fn optional_text(value: &Json) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn tools(value: &Json) -> Option<Vec<JsonMap>> {
    value.as_array().map(|items| items.iter().map(object).collect())
}

fn tagged(value: &Json) -> Tagged {
    match value.get("__tagged__") {
        Some(inner) => Tagged { message: object(&inner["message"]), tags: object(&inner["tags"]) },
        None => Tagged::plain(object(value)),
    }
}

fn journal(value: &Json) -> Option<JournalState> {
    let fields = value.get("__journal__")?;
    Some(JournalState {
        epoch: text(&fields["epoch"]).to_owned(),
        generation: fields["generation"].clone(),
        entries: fields["entries"].as_array().unwrap().iter().map(object).collect(),
        head: text(&fields["head"]).to_owned(),
        view: fields["view"].as_object().cloned(),
        keyframe_bytes: fields["keyframe_bytes"].as_i64().unwrap(),
        update_bytes: fields["update_bytes"].as_i64().unwrap(),
        heads: fields["heads"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, head)| (key.parse().unwrap(), text(head).to_owned()))
            .collect::<BTreeMap<usize, String>>(),
        present: fields["present"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| (text(&pair[0]).to_owned(), text(&pair[1]).to_owned()))
            .collect::<BTreeSet<_>>(),
        native: fields["native"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, native)| (key.parse().unwrap(), object(native)))
            .collect::<IndexMap<i64, JsonMap>>(),
        thinking_floor: fields["thinking_floor"].as_i64().unwrap(),
        last_prefix: (!fields["last_prefix"].is_null()).then(|| fields["last_prefix"].clone()),
        last_toolset: (!fields["last_toolset"].is_null()).then(|| fields["last_toolset"].clone()),
    })
}

fn journal_json(state: &JournalState) -> Json {
    let mut present: Vec<Json> = state.present.iter().map(|(label, digest)| json!([label, digest])).collect();
    present.sort_by_key(|pair| pair.to_string());
    json!({ "__journal__": {
        "epoch": state.epoch, "generation": state.generation, "entries": state.entries, "head": state.head,
        "view": state.view, "keyframe_bytes": state.keyframe_bytes, "update_bytes": state.update_bytes,
        "heads": state.heads.iter().map(|(key, head)| (key.to_string(), json!(head))).collect::<JsonMap>(),
        "present": present,
        "native": state.native.iter().map(|(key, native)| (key.to_string(), Json::Object(native.clone()))).collect::<JsonMap>(),
        "thinking_floor": state.thinking_floor, "last_prefix": state.last_prefix, "last_toolset": state.last_toolset,
    }})
}

fn ledger(value: &Json, record_id: &str) -> ContextLedger {
    let fields = &value["__ledger__"];
    let mut context = constructed(fields, record_id);
    context.tool_list = tools(&fields["tool_list"]);
    context.state = journal(&fields["state"]);
    context.prefix_sha256 = optional_text(&fields["prefix_sha256"]);
    context.pending_reset =
        fields["pending_reset"].as_array().map(|pair| (text(&pair[0]).to_owned(), text(&pair[1]).to_owned()));
    context.pending_strip = optional_text(&fields["pending_strip"]);
    context
}

/// `ContextLedger(**fields)`: only the constructor's own arguments.
fn constructed(fields: &Json, record_id: &str) -> ContextLedger {
    let core = fields["core_tools"].get("__set__").map(|names| {
        names.as_array().unwrap().iter().map(|name| text(name).to_owned()).collect::<BTreeSet<_>>()
    });
    let id = record_id.to_owned();
    ContextLedger::new(
        text(&fields["session_id"]),
        fields["context_owner"].as_object().cloned(),
        optional_text(&fields["transport"]),
        tools(&fields["fixed_tools"]),
        core,
        fields["deferral"].as_str().and_then(deferral),
        Arc::new(move || id.clone()),
    )
}

fn deferral(name: &str) -> Option<Deferral> {
    [Deferral::Native, Deferral::Loader].into_iter().find(|kind| kind.as_str() == name)
}

/// A per-round ledger: built without one tool list and without a fixed catalog.
fn per_round(fields: &Json) -> bool {
    fields["one_tool_list"] == json!(false) && fields["fixed_tools"].is_null()
}

/// `value` without the frame fields Rust no longer keeps.
fn without_dropped_frame_fields(value: &Json) -> Json {
    match value {
        Json::Object(map) => Json::Object(
            map.iter()
                .map(|(key, item)| {
                    let item = match (key.as_str(), item) {
                        ("__frame__", Json::Object(frame)) => Json::Object(
                            frame
                                .iter()
                                .filter(|(field, _)| {
                                    !["appended", "base_count", "reset", "observation"]
                                        .contains(&field.as_str())
                                })
                                .map(|(field, inner)| (field.clone(), inner.clone()))
                                .collect(),
                        ),
                        _ => item.clone(),
                    };
                    (key.clone(), without_dropped_frame_fields(&item))
                })
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.iter().map(without_dropped_frame_fields).collect()),
        other => other.clone(),
    }
}

fn ledger_json(context: &ContextLedger) -> Json {
    json!({ "__ledger__": {
        "session_id": context.session_id, "context_owner": context.context_owner, "transport": context.transport,
        "one_tool_list": true, "fixed_tools": context.fixed_tools,
        "core_tools": context.core_tools.as_ref().map(|core| json!({"__set__": core})),
        "deferral": context.deferral.map(Deferral::as_str), "tool_list": context.tool_list,
        "state": context.state.as_ref().map(journal_json), "prefix_sha256": context.prefix_sha256,
        "pending_reset": context.pending_reset.as_ref().map(|(reason, epoch)| json!([reason, epoch])),
        "pending_strip": context.pending_strip,
    }})
}

fn frame(value: &Json) -> WireFrame {
    let fields = &value["__frame__"];
    WireFrame {
        wire: tools(&fields["wire"]).unwrap(),
        state: journal(&fields["state"]).unwrap(),
        record: fields["record"].as_object().cloned(),
        prefix_sha256: text(&fields["prefix_sha256"]).to_owned(),
        tool_list: tools(&fields["tool_list"]).unwrap(),
    }
}

fn frame_json(frame: &WireFrame) -> Json {
    json!({ "__frame__": {
        "wire": frame.wire, "state": journal_json(&frame.state), "record": frame.record,
        "prefix_sha256": frame.prefix_sha256, "tool_list": frame.tool_list,
    }})
}

/// A set's members in sorted order, so Python's repr order and Rust's byte order agree.
fn sorted_sets(value: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("__set__") => {
            let mut members = map["__set__"].as_array().unwrap().clone();
            members.sort_by_key(Json::to_string);
            json!({ "__set__": members })
        }
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), sorted_sets(item))).collect())
        }
        Json::Array(items) => Json::Array(items.iter().map(sorted_sets).collect()),
        other => other.clone(),
    }
}

fn history(value: &Json) -> Vec<Json> {
    value.get("__history__").and_then(Json::as_array).cloned().unwrap_or_default()
}

fn run(
    context: &mut ContextLedger,
    method: &str,
    args: &[Json],
    kwargs: &JsonMap,
) -> Result<Json, (String, String)> {
    let arg = |index: usize, name: &str| -> Json {
        args.get(index).cloned().or_else(|| kwargs.get(name).cloned()).unwrap_or(Json::Null)
    };
    let raised = |error: sylvia_domain::error::DomainError| {
        (error.python_class().to_owned(), error.message().to_owned())
    };
    let records = history(&arg(99, "history_records"));
    let read = move || records.clone();
    Ok(match method {
        "plan" => {
            let canonical: Vec<Tagged> = arg(1, "canonical").as_array().unwrap().iter().map(tagged).collect();
            let offered = tools(&arg(99, "tools"));
            let check = kwargs.get("check_saved_tip").and_then(Json::as_bool).unwrap_or(true);
            // Differences row 72 (#220): Python's ledger never moved a `claude_code` journal's
            // thinking floor, whatever it was told; Rust does when the route enforces it. The
            // traced calls replay as Python ran them.
            let claude_code = context.transport.as_deref() == Some("claude_code");
            let thinking =
                kwargs.get("thinking_enforced").and_then(Json::as_bool).unwrap_or(false) && !claude_code;
            let planned = context
                .plan(
                    &canonical,
                    text(&arg(99, "request_context_id")),
                    &read,
                    offered.as_deref(),
                    check,
                    thinking,
                )
                .map_err(raised)?;
            frame_json(&planned)
        }
        "commit" => {
            context.commit(&frame(&arg(1, "frame")));
            Json::Null
        }
        "sent_tools" => json!(context.sent_tools(tools(&arg(1, "offered")).as_deref(), &read)),
        "epoch_for" => {
            let canonical: Vec<Tagged> = arg(2, "canonical").as_array().unwrap().iter().map(tagged).collect();
            json!(context.epoch_for(text(&arg(1, "request_context_id")), &canonical))
        }
        "request_rebase" => {
            context.request_rebase();
            Json::Null
        }
        "request_thinking_strip" => {
            context.request_thinking_strip();
            Json::Null
        }
        "needs_definition" => json!(context.needs_definition(text(&arg(1, "name"))).map_err(raised)?),
        "mechanic_tool" => {
            Json::Object(context.mechanic_tool(text(&arg(1, "name")), tools(&arg(2, "offered")).as_deref()))
        }
        other => panic!("no Rust method for {other}"),
    })
}

#[test]
fn traced_ledger_calls_match_python() {
    common::use_041_request_shape();
    let text_vectors = include_str!("vectors/context_ledger_vectors.json");
    let top: Json = serde_json::from_str(text_vectors).expect("vectors");
    let record_id = text(&top["record_id"]).to_owned();
    let cases = common::replay::cases(text_vectors);
    assert!(cases.len() >= 150, "{} cases", cases.len());
    let mut replayed = 0;
    let mut lost_records = 0;
    for (index, case) in cases.iter().enumerate() {
        let function = text(&case["function"]);
        let method = function.split_once('.').unwrap().1;
        let args = case["args"].as_array().unwrap();
        let fields = if method == "__init__" { &case["kwargs"] } else { &args[0]["__ledger__"] };
        if per_round(fields) {
            continue;
        }
        // D58: a Claude Code plan that found Claude Code's records lost started its new
        // generation offering every tool sent so far, for Claude Code's own tool search.
        // Rust offers the request's tools, as every other reset does, so where that changes the
        // callable record the case is not compared; `send_once_vectors`'
        // `every_reset_brings_back_the_full_list` checks Rust's.
        let lost = method == "plan"
            && fields["transport"] == "claude_code"
            && case["result"]["__frame__"]["reset"] == "native_records_unknown";
        replayed += 1;
        let (context, outcome) = if method == "__init__" {
            (constructed(&case["kwargs"], &record_id), Ok(Json::Null))
        } else {
            let mut context = ledger(&args[0], &record_id);
            let outcome = run(&mut context, method, args, case["kwargs"].as_object().unwrap());
            (context, outcome)
        };
        let found = match outcome {
            Ok(value) => {
                json!({ "result": sorted_sets(&value), "ledger_after": sorted_sets(&ledger_json(&context)) })
            }
            Err((class, message)) => {
                json!({ "raised": { "class": class, "message": message }, "ledger_after": sorted_sets(&ledger_json(&context)) })
            }
        };
        let expected = match case.get("raised") {
            Some(raised) => json!({ "raised": raised, "ledger_after": sorted_sets(&case["ledger_after"]) }),
            None => {
                json!({ "result": sorted_sets(&case["result"]), "ledger_after": sorted_sets(&case["ledger_after"]) })
            }
        };
        let expected = without_dropped_frame_fields(&expected);
        if lost && found != expected {
            lost_records += 1;
            continue;
        }
        assert_same_json(&found, &expected, format!("#{index} {function}"));
    }
    assert!(replayed >= 450, "{replayed} cases replayed");
    eprintln!("{lost_records} Claude Code plans after lost records differ (differences row 111)");
}

/// A Builder repair changes the GM's context identity (the repair's operation id joins the
/// context owner), so the request context id differs after it. Given the same history, a ledger
/// that was continuing its journal then starts a new epoch and sends the repaired campaign whole,
/// rather than continuing from what it had sent before the repair.
#[test]
fn a_new_context_identity_after_a_repair_starts_the_journal_again() {
    let text_vectors = include_str!("vectors/context_ledger_vectors.json");
    let top: Json = serde_json::from_str(text_vectors).expect("vectors");
    let record_id = text(&top["record_id"]).to_owned();
    let cases = common::replay::cases(text_vectors);
    let continuing = cases
        .iter()
        .find(|case| {
            let fields = &case["args"][0]["__ledger__"];
            let record = &case["result"]["__frame__"]["record"];
            text(&case["function"]).ends_with(".plan")
                && case.get("raised").is_none()
                && !per_round(fields)
                && !fields["state"].is_null()
                && record.is_object()
                && record["reset"].is_null()
        })
        .expect("a recorded plan that continues its journal");
    let args = continuing["args"].as_array().unwrap();
    let recorded = continuing["kwargs"].as_object().unwrap();
    let plan = |request_context_id: &str| {
        let mut context = ledger(&args[0], &record_id);
        let mut kwargs = recorded.clone();
        kwargs.insert("request_context_id".into(), json!(request_context_id));
        run(&mut context, "plan", args, &kwargs).unwrap()["__frame__"]["record"].clone()
    };
    let recorded_id = text(&recorded["request_context_id"]).to_owned();
    let before = plan(&recorded_id);
    assert!(before["reset"].is_null(), "the recorded context continues: {before}");
    assert!(before["base_count"].as_u64().is_some_and(|count| count > 0), "{before}");
    let after = plan(&format!("{recorded_id}-after-repair"));
    assert_eq!(after["reset"], "epoch_changed", "{after}");
    assert_ne!(after["epoch"], before["epoch"]);
    assert_eq!(after["base_count"], 0, "nothing sent before the repair is assumed: {after}");
}
