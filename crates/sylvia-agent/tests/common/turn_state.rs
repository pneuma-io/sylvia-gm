//! The GM turn locals as the tracer dumps them (`trace_turn_phases.py`): read into a
//! [`ProviderTurnState`] and written back in the same shape, so a phase's result compares with
//! Python's. Only assigned locals appear in a dump; message lists carry their ledger tags under
//! `<name>__tags`.

use super::{boundary, map, maps, participant, session_message, strings, text, tool};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value as J};
use sylvia_agent::provider_session::tagged::{
    Tagged, HOST_RECORD_KEY, LEDGER_ENTRY_KEY, LEDGER_KEY, STABLE_KEY,
};
use sylvia_agent::provider_turn::state::{ProviderTurnState, ToolCallAssembly};
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ModelDecisionBoundary, ModelToolBehavior};

/// Locals not written back whole: the current player message and the participants are compared
/// by their identities (`IDENTITIES`), and an actor request is not built before T6.
/// Python's six correction counters and their maximums, replaced by one count of mistakes in a
/// row ([`sylvia_agent::provider_turn::mistakes`]): read from a dump only for the empty-reply count,
/// and not compared.
const PYTHON_COUNTERS: [&str; 10] = [
    "empty_completion_corrections_used",
    "max_empty_completion_corrections",
    "max_missing_required_tool_corrections",
    "max_private_deliberation_corrections",
    "max_rejected_tool_corrections",
    "max_repeated_response_corrections",
    "missing_required_tool_corrections_used",
    "private_deliberation_corrections_used",
    "rejected_tool_corrections_used",
    "repeated_response_corrections_used",
];

pub const READ_ONLY: [&str; 3] = ["current_player_message", "participants", "actor_request"];

/// The identity a dump of a [`READ_ONLY`] local is compared by.
fn identity(key: &str, value: &J) -> Option<J> {
    match key {
        "current_player_message" => Some(value.get("message_id").cloned().unwrap_or(J::Null)),
        "participants" => Some(J::Array(
            value.as_array().unwrap().iter().map(|item| item["participant_id"].clone()).collect(),
        )),
        _ => None,
    }
}

fn tagged_list(messages: &J, tags: &J) -> Vec<Tagged> {
    let tags = tags.as_array().cloned().unwrap_or_default();
    let list: Vec<Tagged> = messages
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, message)| Tagged {
            message: map(message),
            tags: tags.get(index).map(map).unwrap_or_default(),
        })
        .collect();
    if super::departed_case() && !list.iter().any(|message| message.tags.contains_key(STABLE_KEY)) {
        return list.into_iter().enumerate().map(|(index, message)| ledger_stable(index, message)).collect();
    }
    list
}

/// Departure D43: 0.4.1's legacy assembly gave no ledger tags, and GM play now always goes
/// through the context ledger, so a list Python tagged nothing stable is read with the stable
/// tags the assembly gives on the ledger: the first system message and each fixed block.
fn ledger_stable(index: usize, mut message: Tagged) -> Tagged {
    let system = message.message.get("role").and_then(J::as_str) == Some("system");
    let content = message.message.get("content").and_then(J::as_str).unwrap_or("");
    let fixed =
        sylvia_agent::context_ledger::FIXED_BLOCK_PREFIXES.iter().any(|prefix| content.starts_with(prefix));
    if system && (index == 0 || fixed) {
        message.tags.insert(STABLE_KEY.into(), J::Bool(true));
    }
    message
}

/// Departure D43: a legacy list's tags (none stable) and Rust's, both without the ledger's own
/// tags; `None` for a list Python tagged on the ledger, or a case that takes no departure.
pub fn without_ledger_tags(ours: &J, theirs: &J) -> Option<(J, J)> {
    let legacy = super::departed_case() && theirs.as_array()?.iter().all(|tag| tag.get(STABLE_KEY).is_none());
    let strip = |tags: &J| {
        let stripped = tags.as_array().into_iter().flatten().map(|tag| {
            let mut tag = tag.as_object().cloned().unwrap_or_default();
            for key in [STABLE_KEY, LEDGER_KEY, HOST_RECORD_KEY, LEDGER_ENTRY_KEY] {
                tag.shift_remove(key);
            }
            J::Object(tag)
        });
        J::Array(stripped.collect())
    };
    legacy.then(|| (strip(ours), strip(theirs)))
}

