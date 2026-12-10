//! `agent/_stateless_mcp.py`: the package-bound tool a model provider may be shown.
//!
//! [`ModelMechanicsTool`], the action-sequence queue's tools ([`action_sequence_model_tools`])
//! a rejected call's correction contract ([`safe_error`]), the queue tools' dispatch
//! ([`call_action_sequence_tool`]) and the tool listing ([`listing`]) so far. The mechanics
//! calls and the Campaign File commit come with T3m; the projection a provider is shown is
//! [`crate::provider_session::tools`].

pub mod campaign_file;
pub mod execute;
pub mod listing;

use crate::owner_port::TurnOwner;
pub use crate::owner_port::{is_authority_error, AuthorityFailure, AuthorityRefusal};
use regex::Regex;
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use sylvia_app::action_sequences::{ComposeRequest, ExecuteRequest};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, JsonMap};
pub use sylvia_domain::authority::ModelToolBehavior;
use sylvia_domain::authority::WriterRole;
use sylvia_domain::error::MechanicsDetails;
use sylvia_domain::player_actions::player_control_origin;
use sylvia_domain::schema_admission::validate_parameters;

/// `ModelMechanicsTool`: a package-bound tool projection safe to advertise to a model provider.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelMechanicsTool {
    pub package_id: String,
    pub package_version: String,
    pub package_sha256: String,
    pub name: String,
    pub capability: String,
    pub input_schema: JsonMap,
    /// `parameter_derivations`, `None` by default.
    pub parameter_derivations: Option<JsonMap>,
    /// `description`, `""` by default.
    pub description: String,
    /// `category`, `"mechanic"` by default.
    pub category: String,
    /// `model_behavior`, [`ModelToolBehavior::Optional`] by default.
    pub model_behavior: ModelToolBehavior,
}

impl ModelMechanicsTool {
    /// The tool with the dataclass's defaults for every optional field.
    pub fn new(
        package_id: impl Into<String>,
        package_version: impl Into<String>,
        package_sha256: impl Into<String>,
        name: impl Into<String>,
        capability: impl Into<String>,
        input_schema: JsonMap,
    ) -> Self {
        Self {
            package_id: package_id.into(),
            package_version: package_version.into(),
            package_sha256: package_sha256.into(),
            name: name.into(),
            capability: capability.into(),
            input_schema,
            parameter_derivations: None,
            description: String::new(),
            category: "mechanic".into(),
            model_behavior: ModelToolBehavior::Optional,
        }
    }
}

/// `ACTION_SEQUENCE_TOOL_NAMES`.
pub const ACTION_SEQUENCE_TOOL_NAMES: [&str; 4] = [
    "read_action_sequence_controls",
    "read_action_sequence",
    "compose_action_sequence",
    "execute_action_sequence",
];

impl ModelMechanicsTool {
    /// A tool from its exported fields (`dataclasses.asdict`, `model_behavior` as its value).
    fn from_export(value: &serde_json::Value) -> Self {
        let text = |key: &str| value[key].as_str().expect("an exported text").to_owned();
        let mut tool = Self::new(
            text("package_id"),
            text("package_version"),
            text("package_sha256"),
            text("name"),
            text("capability"),
            value["input_schema"].as_object().cloned().expect("an exported schema"),
        );
        tool.parameter_derivations = value["parameter_derivations"].as_object().cloned();
        tool.description = text("description");
        tool.category = text("category");
        tool.model_behavior =
            ModelToolBehavior::parse(&text("model_behavior")).expect("an exported behavior");
        tool
    }
}

/// `action_sequence_model_tools(owner)`: the application queue's four tools. Python advertises
/// them only when the owner has its queue services, which every real `AuthorityOwner` has, so
/// they are always offered here. Their model-read descriptions and schemas are exported from
/// the Python function to `action_sequence_tools.json` by `generate_action_sequence_tools.py`.
pub fn action_sequence_model_tools() -> Vec<ModelMechanicsTool> {
    static TOOLS: std::sync::OnceLock<Vec<ModelMechanicsTool>> = std::sync::OnceLock::new();
    TOOLS
        .get_or_init(|| {
            let exported: serde_json::Value =
                sylvia_base::json::loads(include_str!("action_sequence_tools.json"))
                    .expect("an exported JSON list");
            exported
                .as_array()
                .expect("an exported JSON list")
                .iter()
                .map(ModelMechanicsTool::from_export)
                .collect()
        })
        .clone()
}

fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("provider_turn/tool_batch_texts.json"))
            .expect("exported texts are JSON")
    })
}

/// `_safe_error(error).structured_content`: the bounded correction contract a rejected tool
/// call returns, without forwarding arbitrary exception text. The call result's text is
/// [`tool_result_text`] of it, and it is an error result.
pub fn safe_error(error: AuthorityRefusal<'_>) -> JsonMap {
    static NAMED: OnceLock<[Regex; 2]> = OnceLock::new();
    let code = if error.code == "command_rejected" { "mechanics_validation_failed" } else { error.code };
    let details = error.mechanics.filter(|_| error.is_mechanics());
    let empty = MechanicsDetails::default();
    let field_paths: BTreeSet<String> = if error.is_mechanics() {
        details.unwrap_or(&empty).field_paths.iter().cloned().collect()
    } else {
        let named = NAMED.get_or_init(|| {
            [
                Regex::new(r"parameter '([A-Za-z][A-Za-z0-9_.-]{0,79})'").expect("static pattern"),
                Regex::new(r"field '([A-Za-z][A-Za-z0-9_.-]{0,79})'").expect("static pattern"),
            ]
        });
        named
            .iter()
            .flat_map(|pattern| pattern.captures_iter(error.message).map(|found| found[1].to_owned()))
            .collect()
    };
    let mut validation = JsonMap::new();
    validation.insert("field_paths".into(), json!(field_paths));
    if code == "campaign_knowledge_limit_invalid" {
        validation = JsonMap::new();
        validation.insert("field_paths".into(), json!(["limit"]));
        validation.insert("minimum".into(), json!(1));
        validation.insert("maximum".into(), json!(8));
        validation.insert("expected_type".into(), json!("integer"));
    } else if code == "campaign_reference_too_large" {
        validation = JsonMap::new();
        validation.insert("field_paths".into(), json!(["path"]));
    }
    if let Some(details) = details.filter(|details| !details.validation_issues.is_empty()) {
        validation.insert(
            "issues".into(),
            Json::Array(
                details.validation_issues.iter().map(|issue| Json::Object(issue.as_payload())).collect(),
            ),
        );
    }
    let reason = if error.error_type == "RulesetPreconditionRejected" {
        error.message.to_owned()
    } else {
        texts()["safe_error_reasons"][code]
            .as_str()
            .unwrap_or("Mechanics authority rejected the operation.")
            .to_owned()
    };
    let mut payload = JsonMap::new();
    payload.insert("status".into(), json!("rejected"));
    payload.insert("code".into(), Json::String(code.to_owned()));
    payload.insert("reason".into(), Json::String(reason));
    if let Some(details) = details.filter(|details| details.refusal_reasons.len() > 1) {
        payload.insert("reasons".into(), json!(details.refusal_reasons));
    }
    payload.insert("validation".into(), Json::Object(validation));
    payload.insert("state_changed".into(), Json::Bool(details.is_some_and(|details| details.state_changed)));
    // The facts Sylvia measured for the call (#291), when it measured any.
    if let Some(details) = details.filter(|details| !details.derived_facts.is_empty()) {
        payload.insert("derived_facts".into(), Json::Array(details.derived_facts.clone()));
    }
    payload
}

/// A tool result's text: `json.dumps(payload, sort_keys=True, separators=(",", ":"))`.
pub fn tool_result_text(payload: &JsonMap) -> String {
    json::dumps(&Json::Object(payload.clone()), Dump::WIRE.sorted(true))
}

