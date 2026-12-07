//! Compare one provider round's request helpers (T2c) with Python.
//!
//! Regenerate with `tests/vectors/generate_request_vectors.py`. Every expected value was read
//! back from the Python functions; the adapter's helpers run against a scripted owner whose
//! calls (in order, with results) Rust must make too.

mod common;

use common::{map, maps, session_record, text, Recorded};
use indexmap::IndexMap;
use serde_json::Value as J;
use std::sync::Arc;
use sylvia_agent::native_continuation::{attach_chat_metadata, requires_reasoning_with_tools};
use sylvia_agent::owner_port::{OpeningReads, TurnOwner};
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_agent::provider_session::request::{
    contains_serialized_tool_call, forced_single_tool_call_from_json, legacy_tool_exchange,
    native_content_for_text_operation,
};
use sylvia_agent::provider_turn::state::ToolCallAssembly;
use sylvia_agent::session_loop::{ProviderControl, SessionProviderInput};
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::session::SessionContext;
use sylvia_provider::config::env::Environment;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/request_vectors.json")).expect("vector file is valid JSON")
}

fn outcome(result: CodedResult<J>) -> J {
    match result {
        Ok(value) => serde_json::json!({"result": value}),
        Err(error) => serde_json::json!({"error": {"code": error.code, "message": error.message}}),
    }
}

fn maps_json(messages: Vec<JsonMap>) -> J {
    J::Array(messages.into_iter().map(J::Object).collect())
}

fn tool(name: &str) -> ModelMechanicsTool {
    ModelMechanicsTool::new("p", "1", "0".repeat(64), name, "c", JsonMap::new())
}

#[test]
fn text_helpers_match_python() {
    let vectors = vectors();
    for case in vectors["serialized"].as_array().unwrap() {
        assert_eq!(
            J::Bool(contains_serialized_tool_call(case["text"].as_str().unwrap())),
            case["result"],
            "{case}"
        );
    }
    for case in vectors["forced"].as_array().unwrap() {
        let aliases: IndexMap<String, ModelMechanicsTool> = case["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|alias| (alias.as_str().unwrap().to_owned(), tool(alias.as_str().unwrap())))
            .collect();
        let mut drawn = 0;
        let result = forced_single_tool_call_from_json(case["text"].as_str().unwrap(), &aliases, || {
            drawn += 1;
            format!("id{drawn:030}")
        });
        let result = result.map_or(J::Null, |assembly| {
            serde_json::json!({"__class__": "_ToolCallAssembly", "call_id": assembly.call_id, "name": assembly.name, "arguments": assembly.arguments})
        });
        assert_eq!(text(&result), text(&case["result"]), "{case}");
        assert_eq!(J::from(drawn), case["ids_drawn"], "{case}");
    }
    let assembly =
        ToolCallAssembly { call_id: "call-1".into(), name: "tool_a".into(), arguments: "{\"x\":1}".into() };
    for case in vectors["native_text"].as_array().unwrap() {
        let blocks = case["blocks"].as_array().map(|_| maps(&case["blocks"]));
        let result =
            native_content_for_text_operation(blocks.as_ref(), case["text"].as_str().unwrap(), &assembly)
                .unwrap();
        assert_eq!(text(&result.map_or(J::Null, maps_json)), text(&case["result"]), "{case}");
    }
    for case in vectors["legacy_exchange"].as_array().unwrap() {
        let changes: IndexMap<String, Option<String>> = case["changes"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().map(str::to_owned)))
            .collect();
        let result = legacy_tool_exchange(
            &map(&case["assistant"]),
            case["calls"].as_array().unwrap(),
            &maps(&case["results"]),
            &changes,
        )
        .unwrap();
        assert_eq!(text(&maps_json(result)), text(&case["result"]), "{case}");
    }
    for case in vectors["chat_metadata"].as_array().unwrap() {
        let result = attach_chat_metadata(
            &map(&case["message"]),
            Some(&case["metadata"]),
            case["required"].as_bool().unwrap(),
        )
        .map(J::Object);
        assert_eq!(text(&outcome(result)), text(&case["outcome"]), "{case}");
    }
}

fn model(value: &J) -> Option<ModelInfo> {
    value.is_object().then(|| common::model(value))
}

#[test]
fn reasoning_rule_matches_python() {
    for case in vectors()["reasoning"].as_array().unwrap() {
        let model = model(&case["model"]);
        let result = requires_reasoning_with_tools(model.as_ref(), case["has_tools"].as_bool().unwrap());
        assert_eq!(J::Bool(result), case["result"], "{case}");
    }
}