fn set_of(value: &J) -> IndexSet<String> {
    strings(&value["__set__"]).into_iter().collect()
}

fn tools(value: &J) -> Vec<ModelMechanicsTool> {
    value.as_array().unwrap().iter().map(tool).collect()
}

fn opt_maps(value: &J) -> Option<Vec<JsonMap>> {
    (!value.is_null()).then(|| maps(value))
}

/// Read a dump's turn locals.
pub fn load(dump: &J) -> ProviderTurnState {
    let mut state = ProviderTurnState::default();
    let flag = |value: &J| value.as_bool().unwrap();
    for (name, value) in dump["obligations"].as_object().unwrap() {
        let o = &mut state.obligations;
        let slot = match name.as_str() {
            "buffered_narration_needs_disposition" => &mut o.buffered_narration_needs_disposition,
            "campaign_file_narration_pending" => &mut o.campaign_file_narration_pending,
            "force_campaign_file_update" => &mut o.force_campaign_file_update,
            "pending_failed_tool_call" => &mut o.pending_failed_tool_call,
            "player_intent_pending" => &mut o.player_intent_pending,
            "player_intent_resolution_required" => &mut o.player_intent_resolution_required,
            "engine_transition_review_pending" => &mut o.engine_transition_review_pending,
            "provisional_tool_prose_pending" => &mut o.provisional_tool_prose_pending,
            other => panic!("unknown obligation {other}"),
        };
        *slot = flag(value);
    }
    for (name, value) in dump["progress"].as_object().unwrap() {
        let p = &mut state.progress;
        let slot = match name.as_str() {
            "campaign_file_disposition_in_exchange" => &mut p.campaign_file_disposition_in_exchange,
            "any_commit_in_exchange" => &mut p.any_commit_in_exchange,
            "campaign_file_commit_in_exchange" => &mut p.campaign_file_commit_in_exchange,
            "state_changing_call_submitted" => &mut p.state_changing_call_submitted,
            "round_failed" => &mut p.round_failed,
            "sequence_execution_stopped" => &mut p.sequence_execution_stopped,
            other => panic!("unknown progress {other}"),
        };
        *slot = flag(value);
    }
    for (name, value) in dump["decisions"].as_object().unwrap() {
        let k = &mut state.decisions;
        let slot = match name.as_str() {
            "gm_boundary_decision" => &mut k.gm_boundary_decision,
            "player_boundary_narration" => &mut k.player_boundary_narration,
            other => panic!("unknown decision {other}"),
        };
        *slot = flag(value);
    }
    let locals = dump["locals"].as_object().unwrap();
    let l = &mut state.locals;
    for (name, value) in locals {
        let text = || value.as_str().unwrap().to_owned();
        let int = || value.as_i64().unwrap();
        let tags = |key: &str| locals.get(&format!("{key}__tags")).cloned().unwrap_or(J::Null);
        match name.as_str() {
            name if name.ends_with("__tags") || name.ends_with("__is_messages") => {}
            "empty_completion_corrections_used" => {
                for _ in 0..int() {
                    state.mistakes.record();
                }
            }
            name if PYTHON_COUNTERS.contains(&name) => {}
            "actor_request" => {
                assert!(value.is_null(), "an actor request is not loaded yet");
                l.actor_request = None;
            }
            "aliases" => {
                l.aliases = value.as_object().unwrap().iter().map(|(k, v)| (k.clone(), tool(v))).collect()
            }
            "assemblies" => {
                l.assemblies = value
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| {
                        let text = |key: &str| v[key].as_str().unwrap().to_owned();
                        (
                            k.parse().unwrap(),
                            ToolCallAssembly {
                                call_id: text("call_id"),
                                name: text("name"),
                                arguments: text("arguments"),
                            },
                        )
                    })
                    .collect()
            }
            "assembly" => {
                let text = |key: &str| value[key].as_str().unwrap().to_owned();
                l.assembly = ToolCallAssembly {
                    call_id: text("call_id"),
                    name: text("name"),
                    arguments: text("arguments"),
                };
            }
            "catalog_tool" => l.catalog_tool = Some(tool(value)),
            "empty_collection_paths" => l.empty_collection_paths = strings(value),
            "facts" => l.facts = value.as_object().cloned(),
            "finish_reason" => l.finish_reason = text(),
            "missing" => l.missing = strings(value),
            "mutation_attempted_before_call" => l.mutation_attempted_before_call = flag(value),
            "narration" => l.narration = text(),
            "ooc_ack_missing" => l.ooc_ack_missing = flag(value),
            "ordered" => {
                l.ordered = value
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| {
                        let text = |key: &str| v[key].as_str().unwrap().to_owned();
                        ToolCallAssembly {
                            call_id: text("call_id"),
                            name: text("name"),
                            arguments: text("arguments"),
                        }
                    })
                    .collect()
            }
            "parameters" => l.parameters = map(value),
            "parameters_establish_changes" => l.parameters_establish_changes = flag(value),
            "pending_boundary" => l.pending_boundary = (!value.is_null()).then(|| boundary(value)),
            "provider_tool_call_required" => l.provider_tool_call_required = flag(value),
            "required_tool_failures" => l.required_tool_failures = set_of(value),
            "revised_narration" => l.revised_narration = value.clone(),
            "revised_narration_supplied" => l.revised_narration_supplied = flag(value),
            "revised_raw_blocks" => l.revised_raw_blocks = opt_maps(value),
            "round_has_non_narrative_call" => l.round_has_non_narrative_call = flag(value),
            "selected_raw_blocks" => l.selected_raw_blocks = opt_maps(value),
            "settled_narration" => l.settled_narration = value.as_str().map(str::to_owned),
            "unsupported_speakers" => l.unsupported_speakers = flag(value),
            "update" => l.update = map(value),
            "assistant_reasoning" => l.assistant_reasoning = strings(value),
            "assistant_text" => l.assistant_text = strings(value),
            "basis_message_id" => l.basis_message_id = value.as_str().map(str::to_owned),
            "behavior" => l.behavior = ModelToolBehavior::parse(value.as_str().unwrap()),
            "buffered_narration" => l.buffered_narration = value.as_str().map(str::to_owned),
            "buffered_raw_response_blocks" => l.buffered_raw_response_blocks = opt_maps(value),
            "buffered_response_blocks" => l.buffered_response_blocks = opt_maps(value),
            "campaign_file_disposition_supported" => l.campaign_file_disposition_supported = flag(value),
            "campaign_file_mutation_attempted" => l.campaign_file_mutation_attempted = flag(value),
            "campaign_id" => l.campaign_id = text(),
            "canonical_player_narration" => l.canonical_player_narration = maps(value),
            "committed_action_ids" => l.committed_action_ids = set_of(value),
            "context_fields" => l.context_fields = map(value),
            "context_owner" => l.context_owner = value.as_object().cloned(),
            "current_application_controls" => l.current_application_controls = maps(value),
            "current_catalog" => l.current_catalog = tools(value),
            "current_player_action" => l.current_player_action = value.as_str().map(str::to_owned),
            "current_player_message" => {
                l.current_player_message = (!value.is_null()).then(|| session_message(value));
            }
            "current_user_wire_text" => l.current_user_wire_text = value.as_str().map(str::to_owned),
            "decision_boundary" => l.decision_boundary = (!value.is_null()).then(|| boundary(value)),
            "direct_response" => l.direct_response = flag(value),
            "discovery_id" => l.discovery_id = text(),
            "entity_display_names" => {
                l.entity_display_names = value
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
                    .collect()
            }
            "exchange_messages" => {
                assert_eq!(locals.get("exchange_messages__is_messages"), Some(&J::Bool(true)));
            }
            "inference_id" => l.inference_id = text(),
            "inference_messages" => l.inference_messages = tagged_list(value, &tags("inference_messages")),
            "local_tool_failures" => l.local_tool_failures = set_of(value),
            "local_tool_results" => {
                l.local_tool_results =
                    value.as_object().unwrap().iter().map(|(k, v)| (k.clone(), map(v))).collect()
            }
            "mechanics_action_ids" => l.mechanics_action_ids = text_map(value),
            "mechanics_parameters" => l.mechanics_parameters = map_map(value),
            "mechanics_pre_entities" => l.mechanics_pre_entities = map_map(value),
            "mechanics_preparation_scopes" => {
                l.mechanics_preparation_scopes = map(value).into_iter().collect()
            }
            "mechanics_tool_behaviors" => {
                l.mechanics_tool_behaviors = value
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k.clone(), ModelToolBehavior::parse(v.as_str().unwrap()).unwrap()))
                    .collect()
            }
            "mechanics_tool_names" => l.mechanics_tool_names = text_map(value),
            "messages" => l.messages = tagged_list(value, &tags("messages")),
            "native_assistant_content" => l.native_assistant_content = opt_maps(value),
            "native_chat_metadata" => l.native_chat_metadata = value.as_object().cloned(),
            "ooc_ack_required" => l.ooc_ack_required = flag(value),
            "opening_footing" => l.opening_footing = value.as_object().cloned(),
            "opening_request" => l.opening_request = flag(value),
            "participant_ooc_only" => l.participant_ooc_only = flag(value),
            "participants" => l.participants = value.as_array().unwrap().iter().map(participant).collect(),
            "pending_narration_facts" => l.pending_narration_facts = maps(value),
            "post_commit_tool_required" => l.post_commit_tool_required = flag(value),
            "post_mechanics_recovery" => l.post_mechanics_recovery = flag(value),
            "previous_player_action" => l.previous_player_action = value.as_str().map(str::to_owned),
            "previous_player_facing_response" => {
                l.previous_player_facing_response = value.as_str().map(str::to_owned)
            }
            "private_deliberation_correction_message" => {
                l.private_deliberation_correction_message = value.as_object().cloned()
            }
            "provider_round" => l.provider_round = int(),
            "provider_tool_schemas" => l.provider_tool_schemas = map_map(value),
            "required_tool_call_correction_message" => {
                l.required_tool_call_correction_message = value.as_object().cloned()
            }
            "required_transitions" => l.required_transitions = tools(value),
            "resumed_messages" => l.resumed_messages = tagged_list(value, &tags("resumed_messages")),
            "round_finish_reason" => l.round_finish_reason = value.as_str().map(str::to_owned),
            "saved_sequence_results" => l.saved_sequence_results = maps(value),
            "sequence_narration_facts" => l.sequence_narration_facts = maps(value),
            "tools" => l.tools = maps(value),
            other => panic!("the state reader does not read {other} yet"),
        }
    }
    state
}

