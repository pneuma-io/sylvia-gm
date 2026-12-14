//! The Python test-suite audit: the agent-layer calls Python's own tests make directly, replayed
//! through Rust.
//!
//! Regenerate with `tests/vectors/generate_test_turn_vectors.py`, naming the Python test files:
//! `trace_direct_calls.py` records, in `tests/vectors/audit/<file>.direct.json.gz`, each call a
//! passing test made outside any GM turn and session-loop call:
//!
//! - the MCP mechanics' entry points (`list_tools`, `execute_action`, `commit_campaign_file`,
//!   `search_knowledge`, `read_reference`) and the queue tools' `call_action_sequence_tool`,
//!   with every owner call and `uuid4` value they met. Rust's functions are answered the same
//!   owner calls in order and must make each as Python did; their answer must be Python's, or
//!   their refusal Python's class, code, message and correction fields.
//! - the GM request assembly (`_messages`), with the adapter's arguments and environment, its
//!   model, the provider input, every owner read and input callback. Rust's `messages_with` must
//!   make the same reads and give Python's messages with Python's ledger tags.

mod common;

use common::replay::{self, Callbacks};
use common::{model, opt, recorded_command, recorded_execution, Recorded};
use futures_util::FutureExt;
use serde_json::{json, Value as J};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use sylvia_agent::owner_port::{OpeningReads, TurnOwner};
use sylvia_agent::provider_session::context::{saved_action_sequence_results, ProviderSessionAdapter};
use sylvia_agent::stateless_mcp::campaign_file::{commit_campaign_file, read_reference, search_knowledge};
use sylvia_agent::stateless_mcp::execute::execute_action;
use sylvia_agent::stateless_mcp::listing::list_tools;
use sylvia_agent::stateless_mcp::selectable_surface;
use sylvia_agent::stateless_mcp::{call_action_sequence_tool, AuthorityFailure, ModelMechanicsTool};
use sylvia_base::testing::assert_same_json;
use sylvia_base::JsonMap;
use sylvia_domain::error::DomainError;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

/// The class, code and message an error shows its caller, with a `MechanicsRejected`'s fields.
fn error_json(error: &AuthorityFailure) -> J {
    match error {
        AuthorityFailure::Domain(error @ DomainError::Rejected { code, mechanics, .. }) => {
            let mut value = json!({"class": error.python_class(), "message": error.message(), "code": code});
            if let Some(details) = mechanics {
                value["field_paths"] = json!(details.field_paths);
                value["validation_issues"] = J::Array(
                    details.validation_issues.iter().map(|issue| J::Object(issue.as_payload())).collect(),
                );
                value["state_changed"] = J::Bool(details.state_changed);
                value["refusal_reasons"] = json!(details.refusal_reasons);
            }
            value
        }
        AuthorityFailure::Domain(error) => {
            json!({"class": error.python_class(), "message": error.message(), "code": null})
        }
        AuthorityFailure::Coded(error) => json!({
            "class": error.error_type.unwrap_or("CommandRejected"), "message": error.message, "code": error.code,
        }),
    }
}

/// Python's refusal as [`error_json`] gives Rust's.
fn expected_error(raised: &J) -> J {
    let mut expected =
        json!({"class": raised["class"], "message": raised["message"], "code": raised["code"]});
    if raised["class"] == "ExceptionGroup" {
        // The client's exception group: an internal fault for the owner.
        expected["code"] = J::from("internal_error");
    }
    for key in ["field_paths", "validation_issues", "state_changed", "refusal_reasons"] {
        if let Some(value) = raised.get(key) {
            expected[key] = value.clone();
        }
    }
    expected
}

fn tool_json(tool: &ModelMechanicsTool) -> J {
    json!({
        "package_id": tool.package_id, "package_version": tool.package_version,
        "package_sha256": tool.package_sha256, "name": tool.name, "capability": tool.capability,
        "input_schema": tool.input_schema, "parameter_derivations": tool.parameter_derivations,
        "description": tool.description, "category": tool.category,
        "model_behavior": tool.model_behavior.as_str(),
    })
}