/// A provider that only carries a model.
struct ModelOnly(ModelInfo);

impl Provider for ModelOnly {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.0)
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

fn adapter(model: &J, owner: Arc<Recorded>) -> ProviderSessionAdapter {
    ProviderSessionAdapter::new(
        Arc::clone(&owner) as Arc<dyn OpeningReads>,
        Arc::new(ModelOnly(common::model(model))),
        "owner",
        None,
        120.0,
        None,
        None,
        None,
        &Environment::default(),
    )
    .unwrap()
    .with_turn_owner(owner as Arc<dyn TurnOwner>, Arc::new(|_, _| Ok(Vec::new())))
}

fn provider_input() -> SessionProviderInput {
    let session = session_record(&serde_json::json!({
        "session_id": "session-1", "campaign_id": "campaign-1", "role": "dm", "provider_id": "prov",
        "model_id": "mod", "status": "active", "parent_session_id": null, "selected_skill": null, "scope": [],
        "reasoning_effort": null, "reasoning_effort_once": null,
    }));
    let history = SessionContext { session: session.clone(), messages: Vec::new() };
    SessionProviderInput::new(session, history, Vec::new(), Arc::new(ProviderControl::new()))
}

fn coded_outcome(result: CodedResult<Vec<JsonMap>>) -> J {
    outcome(result.map(maps_json))
}

#[test]
fn request_messages_match_python() {
    for case in vectors()["request_messages"].as_array().unwrap() {
        let adapter = adapter(&case["model"], Arc::new(Recorded::new(&[])));
        let result = adapter.request_messages(maps(&case["messages"]));
        assert_eq!(text(&coded_outcome(result)), text(&case["outcome"]), "{case}");
    }
}

#[tokio::test]
async fn native_continuation_matches_python() {
    for case in vectors()["native"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let owner = Arc::new(Recorded::new(case["calls"].as_array().unwrap()));
        let adapter = adapter(&case["model"], Arc::clone(&owner));
        let result = adapter
            .attach_native_continuation(
                maps(&case["messages"]),
                &provider_input(),
                case["has_tools"].as_bool().unwrap(),
            )
            .await;
        assert_eq!(text(&coded_outcome(result)), text(&case["outcome"]), "{name}");
        owner.check(name);
    }
}

#[tokio::test]
async fn legacy_adoption_matches_python() {
    let model = serde_json::json!({
        "id": "openai_compat/standin-narrator", "name": "standin-narrator", "provider_name": "openai_compat",
        "provider_key": "openai_compat", "provider_mode": "api", "transport": "chat_completions",
        "provider_model_id": "standin-narrator", "context_window": null, "max_output_tokens": null,
    });
    for case in vectors()["adoption"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let owner = Arc::new(Recorded::new(case["calls"].as_array().unwrap()));
        let adapter = adapter(&model, Arc::clone(&owner));
        let result = adapter.legacy_adopted_history(maps(&case["messages"]), "campaign-1").await;
        assert_eq!(text(&coded_outcome(result)), text(&case["outcome"]), "{name}");
        owner.check(name);
    }
}