fn text_map(value: &J) -> IndexMap<String, String> {
    value.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect()
}

fn map_map(value: &J) -> IndexMap<String, JsonMap> {
    value.as_object().unwrap().iter().map(|(k, v)| (k.clone(), map(v))).collect()
}

/// `plain(ModelMechanicsTool)`.
pub fn tool_json(tool: &ModelMechanicsTool) -> J {
    json!({
        "__class__": "ModelMechanicsTool",
        "package_id": tool.package_id,
        "package_version": tool.package_version,
        "package_sha256": tool.package_sha256,
        "name": tool.name,
        "capability": tool.capability,
        "input_schema": tool.input_schema,
        "parameter_derivations": tool.parameter_derivations,
        "description": tool.description,
        "category": tool.category,
        "model_behavior": tool.model_behavior.as_str(),
    })
}

/// `plain(ModelDecisionBoundary)`.
pub fn boundary_json(boundary: &ModelDecisionBoundary) -> J {
    json!({
        "__class__": "ModelDecisionBoundary",
        "owner": boundary.owner.as_str(),
        "actor_id": boundary.actor_id,
        "actor_name": boundary.actor_name,
        "actor_state": boundary.actor_state,
        "campaign_revision": boundary.campaign_revision,
        "active_side_id": boundary.active_side_id,
        "focused_actor_id": boundary.focused_actor_id,
        "eligible_actors": boundary.eligible_actors.iter().map(|actor| json!({
            "__class__": "ModelDecisionActor",
            "actor_id": actor.actor_id,
            "actor_name": actor.actor_name,
            "actor_state": actor.actor_state,
        })).collect::<Vec<_>>(),
        "preparation": boundary.preparation,
    })
}