/// `_sequence_selection_contract(surface, action)`: the raw inputs a panel action needs,
/// described without granting control or legality.
pub fn sequence_selection_contract(surface: &JsonMap, action: &JsonMap) -> JsonMap {
    let mut contract = JsonMap::new();
    let Some(Json::Object(bindings)) = action.get("bindings") else {
        contract.insert("required_keys".into(), json!([]));
        contract.insert("context".into(), json!({}));
        return contract;
    };
    let mut keys: BTreeSet<String> = bindings.values().filter_map(Json::as_str).map(str::to_owned).collect();
    let mut context = JsonMap::new();
    let renderer = surface.get("renderer").and_then(Json::as_str);
    let data = surface.get("data").and_then(Json::as_object);
    if matches!(renderer, Some("tactical_grid" | "coordinate_map")) {
        keys.remove("path"); // The authoritative owner derives paths from raw intent.
        keys.insert("map_revision".into());
        if let Some(revision) = data.and_then(|data| data.get("map_revision")) {
            context.insert("map_revision".into(), revision.clone());
        }
    } else if renderer == Some("network_graph") {
        keys.insert("graph_revision".into());
        if let Some(revision) = data.and_then(|data| data.get("graph_revision")) {
            context.insert("graph_revision".into(), revision.clone());
        }
    }
    contract.insert("required_keys".into(), json!(keys));
    contract.insert("context".into(), Json::Object(context));
    contract
}

/// A panel as the controls read gives it: what a selection can name, not the panel's whole
/// projection. Its scalar values (a map revision, an actor reference field) are kept; each
/// collection of identified items (a list of objects with an `id`, or a mapping from id to object)
/// becomes its items' `id`, with their `label`, `actor_ref` and `position` where they have one;
/// everything else is named in `omitted` (sorted, as are a mapping's items by id) and is read from
/// campaign state. The full projections
/// (every creature's record, the inventory's catalogue) overran a provider's tool-result limit.
pub fn selectable_surface(surface: &Json) -> Json {
    let data = surface.get("data").and_then(Json::as_object);
    let (mut values, mut choices, mut omitted) = (Vec::new(), Vec::new(), Vec::new());
    let item = |id: &Json, record: &Json| {
        let label = record
            .pointer("/display/label")
            .or_else(|| record.get("label"))
            .or_else(|| record.get("name"))
            .or_else(|| record.pointer("/data/name"))
            .filter(|label| label.is_string());
        let mut entry = vec![("id".to_owned(), id.clone())];
        entry.extend(label.map(|label| ("label".to_owned(), label.clone())));
        for key in ["actor_ref", "position"] {
            entry.extend(
                record.get(key).filter(|value| !value.is_null()).map(|value| (key.to_owned(), value.clone())),
            );
        }
        Json::from_iter(entry)
    };
    for (key, value) in data.into_iter().flatten() {
        // An empty list says there are none (no zones on the map), so it is kept.
        let identified = |items: &[Json]| items.iter().all(|i| i.get("id").is_some());
        let listed: Option<Vec<Json>> = value
            .as_array()
            .filter(|items| identified(items))
            .map(|items| items.iter().map(|record| item(&record["id"], record)).collect())
            .or_else(|| {
                value
                    .as_object()
                    .filter(|records| !records.is_empty() && records.values().all(Json::is_object))
                    .map(|records| {
                        // A mapping's order is not data: its items are listed by id.
                        let mut ids: Vec<&String> = records.keys().collect();
                        ids.sort();
                        ids.into_iter().map(|id| item(&Json::from(id.as_str()), &records[id])).collect()
                    })
            });
        match (listed, value) {
            (Some(items), _) => choices.push((key.clone(), Json::Array(items))),
            (None, Json::String(_) | Json::Number(_) | Json::Bool(_) | Json::Null) => {
                values.push((key.clone(), value.clone()))
            }
            (None, _) => omitted.push(Json::from(key.as_str())),
        }
    }
    omitted.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    json!({
        "id": surface.get("id"),
        "title": surface.get("title"),
        "renderer": surface.get("renderer"),
        "values": Json::from_iter(values),
        "choices": Json::from_iter(choices),
        "omitted": omitted,
    })
}

fn key_error(key: &str) -> CodedError {
    CodedError::new("internal_error", sylvia_base::text::repr(key)).with_error_type("KeyError")
}