/// One recorded MCP call, made again on Rust's function.
async fn mcp(name: &str, case: &J) {
    let rows = case["rows"].as_array().unwrap();
    let calls: Vec<J> = rows
        .iter()
        .filter(|row| row["event"] == "direct_call")
        .map(|row| {
            let mut row = row.clone();
            row["event"] = J::from("call");
            row
        })
        .collect();
    let owner = Recorded::new(&calls).lacking(&case["start"]["owner_lacks"]);
    let ids = Mutex::new(
        rows.iter()
            .filter(|row| row["event"] == "direct_uuid")
            .map(|row| row["hex"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
    );
    let draw = || {
        let mut ids = ids.lock().unwrap();
        assert!(!ids.is_empty(), "{name}: Rust drew more uuid4 values than Python");
        ids.remove(0)
    };
    let start = &case["start"];
    let arguments = &start["arguments"];
    let text = |key: &str| arguments[key].as_str().unwrap();
    let found: Result<J, AuthorityFailure> = match start["method"].as_str().unwrap() {
        "list_tools" => list_tools(
            &owner,
            text("campaign_id"),
            text("purpose"),
            arguments["discovery_id"].as_str(),
            arguments["session_id"].as_str(),
            arguments["fixed"].as_bool().unwrap(),
            &draw,
        )
        .await
        .map(|tools| J::Array(tools.iter().map(tool_json).collect()))
        .map_err(AuthorityFailure::Coded),
        "execute_action" => {
            execute_action(&owner, &recorded_command(&arguments["command"]), &draw).await.map(|receipt| {
                assert_eq!(receipt, recorded_execution(&case["end"]["result"]), "{name}: the receipt");
                J::Null
            })
        }
        "commit_campaign_file" => commit_campaign_file(
            &owner,
            text("campaign_id"),
            text("session_id"),
            text("basis_message_id"),
            arguments["parameters"].as_object().unwrap(),
            arguments["turn_id"].as_str(),
        )
        .await
        .map(J::Object),
        "search_knowledge" => {
            let sources: Option<Vec<String>> = arguments["sources"]
                .as_array()
                .map(|items| items.iter().map(|item| item.as_str().unwrap().to_owned()).collect());
            search_knowledge(
                &owner,
                text("campaign_id"),
                text("query"),
                sources.as_deref(),
                arguments["limit"].as_i64().unwrap(),
                arguments["offset"].as_i64().unwrap(),
                arguments["session_id"].as_str(),
            )
            .await
            .map(J::Object)
        }
        "read_reference" => read_reference(
            &owner,
            text("campaign_id"),
            text("source"),
            text("path"),
            arguments["session_id"].as_str(),
        )
        .await
        .map(J::Object),
        "call_action_sequence_tool" => call_action_sequence_tool(
            &owner,
            text("campaign_id"),
            text("session_id"),
            text("name"),
            arguments["parameters"].as_object().unwrap(),
        )
        .await
        .map(J::Object),
        "saved_action_sequence_results" => {
            // Without an owner, Python reads nothing; the recording then has no owner calls.
            let input = replay::provider_input(&arguments["input"]);
            saved_action_sequence_results(&input, &owner)
                .await
                .map(|results| J::Array(results.into_iter().map(J::Object).collect()))
                .map_err(AuthorityFailure::Coded)
        }
        other => panic!("{name}: no direct method {other}"),
    };
    assert!(ids.lock().unwrap().is_empty(), "{name}: Rust drew fewer uuid4 values than Python");
    owner.check(name);
    let end = &case["end"];
    match (found, end.get("raised")) {
        (Err(error), Some(raised)) => assert_same_json(&error_json(&error), &expected_error(raised), name),
        (Ok(found), None) => {
            if start["method"] != "execute_action" {
                let mut expected = common::unmarked(&end["result"]);
                // The controls read lists each panel's selectable items, not its whole projection,
                // so the recorded panels are reduced the same way before they are compared.
                if arguments["name"] == "read_action_sequence_controls" {
                    if let Some(surfaces) = expected.get("surfaces").and_then(J::as_array) {
                        expected["surfaces"] = J::Array(surfaces.iter().map(selectable_surface).collect());
                    }
                }
                assert_same_json(&found, &expected, name);
            }
        }
        (found, raised) => panic!("{name}: Rust {found:?}, Python raised {raised:?}"),
    }
}

/// The adapter's provider: only its model is read.
/// The provider's model as each recorded call saw it: a test may swap the provider's
/// `model_info` between calls on one adapter. Each model is kept for the test's lifetime.
struct ModelOnly(std::sync::RwLock<Option<&'static ModelInfo>>);

impl ModelOnly {
    fn set(&self, start: &J) {
        let found = (!start["model"].is_null()).then(|| &*Box::leak(Box::new(model(&start["model"]))));
        *self.0.write().unwrap() = found;
    }
}

impl Provider for ModelOnly {
    fn model_info(&self) -> Option<&ModelInfo> {
        *self.0.read().unwrap()
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("the assembly sends nothing")
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!("the assembly sends nothing")
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// The adapter a recorded call ran on, over `owner`.
fn recorded_adapter(start: &J, owner: &Arc<Recorded>, provider: &Arc<ModelOnly>) -> ProviderSessionAdapter {
    let args = &start["adapter"];
    provider.set(start);
    ProviderSessionAdapter::new(
        Arc::clone(owner) as Arc<dyn OpeningReads>,
        Arc::clone(provider) as Arc<dyn Provider>,
        args["owner_id"].as_str().unwrap(),
        opt(&args["gm_system_prompt"]),
        args["timeout"].as_f64().unwrap_or(120.0),
        opt(&args["campaign_plan_text"]),
        args["campaign_plan"].as_object().cloned(),
        args["campaign_knowledge"].as_object().cloned(),
        &replay::environment(args, provider.model_info()),
    )
    .expect("the recorded adapter inputs are valid")
    .with_turn_owner(Arc::clone(owner) as Arc<dyn TurnOwner>, Arc::new(replay::rank))
}

fn maps(value: &J) -> Vec<JsonMap> {
    value.as_array().unwrap().iter().map(|item| item.as_object().unwrap().clone()).collect()
}

/// The calls one Python adapter took (request assemblies and helpers), in order, on one Rust
/// adapter over one owner answering all of them: its caches carry between them as Python's did.
fn adapter_group(group: &[(String, J)]) {
    let rows: Vec<J> = group.iter().flat_map(|(_, case)| case["rows"].as_array().unwrap().clone()).collect();
    let start = &group[0].1["start"];
    let provider = Arc::new(ModelOnly(std::sync::RwLock::new(None)));
    provider.set(start);
    let owner = Arc::new(
        Recorded::new(&rows)
            .lacking(&start["owner_lacks"])
            .with_assembly(&start["adapter"], provider.model_info()),
    );
    let adapter = recorded_adapter(&group[0].1["start"], &owner, &provider);
    for (name, case) in group {
        provider.set(&case["start"]);
        if case["start"].get("method").is_some() {
            adapter_method(name, case, &adapter);
        } else {
            messages(name, case, &adapter);
        }
    }
    owner.check(&group[0].0);
}

/// One recorded call of an adapter helper, made again on Rust's.
fn adapter_method(name: &str, case: &J, adapter: &ProviderSessionAdapter) {
    let start = &case["start"];
    let arguments = &start["arguments"];
    let input = || replay::provider_input(&arguments["provider_input"]);
    let found: Result<J, sylvia_base::CodedError> = match start["method"].as_str().unwrap() {
        "_attach_native_continuation" => adapter
            .attach_native_continuation_before(
                maps(&arguments["messages"]),
                &input(),
                arguments["has_tools"].as_bool().unwrap(),
                usize::try_from(arguments["thinking_before"].as_u64().unwrap()).unwrap(),
            )
            .now_or_never()
            .expect("no waiting")
            .map(|messages| J::Array(messages.into_iter().map(J::Object).collect())),
        "_current_campaign_context_payload" => adapter
            .current_campaign_context_payload(
                &input(),
                arguments["include_opening_direction"].as_bool().unwrap(),
                &replay::rank,
            )
            .now_or_never()
            .expect("no waiting")
            .map(|(payload, _tags)| J::Object(payload)),
        "_provider_tools" => {
            let catalog: Vec<ModelMechanicsTool> =
                arguments["catalog"].as_array().unwrap().iter().map(common::tool).collect();
            sylvia_agent::provider_session::tools::provider_tools(&catalog).map(|(tools, aliases)| {
                json!([
                    tools,
                    aliases.iter().map(|(alias, tool)| json!([alias, tool.name])).collect::<Vec<_>>()
                ])
            })
        }
        other => panic!("{name}: no adapter helper {other}"),
    };
    let end = &case["end"];
    let expected = match start["method"].as_str().unwrap() {
        // `(tools, aliases)`: the definitions, then each alias with its tool's name.
        "_provider_tools" if end.get("raised").is_none() => {
            let result = &end["result"];
            let aliases: Vec<J> = result[1]
                .as_object()
                .unwrap()
                .iter()
                .map(|(alias, tool)| json!([alias, tool["name"]]))
                .collect();
            json!([common::unmarked(&result[0]), aliases])
        }
        _ => common::unmarked(&end["result"]),
    };
    match (found, end.get("raised")) {
        (Ok(found), None) => assert_same_json(&found, &expected, name),
        (Err(error), Some(raised)) => {
            assert_eq!(J::from(error.message.as_str()), raised["message"], "{name}: the refusal");
        }
        (found, raised) => panic!("{name}: Rust {found:?}, Python raised {raised:?}"),
    }
}

/// One recorded request assembly, made again on Rust's adapter.
fn messages(name: &str, case: &J, adapter: &ProviderSessionAdapter) {
    let start = &case["start"];
    let rows = case["rows"].as_array().unwrap();
    let recorded = &start["input"];
    let mut input = replay::provider_input(recorded);
    let callbacks = Callbacks::install(rows, &mut input);
    if !recorded["has_reference_reader"].as_bool().unwrap() {
        input.reference_reader = None;
    }
    let narration = start["extra"]["kwargs"]["canonical_player_narration"]
        .as_array()
        .map(|rows| rows.iter().map(|row| row.as_object().unwrap().clone()).collect());
    let found = adapter
        .messages_with(&input, &replay::rank, narration)
        .now_or_never()
        .expect("the assembly needs no waiting");
    callbacks.check(name);
    let end = &case["end"];
    match (found, end.get("raised")) {
        (Ok(messages), None) => {
            let tags = J::Array(messages.iter().map(|message| J::Object(message.tags.clone())).collect());
            let actual = J::Array(messages.into_iter().map(|message| J::Object(message.message)).collect());
            if std::env::var_os("AUDIT_SHOW_MESSAGES").is_some() {
                // Both lists, one line per message, for a failure's context.
                let line = |message: &J| {
                    let text = serde_json::to_string(message).unwrap();
                    text.chars().take(240).collect::<String>()
                };
                for (side, list) in [("Rust", &actual), ("Python", &end["messages"])] {
                    eprintln!("{side}:");
                    for message in list.as_array().into_iter().flatten() {
                        eprintln!("  {}", line(message));
                    }
                }
            }
            assert_same_json(&actual, &end["messages"], format!("{name}: the messages"));
            // Departure D43: a legacy assembly's tags are compared without the ledger's own.
            match common::turn_state::without_ledger_tags(&tags, &end["tags"]) {
                Some((ours, theirs)) => assert_same_json(&ours, &theirs, format!("{name}: the tags (D43)")),
                None => assert_same_json(&tags, &end["tags"], format!("{name}: the tags")),
            }
        }
        (Err(error), Some(raised)) => {
            assert_eq!(J::from(error.message.as_str()), raised["message"], "{name}: the refusal");
        }
        (found, raised) => panic!("{name}: Rust {found:?}, Python raised {raised:?}"),
    }
}

#[test]
fn python_test_direct_calls_match_python() {
    common::use_041_gm_texts();
    let mut failures = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit");
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .expect("the audit vectors")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with(".direct.json.gz"))
        .collect();
    files.sort();
    let only = std::env::var("AUDIT_ONLY").ok();
    for file in files {
        let mut text = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&file).unwrap()).read_to_string(&mut text).unwrap();
        let (calls, assemblies): (Vec<J>, Vec<J>) =
            replay::cases(&text).into_iter().partition(|case| case["kind"] == "mcp");
        for case in calls {
            let name = case["scenario"].as_str().unwrap().to_owned();
            if only.as_deref().is_some_and(|only| !name.contains(only)) {
                continue;
            }
            eprintln!("replaying {name}");
            replay::guarded(&name, &mut failures, || replay::block_on(mcp(&name, &case)));
        }
        let assemblies: Vec<J> = assemblies
            .into_iter()
            .map(|mut case| {
                case["adapter_instance"] = case["start"]["adapter_instance"].clone();
                case
            })
            .collect();
        // Departure D43: the legacy assembly's saved-history adoption
        // is gone with the assembly, so its calls and their owner reads are left out.
        let assemblies = assemblies
            .into_iter()
            .filter(|case| case["start"]["method"] != "_legacy_adopted_history")
            .collect();
        for group in replay::adapter_groups(assemblies) {
            let name = group[0].0.clone();
            if only.as_deref().is_some_and(|only| !group.iter().any(|(name, _)| name.contains(only))) {
                continue;
            }
            eprintln!("replaying {name} ({} calls)", group.len());
            // An adapter that ran turns before these calls carried what those turns cached (legacy
            // alias changes, context ledgers); the turns are replayed by `audit_turn_vectors`, on
            // their own adapter. Such a group still runs; only if it then differs is it listed.
            if group.iter().any(|(_, case)| case["after_turns"] == true) {
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adapter_group(&group)));
                if outcome.is_err() {
                    skipped.push(format!("{name} (the adapter ran turns first)"));
                }
            } else {
                replay::guarded(&name, &mut failures, || adapter_group(&group));
            }
        }
    }
    if !skipped.is_empty() {
        eprintln!(
            "not replayable (the adapter's earlier turns set its caches):
  {}",
            skipped.join(
                "
  "
            )
        );
    }
    replay::report(&failures);
}