fn set_json(set: &IndexSet<String>) -> J {
    let mut items: Vec<&String> = set.iter().collect();
    items.sort();
    json!({"__set__": items})
}

fn put<T>(out: &mut JsonMap, name: &str, value: &T, write: impl FnOnce(&T) -> J) {
    out.insert(name.into(), write(value));
}

fn messages_json(out: &mut JsonMap, name: &str, messages: &[Tagged]) {
    out.insert(name.into(), J::Array(messages.iter().map(|m| J::Object(m.message.clone())).collect()));
    out.insert(
        format!("{name}__tags"),
        J::Array(messages.iter().map(|m| J::Object(m.tags.clone())).collect()),
    );
}

/// Write the turn locals in the dump's shape (the read-only ones are left out).
pub fn dump(state: &ProviderTurnState) -> J {
    let flags = |pairs: &[(&str, &bool)]| -> J {
        J::Object(pairs.iter().map(|(name, value)| ((*name).into(), J::Bool(**value))).collect())
    };
    let o = &state.obligations;
    let p = &state.progress;
    let k = &state.decisions;
    let l = &state.locals;
    let mut out = JsonMap::new();
    let tools_json = |tools: &Vec<ModelMechanicsTool>| J::Array(tools.iter().map(tool_json).collect());
    let to = |value: &dyn erased::ToJson| value.to_json();
    put(&mut out, "aliases", &l.aliases, |aliases| {
        J::Object(aliases.iter().map(|(k, v)| (k.clone(), tool_json(v))).collect())
    });
    put(&mut out, "assemblies", &l.assemblies, |assemblies| {
        J::Object(
            assemblies
                .iter()
                .map(|(k, v)| {
                    (k.to_string(), json!({"__class__": "_ToolCallAssembly", "call_id": v.call_id, "name": v.name, "arguments": v.arguments}))
                })
                .collect(),
        )
    });
    put(
        &mut out,
        "assembly",
        &l.assembly,
        |v| json!({"__class__": "_ToolCallAssembly", "call_id": v.call_id, "name": v.name, "arguments": v.arguments}),
    );
    if let Some(tool) = &l.catalog_tool {
        out.insert("catalog_tool".into(), tool_json(tool));
    }
    put(&mut out, "empty_collection_paths", &l.empty_collection_paths, |v| to(v));
    put(&mut out, "facts", &l.facts, |v| to(v));
    put(&mut out, "finish_reason", &l.finish_reason, |v| to(v));
    put(&mut out, "missing", &l.missing, |v| to(v));
    put(&mut out, "narration", &l.narration, |v| to(v));
    put(&mut out, "ordered", &l.ordered, |v| {
        J::Array(
            v.iter()
                .map(|a| json!({"__class__": "_ToolCallAssembly", "call_id": a.call_id, "name": a.name, "arguments": a.arguments}))
                .collect(),
        )
    });
    put(&mut out, "parameters", &l.parameters, |v| to(v));
    put(&mut out, "pending_boundary", &l.pending_boundary, |v| v.as_ref().map_or(J::Null, boundary_json));
    put(&mut out, "required_tool_failures", &l.required_tool_failures, set_json);
    put(&mut out, "revised_narration", &l.revised_narration, |v| v.clone());
    put(&mut out, "revised_raw_blocks", &l.revised_raw_blocks, |v| to(v));
    put(&mut out, "selected_raw_blocks", &l.selected_raw_blocks, |v| to(v));
    put(&mut out, "settled_narration", &l.settled_narration, |v| to(v));
    put(&mut out, "update", &l.update, |v| to(v));
    for (name, slot) in [
        ("mutation_attempted_before_call", &l.mutation_attempted_before_call),
        ("ooc_ack_missing", &l.ooc_ack_missing),
        ("parameters_establish_changes", &l.parameters_establish_changes),
        ("provider_tool_call_required", &l.provider_tool_call_required),
        ("revised_narration_supplied", &l.revised_narration_supplied),
        ("round_has_non_narrative_call", &l.round_has_non_narrative_call),
        ("unsupported_speakers", &l.unsupported_speakers),
    ] {
        put(&mut out, name, slot, |v| J::Bool(*v));
    }
    put(&mut out, "assistant_reasoning", &l.assistant_reasoning, |v| to(v));
    put(&mut out, "assistant_text", &l.assistant_text, |v| to(v));
    put(&mut out, "basis_message_id", &l.basis_message_id, |v| to(v));
    if let Some(behavior) = l.behavior {
        out.insert("behavior".into(), J::from(behavior.as_str()));
    }
    put(&mut out, "buffered_narration", &l.buffered_narration, |v| to(v));
    put(&mut out, "buffered_raw_response_blocks", &l.buffered_raw_response_blocks, |v| to(v));
    put(&mut out, "buffered_response_blocks", &l.buffered_response_blocks, |v| to(v));
    put(&mut out, "campaign_file_disposition_supported", &l.campaign_file_disposition_supported, |v| to(v));
    put(&mut out, "campaign_file_mutation_attempted", &l.campaign_file_mutation_attempted, |v| to(v));
    put(&mut out, "campaign_id", &l.campaign_id, |v| to(v));
    put(&mut out, "canonical_player_narration", &l.canonical_player_narration, |v| to(v));
    put(&mut out, "committed_action_ids", &l.committed_action_ids, set_json);
    put(&mut out, "context_fields", &l.context_fields, |v| to(v));
    put(&mut out, "context_owner", &l.context_owner, |v| to(v));
    put(&mut out, "current_application_controls", &l.current_application_controls, |v| to(v));
    put(&mut out, "current_catalog", &l.current_catalog, tools_json);
    put(&mut out, "current_player_action", &l.current_player_action, |v| to(v));
    put(&mut out, "current_player_message", &l.current_player_message, |v| {
        v.as_ref().map_or(J::Null, |message| json!({"message_id": message.message_id()}))
    });
    put(&mut out, "participants", &l.participants, |v| {
        J::Array(v.iter().map(|item| json!({"participant_id": item.participant_id()})).collect())
    });
    put(&mut out, "current_user_wire_text", &l.current_user_wire_text, |v| to(v));
    put(&mut out, "decision_boundary", &l.decision_boundary, |v| v.as_ref().map_or(J::Null, boundary_json));
    put(&mut out, "direct_response", &l.direct_response, |v| to(v));
    put(&mut out, "discovery_id", &l.discovery_id, |v| to(v));
    put(&mut out, "entity_display_names", &l.entity_display_names, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), J::from(v.as_str()))).collect())
    });
    out.insert(
        "exchange_messages".into(),
        J::Array(l.messages.iter().map(|m| J::Object(m.message.clone())).collect()),
    );
    out.insert("exchange_messages__is_messages".into(), J::Bool(true));
    put(&mut out, "inference_id", &l.inference_id, |v| to(v));
    messages_json(&mut out, "inference_messages", &l.inference_messages);
    put(&mut out, "local_tool_failures", &l.local_tool_failures, set_json);
    put(&mut out, "local_tool_results", &l.local_tool_results, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), J::Object(v.clone()))).collect())
    });
    put(&mut out, "provider_round", &l.provider_round, |v| J::from(*v));
    put(&mut out, "mechanics_action_ids", &l.mechanics_action_ids, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), J::from(v.as_str()))).collect())
    });
    for (name, slot) in [
        ("mechanics_parameters", &l.mechanics_parameters),
        ("mechanics_pre_entities", &l.mechanics_pre_entities),
        ("provider_tool_schemas", &l.provider_tool_schemas),
    ] {
        put(&mut out, name, slot, |v| {
            J::Object(v.iter().map(|(k, v)| (k.clone(), J::Object(v.clone()))).collect())
        });
    }
    put(&mut out, "mechanics_preparation_scopes", &l.mechanics_preparation_scopes, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
    });
    put(&mut out, "mechanics_tool_behaviors", &l.mechanics_tool_behaviors, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), J::from(v.as_str()))).collect())
    });
    put(&mut out, "mechanics_tool_names", &l.mechanics_tool_names, |v| {
        J::Object(v.iter().map(|(k, v)| (k.clone(), J::from(v.as_str()))).collect())
    });
    messages_json(&mut out, "messages", &l.messages);
    put(&mut out, "native_assistant_content", &l.native_assistant_content, |v| to(v));
    put(&mut out, "native_chat_metadata", &l.native_chat_metadata, |v| to(v));
    put(&mut out, "ooc_ack_required", &l.ooc_ack_required, |v| to(v));
    put(&mut out, "opening_footing", &l.opening_footing, |v| to(v));
    put(&mut out, "opening_request", &l.opening_request, |v| to(v));
    put(&mut out, "participant_ooc_only", &l.participant_ooc_only, |v| to(v));
    put(&mut out, "pending_narration_facts", &l.pending_narration_facts, |v| to(v));
    put(&mut out, "post_commit_tool_required", &l.post_commit_tool_required, |v| to(v));
    put(&mut out, "post_mechanics_recovery", &l.post_mechanics_recovery, |v| to(v));
    put(&mut out, "previous_player_action", &l.previous_player_action, |v| to(v));
    put(&mut out, "previous_player_facing_response", &l.previous_player_facing_response, |v| to(v));
    put(
        &mut out,
        "private_deliberation_correction_message",
        &l.private_deliberation_correction_message,
        |v| to(v),
    );
    put(&mut out, "required_tool_call_correction_message", &l.required_tool_call_correction_message, |v| {
        to(v)
    });
    put(&mut out, "required_transitions", &l.required_transitions, tools_json);
    messages_json(&mut out, "resumed_messages", &l.resumed_messages);
    put(&mut out, "round_finish_reason", &l.round_finish_reason, |v| to(v));
    put(&mut out, "saved_sequence_results", &l.saved_sequence_results, |v| to(v));
    put(&mut out, "sequence_narration_facts", &l.sequence_narration_facts, |v| to(v));
    put(&mut out, "tools", &l.tools, |v| to(v));
    json!({
        "obligations": flags(&[
            ("buffered_narration_needs_disposition", &o.buffered_narration_needs_disposition),
            ("campaign_file_narration_pending", &o.campaign_file_narration_pending),
            ("force_campaign_file_update", &o.force_campaign_file_update),
            ("pending_failed_tool_call", &o.pending_failed_tool_call),
            ("player_intent_pending", &o.player_intent_pending),
            ("player_intent_resolution_required", &o.player_intent_resolution_required),
            ("engine_transition_review_pending", &o.engine_transition_review_pending),
            ("provisional_tool_prose_pending", &o.provisional_tool_prose_pending),
        ]),
        "progress": flags(&[
            ("campaign_file_disposition_in_exchange", &p.campaign_file_disposition_in_exchange),
            ("any_commit_in_exchange", &p.any_commit_in_exchange),
            ("campaign_file_commit_in_exchange", &p.campaign_file_commit_in_exchange),
            ("state_changing_call_submitted", &p.state_changing_call_submitted),
            ("round_failed", &p.round_failed),
            ("sequence_execution_stopped", &p.sequence_execution_stopped),
        ]),
        "decisions": flags(&[
            ("gm_boundary_decision", &k.gm_boundary_decision),
            ("player_boundary_narration", &k.player_boundary_narration),
        ]),
        "locals": out,
    })
}