/// `call_action_sequence_tool(owner, campaign_id=..., session_id=..., name=..., parameters=...)`:
/// dispatch queue metadata to the owning GM's shared application service, never raw mechanics.
pub async fn call_action_sequence_tool(
    owner: &dyn TurnOwner,
    campaign_id: &str,
    session_id: &str,
    name: &str,
    parameters: &JsonMap,
) -> Result<JsonMap, AuthorityFailure> {
    let tools = action_sequence_model_tools();
    let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
        return Err(CodedError::new(
            "action_sequence_unavailable",
            "Action sequence operation is unavailable",
        )
        .with_error_type("CommandRejected")
        .into());
    };
    validate_parameters(parameters, &tool.input_schema)?;
    let context = owner.session_context(session_id).await?;
    if context.session.campaign_id() != Some(campaign_id) || context.session.role() != WriterRole::Dm {
        return Err(CodedError::rejected("Action sequence belongs to another GM campaign")
            .with_error_type("CommandRejected")
            .into());
    }
    let result = match name {
        "read_action_sequence_controls" => {
            let panels = owner.campaign_panels(campaign_id).await?;
            // The reply's dict literal reads the revision before it builds the controls.
            let revision = panels.get("revision").cloned().ok_or_else(|| key_error("revision"))?;
            let surfaces: Vec<Json> =
                panels.get("surfaces").and_then(Json::as_array).cloned().unwrap_or_default();
            let mut controls = Vec::new();
            for surface in &surfaces {
                let surface_map = surface.as_object().cloned().unwrap_or_default();
                let actions =
                    surface_map.get("actions").and_then(Json::as_array).cloned().unwrap_or_default();
                for action in actions {
                    let action_map = action.as_object().cloned().unwrap_or_default();
                    let surface_id = surface_map.get("id").cloned().ok_or_else(|| key_error("id"))?;
                    let action_id = action_map.get("id").cloned().ok_or_else(|| key_error("id"))?;
                    controls.push(json!({
                        "source": {"kind": "panel", "surface_id": surface_id, "action_id": action_id},
                        "declaration": action,
                        "selection_contract": sequence_selection_contract(&surface_map, &action_map),
                    }));
                }
            }
            let mut payload = JsonMap::new();
            payload.insert("kind".into(), json!("action_sequence_controls"));
            payload.insert("campaign_id".into(), json!(campaign_id));
            payload.insert("revision".into(), revision);
            payload
                .insert("player_control".into(), panels.get("player_control").cloned().unwrap_or(Json::Null));
            payload.insert(
                "direct_actions_available".into(),
                panels.get("direct_actions_available").cloned().unwrap_or(Json::Bool(false)),
            );
            payload.insert("controls".into(), Json::Array(controls));
            payload.insert("surfaces".into(), Json::Array(surfaces.iter().map(selectable_surface).collect()));
            return Ok(payload);
        }
        "read_action_sequence" => owner
            .action_sequence(session_id, parameters.get("sequence_id"))
            .await?
            .map_or(Json::Null, Json::Object),
        "compose_action_sequence" => {
            let field = |key: &str| parameters.get(key).cloned().ok_or_else(|| key_error(key));
            let expected_revision = field("expected_revision")?;
            for step in field("steps")?.as_array().cloned().unwrap_or_default() {
                let source = step.get("source").cloned().ok_or_else(|| key_error("source"))?;
                let selection = step.get("selection").cloned().ok_or_else(|| key_error("selection"))?;
                player_control_origin(
                    &source,
                    expected_revision.as_i64().unwrap_or_default(),
                    &selection,
                    Some(session_id),
                )?;
            }
            let request = ComposeRequest {
                campaign_id: campaign_id.to_owned(),
                session_id: session_id.to_owned(),
                sequence_id: schema_string(field("sequence_id")?)?,
                expected_revision,
                steps: field("steps")?,
                expected_version: parameters.get("expected_version").cloned().unwrap_or(json!(0)),
            };
            Json::Object(owner.compose_action_sequence_from_agent(&request).await?)
        }
        _ => {
            let field = |key: &str| parameters.get(key).cloned().ok_or_else(|| key_error(key));
            let request = ExecuteRequest {
                campaign_id: campaign_id.to_owned(),
                session_id: session_id.to_owned(),
                sequence_id: schema_string(field("sequence_id")?)?,
                expected_version: field("expected_version")?,
                confirmation: parameters.get("confirmation").cloned().map(schema_string).transpose()?,
            };
            Json::Object(owner.execute_action_sequence_from_agent(&request).await?)
        }
    };
    let mut payload = JsonMap::new();
    payload.insert("kind".into(), json!("action_sequence_result"));
    payload.insert("operation".into(), json!(name));
    payload.insert("result".into(), result);
    Ok(payload)
}