/// #220 (differences row 72), beyond Python's cases: on Claude Code a tool-call exchange is
/// replayed with its saved native content, thinking included, so a fresh process sends what a
/// kept one sent. Below the journal's thinking floor the thinking is left out. The content only
/// saves cost: when it is missing, foreign or for other calls the message stays as saved, and
/// no refusal is raised even though the exchange recorded it as required.
#[tokio::test]
async fn claude_code_replays_saved_thinking() {
    let model = serde_json::json!({
        "id": "claude-runtime/opus", "name": "Claude Opus", "provider_name": "Claude",
        "provider_key": "claude_runtime", "provider_mode": "subscription", "transport": "claude_code",
        "provider_model_id": "opus", "context_window": null, "max_output_tokens": null,
    });
    let owner_of_context =
        serde_json::json!({"kind": "gm", "campaign_id": "campaign-1", "session_id": "session-1"});
    let thinking = serde_json::json!({"type": "thinking", "thinking": "Roll first.", "signature": "sig"});
    let call_block = serde_json::json!({"type": "tool_use", "id": "c1", "name": "roll", "input": {}});
    let messages = serde_json::json!([
        {"role": "system", "content": "S"},
        {"role": "assistant", "content": null,
         "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "roll", "arguments": "{}"}}],
         "_native_reference": {"response_id": "resp-1", "requirement": {
             "anthropic_required": true, "provider_id": "prov", "model_id": "mod"}}},
        {"role": "tool", "tool_call_id": "c1", "content": "{}"},
    ]);
    let continuation = |stored: J| {
        serde_json::json!({"event": "call", "name": "provider_continuation", "args": ["session-1", "resp-1"],
                           "kwargs": {"provider_id": "prov", "model_id": "mod"}, "result": stored})
    };
    let context_owner = serde_json::json!({"event": "call", "name": "model_context_owner", "args": ["campaign-1"],
                                           "kwargs": {}, "result": {"kind": "gm", "campaign_id": "campaign-1"}});
    let stored =
        serde_json::json!({"context_owner": owner_of_context, "anthropic_content": [thinking, call_block]});
    let replayed = |owner: &Arc<Recorded>, floor: usize| {
        let adapter = adapter(&model, Arc::clone(owner));
        let messages = maps(&messages);
        async move {
            adapter.attach_native_continuation_before(messages, &provider_input(), true, floor).await.unwrap()
        }
    };

    // Saved content with thinking: replayed whole.
    let owner = Arc::new(Recorded::new(&[continuation(stored.clone()), context_owner.clone()]));
    let sent = replayed(&owner, 0).await;
    assert_eq!(J::Object(sent[1].clone())["anthropic_content"], serde_json::json!([thinking, call_block]));
    assert!(!sent[1].contains_key("_native_reference"));
    owner.check("saved thinking");

    // Below the thinking floor: the call without its thinking.
    let owner = Arc::new(Recorded::new(&[continuation(stored.clone()), context_owner.clone()]));
    let sent = replayed(&owner, 2).await;
    assert_eq!(J::Object(sent[1].clone())["anthropic_content"], serde_json::json!([call_block]));
    owner.check("below the floor");

    // Nothing saved (a backup without Thinking): the message as saved, and no refusal.
    let owner = Arc::new(Recorded::new(&[continuation(J::Null)]));
    let sent = replayed(&owner, 0).await;
    assert!(!sent[1].contains_key("anthropic_content"));
    owner.check("nothing saved");

    // Saved content for another call, or another model context: the message as saved.
    let other_call = serde_json::json!({"context_owner": owner_of_context,
                                        "anthropic_content": [thinking, {"type": "tool_use", "id": "c2"}]});
    let owner = Arc::new(Recorded::new(&[continuation(other_call)]));
    assert!(!replayed(&owner, 0).await[1].contains_key("anthropic_content"));
    owner.check("another call");
    let foreign = serde_json::json!({"context_owner": {"kind": "gm", "campaign_id": "other"},
                                     "anthropic_content": [thinking, call_block]});
    let owner = Arc::new(Recorded::new(&[continuation(foreign), context_owner]));
    assert!(!replayed(&owner, 0).await[1].contains_key("anthropic_content"));
    owner.check("another model context");
}

/// #117: a connection whose model chose the Classic Game Master context gets 0.4.1's request
/// assembly with the tool list of each round, whatever the route's default; the engineering
/// settings still win when they name a mode or a list.
#[test]
fn a_classic_connection_uses_the_legacy_assembly_and_round_lists() {
    let adapter_for = |transport: &str, gm_context: Option<&str>, env: &[(&str, &str)]| {
        let mut model = common::model(&serde_json::json!({
            "id": "prov/mod", "name": "mod", "provider_name": "prov", "provider_key": "anthropic",
            "provider_mode": "byok", "transport": transport, "provider_model_id": "claude-opus-5-5",
            "context_window": null, "max_output_tokens": 4096,
        }));
        model.gm_context = gm_context.map(str::to_owned);
        ProviderSessionAdapter::new(
            Arc::new(Recorded::new(&[])) as Arc<dyn OpeningReads>,
            Arc::new(ModelOnly(model)),
            "owner",
            None,
            120.0,
            None,
            None,
            None,
            &Environment::of(env),
        )
        .unwrap()
    };
    // The Claude API ships the ledger with native deferral.
    let standard = adapter_for("anthropic_messages", None, &[]);
    assert_eq!(standard.context_mode(), "ledger");
    assert_eq!(standard.deferred_tool_list(), Some("native"));
    let classic = adapter_for("anthropic_messages", Some("classic"), &[]);
    assert_eq!(classic.context_mode(), "legacy");
    assert_eq!(classic.deferred_tool_list(), None);
    assert!(!classic.fixed_tool_list() && !classic.one_tool_list());
    // Named engineering settings win over the connection's choice.
    let named = adapter_for(
        "anthropic_messages",
        Some("classic"),
        &[("SYLVIA_GM_CONTEXT_MODE", "ledger"), ("SYLVIA_GM_TOOL_LIST", "fixed")],
    );
    assert_eq!(named.context_mode(), "ledger");
    assert!(named.fixed_tool_list() && named.one_tool_list());
}