/// Plain values written as JSON.
mod erased {
    use serde_json::Value as J;
    use sylvia_agent::provider_session::tagged::Tagged;
    use sylvia_base::JsonMap;

    pub trait ToJson {
        fn to_json(&self) -> J;
    }
    impl ToJson for bool {
        fn to_json(&self) -> J {
            J::Bool(*self)
        }
    }
    impl ToJson for String {
        fn to_json(&self) -> J {
            J::from(self.as_str())
        }
    }
    impl ToJson for JsonMap {
        fn to_json(&self) -> J {
            J::Object(self.clone())
        }
    }
    impl ToJson for J {
        fn to_json(&self) -> J {
            self.clone()
        }
    }
    impl ToJson for i64 {
        fn to_json(&self) -> J {
            J::from(*self)
        }
    }
    impl<T: ToJson> ToJson for Option<T> {
        fn to_json(&self) -> J {
            self.as_ref().map_or(J::Null, ToJson::to_json)
        }
    }
    impl<T: ToJson> ToJson for Vec<T> {
        fn to_json(&self) -> J {
            J::Array(self.iter().map(ToJson::to_json).collect())
        }
    }
    impl ToJson for Tagged {
        fn to_json(&self) -> J {
            J::Object(self.message.clone())
        }
    }
}

