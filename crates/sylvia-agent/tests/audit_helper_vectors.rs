//! Python test audit (lane 4): pure agent-layer helpers the Python test suite calls directly,
//! replayed on Rust's ports. `vectors/audit_helper_vectors.json` holds each call Python made (the
//! tests' own inputs and neighbours) and what it returned or raised; regenerate with
//! `tests/vectors/generate_audit_helper_vectors.py`.

mod common;

use serde_json::{json, Value as J};
use sylvia_agent::builder::runner::{BuilderLoopGuard, TurnError};
use sylvia_agent::builder::turn::streamed_builder_messages;
use sylvia_agent::provider_session::arguments::{missing_required_arguments, normalize_state_references};
use sylvia_agent::provider_session::campaign_file::{project_response_blocks, validated_raw_response_blocks};
use sylvia_agent::provider_session::context::{bounded_markdown_section, bounded_reference_excerpt};
use sylvia_agent::provider_session::narration_facts::mechanics_narration_facts;
use sylvia_agent::provider_turn::decisions::looks_like_private_deliberation;
use sylvia_agent::stateless_mcp::campaign_file::campaign_file_updates;
use sylvia_agent::stateless_mcp::execute::validation_issues_from_payload;
use sylvia_agent::stateless_mcp::listing::fixed_campaign_file_schema;
use sylvia_agent::stateless_mcp::AuthorityFailure;
use sylvia_agent::tool_exposure::{exposure_conditions, scoped_spell_choices, Condition, ExposureContext};

/// A condition as the Ruleset declared it.
fn condition_json(condition: &Condition) -> J {
    match condition {
        Condition::Spells(spells) => json!({"spells": spells}),
        Condition::EntityField { path, op } => json!({"entity_field": path, "op": op.as_str()}),
    }
}
use sylvia_base::testing::assert_same_json;
use sylvia_base::JsonMap;
use sylvia_domain::error::DomainError;

fn object(value: &J) -> JsonMap {
    value.as_object().cloned().unwrap_or_default()
}

fn optional(value: &J) -> Option<JsonMap> {
    value.as_object().cloned()
}

fn coded(error: sylvia_base::CodedError) -> J {
    json!({"class": error.error_type, "message": error.message})
}