/// A parameter the tool's input schema has already admitted as a string. Python passes it on as
/// it is; the schema check above makes any other type unreachable here.
fn schema_string(value: Json) -> Result<String, AuthorityFailure> {
    match value {
        Json::String(text) => Ok(text),
        _ => Err(CodedError::new("internal_error", "").with_error_type("AssertionError").into()),
    }
}

#[cfg(test)]
mod derived_fact_tests {
    use super::safe_error;
    use crate::owner_port::AuthorityRefusal;
    use serde_json::json;
    use sylvia_domain::error::MechanicsDetails;

    /// #291: a mechanics refusal's MCP payload carries what Sylvia measured, and only when it
    /// measured.
    #[test]
    fn a_refusal_payload_carries_its_measured_facts() {
        let fact = json!({"input": "attack_distance", "value": 30, "given": 5, "source": "map"});
        let details = MechanicsDetails { derived_facts: vec![fact.clone()], ..Default::default() };
        let refusal = |mechanics| AuthorityRefusal {
            error_type: "RulesetPreconditionRejected",
            code: "ruleset_precondition_failed",
            message: "Out of reach.",
            mechanics,
        };
        assert_eq!(safe_error(refusal(Some(&details)))["derived_facts"], json!([fact]));
        assert!(safe_error(refusal(Some(&MechanicsDetails::default()))).get("derived_facts").is_none());
    }
}

#[cfg(test)]
mod selectable_surface_tests {
    use super::selectable_surface;
    use serde_json::json;

    /// The controls read gives a panel's scalars and its identified items, not its projection.
    #[test]
    fn a_surface_is_its_selectable_items() {
        let map = json!({
            "id": "srd-coordinate-map", "title": "Combat map", "renderer": "coordinate_map",
            "actions": [{"id": "cast-spell"}],
            "data": {
                "map_revision": 3, "actor_reference": "participant_ref",
                "entities": [
                    {"id": "body-oren", "actor_ref": "oren", "position": [0, 0, 0],
                     "display": {"label": "Oren"}, "footprint": {"kind": "circle", "radius": 2.5}},
                    {"id": "body-wolf", "actor_ref": null, "display": {"label": "Wolf"}}
                ],
                "zones": [],
                "terrain": [{"cell": [0, 0], "cost": 2}],
                "map": {"id": "field", "bounds": {}}
            }
        });
        assert_eq!(
            selectable_surface(&map),
            json!({
                "id": "srd-coordinate-map", "title": "Combat map", "renderer": "coordinate_map",
                "values": {"map_revision": 3, "actor_reference": "participant_ref"},
                "choices": {
                    "entities": [
                        {"id": "body-oren", "label": "Oren", "actor_ref": "oren", "position": [0, 0, 0]},
                        {"id": "body-wolf", "label": "Wolf"}
                    ],
                    "zones": []
                },
                "omitted": ["map", "terrain"]
            })
        );
        let party = json!({
            "id": "dnd-party", "title": "Party", "renderer": "party",
            "data": {
                "entities": {"oren": {"name": "Oren Reed", "hp": 15, "inventory": ["mace"]}},
                "participants": [{"id": "oren", "kind": "character", "data": {"name": "Oren Reed"}}],
                "spell_categories": {"sacred_flame": "evocation"}
            }
        });
        assert_eq!(
            selectable_surface(&party)["choices"],
            json!({
                "entities": [{"id": "oren", "label": "Oren Reed"}],
                "participants": [{"id": "oren", "label": "Oren Reed"}]
            })
        );
        assert_eq!(selectable_surface(&party)["omitted"], json!(["spell_categories"]));
    }
}