/// Python's turn locals after the phase: as before, with the changes applied.
pub fn expected_after(before: &J, changed: &J) -> J {
    let mut expected = before.clone();
    for (group, values) in changed.as_object().unwrap() {
        for (key, value) in values.as_object().unwrap() {
            expected[group][key] = value.clone();
        }
    }
    expected
}

/// Differences row 70 (#822): at a player boundary with the declared action still pending,
/// Rust also offers the Campaign File update, so the GM can stop for the player when the Ruleset
/// refuses the action or its next step is the player's; Python offered only the resolvers. Such
/// a round's locals are compared without that tool (its alias, its provider tool and schema),
/// when the round completed and so offered its tools.
pub fn without_pending_intent_campaign_file(dumped: &mut J) {
    if dumped["obligations"]["player_intent_resolution_required"] != true {
        return;
    }
    let aliases: Vec<String> = dumped["locals"]["aliases"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, tool)| tool["capability"] == "narrative_state.update_campaign_file")
        .map(|(alias, _)| alias.clone())
        .collect();
    fn strip(value: &mut J, aliases: &[String]) {
        match value {
            J::Object(map) => {
                map.retain(|key, _| !aliases.contains(key));
                map.values_mut().for_each(|item| strip(item, aliases));
            }
            J::Array(items) => {
                items.retain(|item| {
                    let name = item
                        .as_str()
                        .or_else(|| item["function"]["name"].as_str())
                        .or_else(|| item["name"].as_str());
                    !name.is_some_and(|name| aliases.iter().any(|alias| alias == name))
                });
                items.iter_mut().for_each(|item| strip(item, aliases));
            }
            _ => {}
        }
    }
    for (key, value) in dumped["locals"].as_object_mut().into_iter().flatten() {
        // The exchange may hold earlier Campaign File calls, and the catalog lists every tool.
        if !matches!(
            key.as_str(),
            "messages" | "exchange_messages" | "inference_messages" | "current_catalog"
        ) {
            strip(value, &aliases);
        }
    }
}