/// A refusal as the generator records Python's: class, message, code and mechanics details.
fn refusal(error: AuthorityFailure) -> J {
    match error {
        AuthorityFailure::Domain(error @ DomainError::Rejected { .. }) => {
            let DomainError::Rejected { code, mechanics, .. } = &error else { unreachable!() };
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
        AuthorityFailure::Domain(error) => json!({"class": error.python_class(), "message": error.message()}),
        AuthorityFailure::Coded(error) => json!({
            "class": error.error_type.unwrap_or("CommandRejected"), "message": error.message, "code": error.code,
        }),
    }
}

fn call(function: &str, arguments: &J) -> Result<J, J> {
    let text = |key: &str| arguments[key].as_str().unwrap();
    let limit = || arguments["limit"].as_u64().unwrap() as usize;
    match function {
        "looks_like_private_deliberation" => Ok(json!(looks_like_private_deliberation(text("text")))),
        "bounded_reference_excerpt" => Ok(json!(bounded_reference_excerpt(text("value"), limit()))),
        "bounded_markdown_section" => {
            Ok(json!(bounded_markdown_section(text("value"), text("heading"), limit())))
        }
        "validated_raw_response_blocks" => validated_raw_response_blocks(
            &arguments["value"],
            // Python's default when the call leaves it out.
            arguments["allow_legacy_dialogue_text"].as_bool().unwrap_or(false),
        )
        .map(|blocks| json!(blocks))
        .map_err(coded),
        "mechanics_narration_facts" => {
            let names: Option<indexmap::IndexMap<String, String>> =
                arguments["entity_display_names"].as_object().map(|names| {
                    names
                        .iter()
                        .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
                        .collect()
                });
            mechanics_narration_facts(
                text("tool_name"),
                &arguments["result"],
                &object(&arguments["current_entities"]),
                &object(&arguments["previous_entities"]),
                optional(&arguments["parameters"]).as_ref(),
                optional(&arguments["current_combat"]).as_ref(),
                names.as_ref(),
            )
            .map(J::Object)
            .map_err(coded)
        }
        "missing_required_arguments" => Ok(json!(missing_required_arguments(
            &object(&arguments["parameters"]),
            &object(&arguments["schema"])
        ))),
        "normalize_state_references" => normalize_state_references(
            &object(&arguments["parameters"]),
            &object(&arguments["schema"]),
            &object(&arguments["state"]),
        )
        .map(J::Object)
        .map_err(coded),
        "campaign_file_updates" => {
            campaign_file_updates(&object(&arguments["arguments"]), &object(&arguments["options"]))
                .map(|updates| json!(updates))
                .map_err(refusal)
        }
        "validation_issues_from_payload" => Ok(J::Array(
            validation_issues_from_payload(Some(&arguments["value"]))
                .iter()
                .map(|issue| J::Object(issue.as_payload()))
                .collect(),
        )),
        "streamed_builder_messages" => {
            let maps = |key: &str| -> Vec<JsonMap> {
                arguments[key].as_array().unwrap().iter().map(object).collect()
            };
            streamed_builder_messages(
                text("message_id"),
                &maps("visible"),
                arguments["history_offset"].as_u64().unwrap() as usize,
                &maps("call_history"),
            )
            .map(|messages| {
                J::Array(
                    messages
                        .into_iter()
                        .map(|(id, kind, content)| json!([id, kind.as_str(), content]))
                        .collect(),
                )
            })
            .map_err(coded)
        }
        "project_response_blocks" => {
            let blocks: Vec<JsonMap> = arguments["blocks"].as_array().unwrap().iter().map(object).collect();
            let participants: Vec<_> =
                arguments["participants"].as_array().unwrap().iter().map(common::participant).collect();
            let continuity = if arguments["continuity"].is_null() {
                Default::default()
            } else {
                common::continuity(&arguments["continuity"])
            };
            let roles: Option<std::collections::HashMap<String, String>> =
                arguments["party_roles"].as_object().map(|roles| {
                    roles
                        .iter()
                        .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
                        .collect()
                });
            project_response_blocks(&blocks, &participants, &continuity, roles.as_ref())
                .map(|(settled, blocks)| json!([settled, blocks]))
                .map_err(coded)
        }
        "fixed_campaign_file_schema" => {
            fixed_campaign_file_schema(&object(&arguments["options"])).map(J::Object).map_err(coded)
        }
        "exposed" => {
            let ids = |key: &str| -> std::collections::BTreeSet<String> {
                arguments[key].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect()
            };
            let state = object(&arguments["state"]);
            let context = ExposureContext::new(&state, &ids("castable_spell_ids"), &ids("asked_spell_ids"));
            Ok(json!(context.exposed(&object(&arguments["schema"]))))
        }
        "exposure_conditions" => {
            let schema = object(&arguments["schema"]);
            Ok(match exposure_conditions(&schema) {
                None => J::Null,
                Some(conditions) => J::Array(conditions.iter().map(condition_json).collect()),
            })
        }
        "scoped_spell_choices" => {
            let castable: Option<std::collections::BTreeSet<String>> = arguments["castable_spell_ids"]
                .as_array()
                .map(|ids| ids.iter().map(|id| id.as_str().unwrap().to_owned()).collect());
            let present = |key: &str| (!arguments[key].is_null()).then(|| &arguments[key]);
            Ok(J::Array(scoped_spell_choices(
                arguments["enum"].as_array().unwrap(),
                castable.as_ref(),
                present("scope"),
                present("aliases"),
            )))
        }
        "builder_loop_guard" => {
            // One guard's calls in order: each refusal (its reason) where Python's raised.
            // Departure D42: Python's per-tool reference stops are gone. An unreadable reference
            // goes back to the model as its tool result, so `finish_tool` never ends the turn.
            let mut guard = BuilderLoopGuard::new();
            for (index, op) in arguments["ops"].as_array().unwrap().iter().enumerate() {
                let args = op["args"].as_array().unwrap();
                let (outcome, expected) = match op["op"].as_str().unwrap() {
                    "finish_tool" => (Ok(()), None),
                    "finish_round" => {
                        let calls: Vec<JsonMap> = args[0].as_array().unwrap().iter().map(object).collect();
                        (guard.finish_round(&calls, args[1].as_array().unwrap()), op["raised"].as_str())
                    }
                    other => panic!("no guard method {other}"),
                };
                let found = match outcome {
                    Ok(()) => None,
                    Err(TurnError::Loop(error)) => Some(error.reason),
                    Err(other) => panic!("{} op {index}: {other:?}", arguments["test"]),
                };
                assert_eq!(found, expected, "{} op {index}", arguments["test"]);
            }
            Ok(J::Null)
        }
        other => panic!("no helper {other}"),
    }
}

#[test]
fn python_helper_calls_match_python() {
    let vectors: J = serde_json::from_str(include_str!("vectors/audit_helper_vectors.json")).unwrap();
    for case in vectors["cases"].as_array().unwrap() {
        let function = case["function"].as_str().unwrap();
        let name = format!("{function} {}", case["arguments"]);
        match (call(function, &case["arguments"]), case.get("raised")) {
            (Ok(found), None) => assert_same_json(&found, &case["result"], &name),
            (Err(found), Some(raised)) => assert_same_json(&found, raised, &name),
            (found, raised) => panic!("{name}: Rust {found:?}, Python raised {raised:?}"),
        }
    }
}