/// #117 (differences row 74): every route ships the context ledger and one tool list. A route
/// whose provider defers tools itself does so; any other, or a model there that cannot, gets
/// Sylvia's loader, which a session with room replaces with the whole catalog. A list the
/// engineering setting names is used as named.
#[test]
fn every_route_ships_the_ledger_and_one_list() {
    let adapter_for = |transport: &str, provider_key: &str, model_id: &str, env: &[(&str, &str)]| {
        let model = common::model(&serde_json::json!({
            "id": "prov/mod", "name": "mod", "provider_name": "prov", "provider_key": provider_key,
            "provider_mode": "byok", "transport": transport, "provider_model_id": model_id,
            "context_window": 200000, "max_output_tokens": 4096,
        }));
        ProviderSessionAdapter::new(
            Arc::new(Recorded::new(&[])) as Arc<dyn OpeningReads>,
            Arc::new(ModelOnly(model)),
            "owner",
            None,
            120.0,
            None,
            None,
            None,
            &Environment::of(env),
        )
        .unwrap()
    };
    for (transport, provider_key, model_id, deferral, by_room) in [
        ("chat_completions", "openai", "gpt-6", "loader", true),
        ("responses", "custom", "hosted/model-a", "loader", true),
        ("gemini", "google", "gemini-3-pro", "loader", true),
        ("anthropic_messages", "openrouter", "anthropic/claude-opus-5-5", "loader", true),
        ("anthropic_messages", "anthropic", "claude-opus-5-5", "native", false),
        ("anthropic_messages", "anthropic", "claude-2.1", "loader", true),
        ("claude_code", "claude_code", "claude-opus-5-5", "provider", false),
        ("codex_app_server", "chatgpt", "gpt-6.2-sol", "loader", true),
    ] {
        let adapter = adapter_for(transport, provider_key, model_id, &[]);
        let name = format!("{transport} {provider_key} {model_id}");
        assert_eq!(adapter.context_mode(), "ledger", "{name}");
        assert_eq!(adapter.deferred_tool_list(), Some(deferral), "{name}");
        assert_eq!(adapter.loader_by_room(), by_room, "{name}");
        assert!(adapter.fixed_tool_list() && adapter.one_tool_list(), "{name}");
    }
    // Named settings: the loader asked for is kept whatever the room; rounds and the legacy
    // assembly come back.
    let named = adapter_for("responses", "custom", "hosted/model-a", &[("SYLVIA_GM_TOOL_LIST", "deferred")]);
    assert_eq!((named.deferred_tool_list(), named.loader_by_room()), (Some("loader"), false));
    let rounds = adapter_for(
        "responses",
        "custom",
        "hosted/model-a",
        &[("SYLVIA_GM_CONTEXT_MODE", "legacy"), ("SYLVIA_GM_TOOL_LIST", "rounds")],
    );
    assert_eq!(rounds.context_mode(), "legacy");
    assert_eq!(rounds.deferred_tool_list(), None);
    assert!(!rounds.fixed_tool_list() && !rounds.one_tool_list() && !rounds.loader_by_room());
}

/// Ruleset scenarios' scripted replies run on the Classic Game Master context unless the
/// environment names a mode or a list (differences row 74).
#[test]
fn classic_defaults_fill_only_what_is_not_named() {
    use sylvia_agent::context_ledger::{
        context_mode, deferred_tool_list, fixed_tool_list, tool_list_setting, with_classic_defaults,
    };
    let unnamed = with_classic_defaults(Environment::of(&[("SYLVIA_GM_TOOL_LIST", "something else")]));
    assert_eq!(context_mode(&unnamed, None, None), "legacy");
    assert_eq!(tool_list_setting(&unnamed, None, None), "rounds");
    assert_eq!(deferred_tool_list(&unnamed, None, None, None), None);
    let named = with_classic_defaults(Environment::of(&[
        ("SYLVIA_GM_CONTEXT_MODE", "ledger"),
        ("SYLVIA_GM_TOOL_LIST", "fixed"),
    ]));
    assert_eq!(context_mode(&named, None, None), "ledger");
    assert!(fixed_tool_list(&named));
}