/// The Rust locals (written back) against Python's, key by key.
pub fn compare(name: &str, ours: &J, theirs: &J) {
    for group in ["obligations", "progress", "decisions", "locals"] {
        let (a, b) = (ours[group].as_object().unwrap(), theirs[group].as_object().unwrap());
        for (key, value) in b {
            if group == "locals" && PYTHON_COUNTERS.contains(&key.as_str()) {
                continue;
            }
            if group == "locals" && key.ends_with("__tags") {
                if let Some((ours, theirs)) = a.get(key).and_then(|ours| without_ledger_tags(ours, value)) {
                    assert_eq!(text(&ours), text(&theirs), "{name}: {group}.{key} differs (D43)");
                    continue;
                }
            }
            if group == "locals" && READ_ONLY.contains(&key.as_str()) {
                if let (Some(theirs), Some(ours)) = (identity(key, value), a.get(key)) {
                    assert_eq!(identity(key, ours), Some(theirs), "{name}: {group}.{key} differs");
                }
                continue;
            }
            match a.get(key) {
                Some(ours) if text(ours) == text(value) => {}
                Some(ours) if text(&super::departed(ours)) == text(&super::departed(value)) => {}
                Some(ours) => panic!(
                    "{name}: {group}.{key} differs\n  expected {}\n  got      {}",
                    &text(value)[..text(value).len().min(2000)],
                    &text(ours)[..text(ours).len().min(2000)]
                ),
                None => panic!("{name}: {group}.{key} is unassigned in Rust"),
            }
        }
    }
}
