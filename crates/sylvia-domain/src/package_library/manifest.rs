//! `manifest_from_record` and the declarations a package manifest carries.

use super::record::{array, exact_keys, object, safe_small_label, sorted_unique};
use super::{
    canonical_json_bytes, content_root_for_record, participant_schema_sha256, validate_portable_path_value,
    ExactPackageDependency, PackageFile,
};
use crate::authority::{owned_payload, str_enum, validate_authority_identity_value, PackageRole};
use crate::content::validate_content_shape;
use crate::error::{DomainError, DomainResult};
use crate::inventory::inventory_holding_schema;
use crate::json_read::{has_exact_keys, has_items};
use crate::model_capability::validate_capability_tier_id;
use crate::starting_state::{
    parse_plan_levels, parse_state_schemas, PlanLevelPaths, StateSchema, PRIVATE_STATE_FEATURE,
    REQUIRED_STARTING_STATE_FEATURE, STARTING_STATE_FEATURE,
};
use serde_json::json;
use std::collections::BTreeMap;
use sylvia_base::text::{casefold, repr};
use sylvia_base::{Json, JsonMap};

pub const PACKAGE_HOST_CONTRACT: i64 = 1;
pub const PACKAGE_RUNTIME_FORMAT: i64 = 1;
pub const ENGINE_FEATURE_SPATIAL_MUTATION: &str = "spatial_mutation.v1";
pub const ENGINE_FEATURE_SPATIAL_PATH_MOVING_ENTITY: &str = "spatial_path_moving_entity.v1";
pub const ENGINE_FEATURE_SPATIAL_CLEARANCE: &str = "spatial_clearance.v1";
/// A `path` query that leads away from a point.
pub const ENGINE_FEATURE_SPATIAL_PATH_AWAY: &str = "spatial_path_away.v1";
/// The `dry_run` step.
pub const ENGINE_FEATURE_DRY_RUN: &str = "dry_run.v1";
pub const ENGINE_FEATURE_SHOT_EFFECTS: &str = "shot_effects.v1";
pub const ENGINE_FEATURE_EFFECTS: &str = "effects.v1";
pub const ENGINE_FEATURE_CHARACTER_FEATURES: &str = "character_features.v1";
/// A character validation that lists, under `replaces`, the values the rules work out themselves.
pub const ENGINE_FEATURE_CHARACTER_REPLACES: &str = "character_replaces.v1";
pub const ENGINE_FEATURE_PANEL_WORKSPACES: &str = "panel_workspaces.v1";
pub const ENGINE_FEATURE_TACTICAL_GRID: &str = "tactical_grid.v1";
/// The runtime's `character_building` section. A Sylvia without it plays such a package with the
/// section unread, so a package that has the section requires the feature.
pub const ENGINE_FEATURE_CHARACTER_BUILDING: &str = "character_building.v1";
/// A loop `along_route`, and what the route queries take and give for pricing a move.
pub const ENGINE_FEATURE_SPATIAL_ROUTE_PRICING: &str = "spatial_route_pricing.v1";

pub const SUPPORTED_ENGINE_FEATURES: &[&str] = &[
    "spatial_circle_overlap.v1",
    "spatial_circle_route.v1",
    ENGINE_FEATURE_SPATIAL_ROUTE_PRICING,
    "player_action_preflight.v1",
    "player_action_preflight_path.v1",
    PRIVATE_STATE_FEATURE,
    "collection_mechanics.v1",
    "public_results.v1",
    "isolated_participants.v1",
    ENGINE_FEATURE_SPATIAL_MUTATION,
    ENGINE_FEATURE_SPATIAL_PATH_MOVING_ENTITY,
    ENGINE_FEATURE_SPATIAL_CLEARANCE,
    ENGINE_FEATURE_SPATIAL_PATH_AWAY,
    ENGINE_FEATURE_DRY_RUN,
    ENGINE_FEATURE_SHOT_EFFECTS,
    ENGINE_FEATURE_EFFECTS,
    ENGINE_FEATURE_PANEL_WORKSPACES,
    ENGINE_FEATURE_TACTICAL_GRID,
    STARTING_STATE_FEATURE,
    REQUIRED_STARTING_STATE_FEATURE,
    "participant_mutation.v1",
    "runtime_require.v1",
    "runtime_choice_sequences.v1",
    "character_rule_results.v1",
    "campaign_starting_events.v1",
    "runtime_immutable_collections.v1",
    "entity_creation.v1",
    ENGINE_FEATURE_CHARACTER_BUILDING,
    ENGINE_FEATURE_CHARACTER_FEATURES,
    ENGINE_FEATURE_CHARACTER_REPLACES,
];

str_enum! {
    /// How a UI surface draws its source.
    Renderer {
        Party = "party",
        Encounter = "encounter",
        Inventory = "inventory",
        Objectives = "objectives",
        UnitList = "unit_list",
        KeyValue = "key_value",
        Text = "text",
        TacticalGrid = "tactical_grid",
        CoordinateMap = "coordinate_map",
        NetworkGraph = "network_graph",
        PieceTable = "piece_table",
    }
}

impl Renderer {
    /// The renderer a surface's `renderer` value names, or `None` when it names none this release
    /// knows.
    pub fn named(value: Option<&Json>) -> Option<Self> {
        value.and_then(Json::as_str).and_then(Self::parse)
    }

    /// A map of places: the tactical grid or the coordinate map.
    pub fn is_map(self) -> bool {
        matches!(self, Self::TacticalGrid | Self::CoordinateMap)
    }

    /// The dynamic selections the renderer's actions may bind, or `None` when it takes none.
    fn selections(self) -> Option<&'static [&'static str]> {
        Some(match self {
            Self::PieceTable => &["piece"],
            Self::Party | Self::UnitList => &["actor", "party"],
            Self::Inventory => &["actor", "declared_action"],
            Self::CoordinateMap => &[
                "actor",
                "target",
                "targets",
                "aim_point",
                "orientation",
                "declared_action",
                "spell",
                "slot",
            ],
            Self::TacticalGrid => TACTICAL_UI_DYNAMIC_SELECTIONS,
            Self::NetworkGraph => NETWORK_UI_DYNAMIC_SELECTIONS,
            Self::Encounter | Self::Objectives | Self::KeyValue | Self::Text => return None,
        })
    }
}

const UI_PLACEMENTS: &[&str] = &["docked", "floating", "window"];
/// The most actions one surface may declare.
const MAX_SURFACE_ACTIONS: usize = 32;
/// What a panel action's declared cost may say. The panels read it to explain, in the player's
/// words, why the action can't be taken now; the package tool's own checks still decide.
const ACTION_COST_KEYS: &[&str] = &["economy", "resource", "item", "when", "class"];
const ACTION_ECONOMIES: &[&str] = &["action", "bonus_action", "reaction", "movement", "none"];
const ACTION_WHEN: &[&str] = &["own_turn", "in_combat", "outside_combat", "any"];
/// What a rules action may declare about who has it and where its choices come from.
const CONTROL_DECLARATION_KEYS: &[&str] = &["granted_when", "replaces", "choices", "per_feature"];

fn validate_action_cost(cost: &Json) -> DomainResult<()> {
    let cost = object(cost, "UI surface action cost")?;
    let invalid = || self::value("UI surface action cost is invalid");
    if cost.is_empty() || cost.keys().any(|key| !ACTION_COST_KEYS.contains(&key.as_str())) {
        return Err(invalid());
    }
    if cost.get("economy").is_some_and(|economy| !text_in(economy, ACTION_ECONOMIES))
        || cost.get("when").is_some_and(|when| !text_in(when, ACTION_WHEN))
    {
        return Err(invalid());
    }
    for key in ["resource", "item", "class"] {
        if let Some(value) = cost.get(key) {
            validate_authority_identity_value(value, "UI surface action cost", false)?;
        }
    }
    Ok(())
}

/// The words a message action puts in the player's message box: one short plain line.
fn validate_action_say(say: &Json) -> DomainResult<()> {
    match say.as_str() {
        Some(text)
            if !text.trim().is_empty() && text.chars().count() <= 200 && !text.contains(['\n', '\r']) =>
        {
            Ok(())
        }
        _ => Err(self::value("UI surface action message is invalid")),
    }
}
pub const TACTICAL_UI_DYNAMIC_SELECTIONS: &[&str] = &[
    "actor",
    "zone",
    "device",
    "destination",
    "path",
    "target",
    "aim_point",
    "area",
    "orientation",
    "declared_action",
];
/// The coordinate map's cast choice: the spell a player picks from the selected actor's
/// `castable_spells`, and the slot that spell may use.
pub const CAST_CHOICE_SELECTIONS: &[&str] = &["spell", "slot"];
pub const NETWORK_UI_DYNAMIC_SELECTIONS: &[&str] =
    &["actor", "node", "link", "route_step", "remote_function", "declared_action"];
/// The union of the tactical and network selections: the tactical ones, then the network-only
/// ones.
pub const UI_DYNAMIC_SELECTIONS: &[&str] = &[
    "actor",
    "zone",
    "device",
    "destination",
    "path",
    "target",
    "aim_point",
    "area",
    "orientation",
    "declared_action",
    "node",
    "link",
    "route_step",
    "remote_function",
];

/// `value` as an integer, never a boolean or a float, at any JSON size.
fn python_int(value: &Json) -> Option<i128> {
    match value {
        Json::Number(number) if number.is_i64() => number.as_i64().map(i128::from),
        Json::Number(number) if number.is_u64() => number.as_u64().map(i128::from),
        _ => None,
    }
}

/// A `ValueError` from a fixed message.
fn value(message: &str) -> DomainError {
    DomainError::value(message)
}

fn text_in(value: &Json, options: &[&str]) -> bool {
    value.as_str().is_some_and(|text| options.contains(&text))
}

/// One state precondition of a package tool (`StatePredicate`).
#[derive(Debug, Clone, PartialEq)]
pub struct StatePredicate {
    pub namespace: String,
    pub key: String,
    pub equals: Json,
    pub negated: bool,
}

/// One package tool (`ToolDeclaration`).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDeclaration {
    pub name: String,
    pub capability: String,
    pub input_schema: JsonMap,
    pub state_predicates: Vec<StatePredicate>,
    pub turn_statuses: Vec<String>,
    pub writers: Vec<String>,
}

/// One prompt fragment or UI surface. Prompt fragments use only the identity and capability;
/// the other fields keep their defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceDeclaration {
    pub identity: String,
    pub capability: String,
    pub title: Option<String>,
    pub icon: Option<String>,
    pub renderer: Option<String>,
    pub source: Option<JsonMap>,
    pub group: Option<String>,
    pub order: i64,
    pub default_size: i64,
    pub minimum_size: i64,
    pub default_placement: String,
    pub allowed_placements: Vec<String>,
    pub actions: Vec<JsonMap>,
}

impl SurfaceDeclaration {
    /// The surface's renderer, when it names one this release knows.
    pub fn renderer_kind(&self) -> Option<Renderer> {
        self.renderer.as_deref().and_then(Renderer::parse)
    }

    /// A surface with only an identity and a capability, every other field at its default.
    pub fn plain(identity: String, capability: String) -> Self {
        Self {
            identity,
            capability,
            title: None,
            icon: None,
            renderer: None,
            source: None,
            group: None,
            order: 0,
            default_size: 180,
            minimum_size: 96,
            default_placement: "docked".into(),
            allowed_placements: vec!["docked".into()],
            actions: Vec::new(),
        }
    }
}

/// One participant artifact schema a package declares (`ParticipantArtifactDeclaration`).
#[derive(Debug, Clone, PartialEq)]
pub struct ParticipantArtifactDeclaration {
    pub kind: String,
    pub schema_id: String,
    pub schema_sha256: String,
    pub schema: JsonMap,
    pub entity_state_schema: Option<JsonMap>,
    pub initial_state_calculations: Vec<JsonMap>,
    pub initial_state_validation: Option<JsonMap>,
    /// The kind in the runtime's `state_kinds` that describes this participant's entity in full:
    /// every field its tools keep, where `entity_state_schema` is what creation and the player
    /// see. Outside the schema hash, so naming it moves no saved character's schema identity.
    pub entity_kind: Option<String>,
}

impl ParticipantArtifactDeclaration {
    /// Checks the fields in a fixed order and fails with the first error.
    pub fn new(
        kind: &Json,
        schema_id: &Json,
        schema_sha256: &Json,
        schema: JsonMap,
        entity_state_schema: Option<JsonMap>,
        initial_state_calculations: Vec<JsonMap>,
        initial_state_validation: Option<JsonMap>,
    ) -> DomainResult<Self> {
        let kind = validate_authority_identity_value(kind, "Participant artifact kind", false)?;
        let schema_id =
            validate_authority_identity_value(schema_id, "Participant artifact schema identity", false)?;
        let schema_sha256 =
            validate_authority_identity_value(schema_sha256, "Participant artifact schema SHA-256", true)?;
        if entity_state_schema.is_none()
            && (!initial_state_calculations.is_empty() || initial_state_validation.is_some())
        {
            return Err(value("Character calculations require a complete entity-state schema"));
        }
        Ok(Self {
            kind: kind.to_owned(),
            schema_id: schema_id.to_owned(),
            schema_sha256: schema_sha256.to_owned(),
            schema,
            entity_state_schema,
            initial_state_calculations,
            initial_state_validation,
            entity_kind: None,
        })
    }

    /// The declaration naming `entity_kind` as its entity's full kind.
    pub fn with_entity_kind(self, entity_kind: Option<String>) -> Self {
        Self { entity_kind, ..self }
    }
}

/// Whether `name` can name a state kind: lowercase letters, digits and underscores, starting with
/// a letter.
fn is_state_kind_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// One validated package record (`PackageManifest`).
#[derive(Debug, Clone, PartialEq)]
pub struct PackageManifest {
    pub package_id: String,
    pub version: String,
    pub role: PackageRole,
    pub content_sha256: String,
    /// `canonical_json_bytes(record)` as text.
    pub canonical_json: String,
    pub metadata: JsonMap,
    pub provenance: JsonMap,
    pub compatibility: JsonMap,
    pub minimum_model_capability_tier: String,
    pub dependencies: Vec<ExactPackageDependency>,
    pub capabilities: Vec<String>,
    pub tools: Vec<ToolDeclaration>,
    pub prompt_fragments: Vec<SurfaceDeclaration>,
    pub ui_surfaces: Vec<SurfaceDeclaration>,
    pub files: Vec<PackageFile>,
    pub format_version: i64,
    pub participant_artifacts: Vec<ParticipantArtifactDeclaration>,
    pub content_declarations_path: Option<String>,
    pub state_schemas: Vec<StateSchema>,
    /// Beside the schemas, not in one: naming the levels changes no contract a saved campaign has.
    pub plan_levels: Option<PlanLevelPaths>,
}

impl PackageManifest {
    /// The package's identity: id, version and content SHA-256.
    pub fn identity(&self) -> (&str, &str, &str) {
        (&self.package_id, &self.version, &self.content_sha256)
    }

    /// What the package calls each carried item, as its inventory panel declares it. A package may
    /// declare none.
    pub fn item_names(&self) -> BTreeMap<String, String> {
        self.ui_surfaces
            .iter()
            .filter(|surface| surface.renderer_kind() == Some(Renderer::Inventory))
            .filter_map(|surface| {
                surface.source.as_ref()?.get("fields")?.pointer("/item_names/value")?.as_object()
            })
            .flatten()
            .filter_map(|(item, name)| Some((item.clone(), name.as_str()?.to_owned())))
            .collect()
    }

    /// The level a Plan's starting `mechanics` begin at, and the highest its party can reach when that is
    /// above it, read where this Ruleset says they are.
    pub fn plan_levels(&self, mechanics: &Json) -> Option<(i64, Option<i64>)> {
        let declared = self.plan_levels.as_ref()?;
        let state = mechanics.as_array()?.iter().find(|row| {
            row["namespace"].as_str() == Some(&self.package_id) && row["key"].as_str() == Some(&declared.key)
        })?;
        let level =
            |path: &[String]| path.iter().try_fold(&state["value"], |value, part| value.get(part))?.as_i64();
        let starting = level(&declared.starting).filter(|level| *level > 0)?;
        let maximum = declared.maximum.as_deref().and_then(level).filter(|level| *level > starting);
        Some((starting, maximum))
    }
}

fn validate_mechanical_inventory(inventory: &JsonMap, package_id: &str) -> DomainResult<()> {
    if inventory.len() != 4
        || !["format", "state", "surface_id", "tools"].iter().all(|k| inventory.contains_key(*k))
    {
        return Err(value("Mechanical inventory must declare only its state, surface and tools"));
    }
    let target = object(&inventory["state"], "Inventory state")?;
    if target.len() != 2
        || !target.contains_key("namespace")
        || !target.contains_key("key")
        || target["namespace"] != package_id
    {
        return Err(value("Mechanical inventory must address the declaring package's state"));
    }
    validate_authority_identity_value(&target["key"], "Inventory state key", false)?;
    validate_authority_identity_value(&inventory["surface_id"], "Inventory surface", false)?;
    let names = array(&inventory["tools"], "Inventory tools")?;
    if !(1..=32).contains(&names.len()) {
        return Err(value("Mechanical inventory requires a bounded tool list"));
    }
    let mut identities = Vec::with_capacity(names.len());
    for name in names {
        identities.push(validate_authority_identity_value(name, "Inventory tool", false)?);
    }
    let mut unique = identities.clone();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() != identities.len() {
        return Err(value("Mechanical inventory tool names must be unique"));
    }
    Ok(())
}

/// How the character-update declaration's checks stopped.
enum Bookkeeping {
    Raise(DomainError),
    /// A missing member or a value of the wrong type: a malformed declaration.
    Caught,
}

impl From<DomainError> for Bookkeeping {
    fn from(error: DomainError) -> Self {
        Bookkeeping::Raise(error)
    }
}

fn validate_character_update_declaration(schema: &JsonMap, package_id: &str) -> DomainResult<()> {
    const MARKER: &str = "x-sylvia-gm-character-update";
    let annotation = schema.get("x-sylvia-gm-inventory");
    if let Some(Json::Object(inventory)) = annotation {
        if inventory.get("format").is_some_and(|format| format.as_str() == Some("mechanics")) {
            if schema.contains_key(MARKER) {
                return Err(value("Mechanical inventory cannot also declare character bookkeeping"));
            }
            return validate_mechanical_inventory(inventory, package_id);
        }
    }
    if !schema.contains_key(MARKER) {
        if schema.contains_key("x-sylvia-gm-inventory") {
            return Err(value("Inventory must use the shared character bookkeeping declaration"));
        }
        return Ok(());
    }
    match character_update_body(schema, package_id) {
        Ok(()) => Ok(()),
        Err(Bookkeeping::Raise(error)) => Err(error),
        Err(Bookkeeping::Caught) => Err(value("Character bookkeeping declaration is malformed")),
    }
}

/// A member of a bookkeeping schema object. A missing member, or a value that is not an object,
/// is a malformed declaration.
fn schema_member<'a>(value: &'a Json, key: &str) -> Result<&'a Json, Bookkeeping> {
    value.as_object().and_then(|map| map.get(key)).ok_or(Bookkeeping::Caught)
}

/// `value.get(key)` of a bookkeeping schema object, which must be an object.
fn schema_get<'a>(value: &'a Json, key: &str) -> Result<Option<&'a Json>, Bookkeeping> {
    value.as_object().map(|map| map.get(key)).ok_or(Bookkeeping::Caught)
}

/// A bookkeeping schema object's `type`, when it is text.
fn type_of(value: &Json) -> Result<Option<&str>, Bookkeeping> {
    Ok(schema_get(value, "type")?.and_then(Json::as_str))
}

/// Whether `value` is a list of exactly the texts `names`, in any order (repeats allowed).
fn names_list(value: &Json, names: &[&str]) -> bool {
    value.as_array().is_some_and(|items| {
        items.iter().all(|item| item.as_str().is_some_and(|name| names.contains(&name)))
            && names.iter().all(|name| items.iter().any(|item| item.as_str() == Some(*name)))
    })
}

/// The checks of a character-update declaration. Every value is read as the JSON type the
/// declaration must have; one of another type is a malformed declaration (`differences.md` VD3).
fn character_update_body(schema: &JsonMap, package_id: &str) -> Result<(), Bookkeeping> {
    let schema_json = Json::Object(schema.clone());
    let target = &schema["x-sylvia-gm-character-update"];
    if !has_exact_keys(target, &["namespace", "key"])
        || schema_member(target, "namespace")?.as_str() != Some(package_id)
    {
        return Err(value("Bookkeeping must address the declaring package's state").into());
    }
    validate_authority_identity_value(schema_member(target, "key")?, "Character state key", false)?;
    let properties = schema_member(&schema_json, "properties")?;
    let updates = schema_member(properties, "updates")?;
    let item = schema_member(updates, "items")?;
    let item_properties = schema_member(item, "properties")?;
    let fields = schema_member(item_properties, "fields")?;
    // These tests run left to right and stop at the first true one, so a later operand that
    // would fail is only reached when every earlier one is false.
    let malformed_shape = type_of(&schema_json)? != Some("object")
        || schema.get("additionalProperties") != Some(&Json::Bool(false))
        || !has_exact_keys(properties, &["updates"])
        || schema.get("required") != Some(&json!(["updates"]))
        || type_of(updates)? != Some("array")
        || type_of(item)? != Some("object")
        || !has_exact_keys(item_properties, &["participant_id", "fields"])
        || !names_list(schema_get(item, "required")?.unwrap_or(&json!([])), &["participant_id", "fields"])
        || schema_get(item, "additionalProperties")? != Some(&Json::Bool(false))
        || type_of(schema_member(item_properties, "participant_id")?)? != Some("string")
        || type_of(fields)? != Some("object")
        || !schema_get(fields, "properties")?.is_some_and(has_items)
        || schema_get(fields, "additionalProperties")? != Some(&Json::Bool(false));
    if malformed_shape {
        return Err(value("Character bookkeeping schema must declare bounded editable fields").into());
    }
    let Some(inventory) = schema.get("x-sylvia-gm-inventory").filter(|v| !v.is_null()) else { return Ok(()) };
    let Some(field_properties) = schema_member(fields, "properties")?.as_object() else {
        return Err(Bookkeeping::Caught);
    };
    let bad_inventory = match inventory {
        Json::Object(map) => {
            let keys_ok = has_exact_keys(inventory, &["field", "format"])
                || has_exact_keys(inventory, &["field", "format", "surface_id"]);
            let format = map.get("format").unwrap_or(&Json::Null);
            let field = map.get("field").unwrap_or(&Json::Null);
            !keys_ok
                || !text_in(format, &["string_list", "holdings"])
                || !field.as_str().is_some_and(|field| field_properties.contains_key(field))
        }
        _ => true,
    };
    if bad_inventory {
        return Err(value("Ruleset inventory must identify a declared editable inventory field").into());
    }
    let map = inventory.as_object().expect("checked above");
    if map.contains_key("surface_id") {
        validate_authority_identity_value(&map["surface_id"], "Inventory surface", false)?;
    }
    // Checked above: the field is text naming one of these properties.
    let inventory_field = &field_properties[map["field"].as_str().expect("checked above")];
    let no_items = json!({});
    let items = schema_get(inventory_field, "items")?.unwrap_or(&no_items);
    let expected_type = if map["format"].as_str() == Some("string_list") { "string" } else { "object" };
    if type_of(inventory_field)? != Some("array") || type_of(items)? != Some(expected_type) {
        return Err(value("Inventory projection format must match the editable field schema").into());
    }
    if map["format"].as_str() == Some("holdings")
        && schema_member(inventory_field, "items")? != inventory_holding_schema()
    {
        return Err(value("Structured inventory must use the shared inventory holding schema").into());
    }
    Ok(())
}

fn validate_inventory_targets(
    tools: &[ToolDeclaration],
    surfaces: &[SurfaceDeclaration],
) -> DomainResult<()> {
    let declarations: Vec<&ToolDeclaration> =
        tools.iter().filter(|tool| tool.input_schema.contains_key("x-sylvia-gm-inventory")).collect();
    if declarations.len() > 1 {
        return Err(value("Ruleset inventory declaration is ambiguous"));
    }
    let Some(declaration) = declarations.first() else { return Ok(()) };
    let inventory = object(&declaration.input_schema["x-sylvia-gm-inventory"], "Ruleset inventory")?;
    if !inventory.get("format").is_some_and(|format| format.as_str() == Some("mechanics")) {
        return Ok(());
    }
    let raw_names = inventory.get("tools").ok_or_else(|| DomainError::uncaught("KeyError", "'tools'"))?;
    let mut names = Vec::new();
    for name in array(raw_names, "Inventory tools")? {
        names.push(validate_authority_identity_value(name, "Inventory tool", false)?);
    }
    for name in &names {
        let tool = tools.iter().rev().find(|tool| tool.name == *name);
        match tool {
            Some(tool) if !tool.input_schema.contains_key("x-sylvia-gm-character-update") => {
                if !tool.writers.iter().any(|writer| writer == "dm") {
                    return Err(value("Mechanical inventory tools must allow the GM writer"));
                }
            }
            _ => return Err(value("Mechanical inventory must reference declared mechanical tools")),
        }
    }
    if !names.contains(&declaration.name.as_str()) {
        return Err(value("Mechanical inventory must include its declaring tool"));
    }
    let surface_id = inventory.get("surface_id").cloned().unwrap_or(Json::Null);
    if !surfaces.iter().any(|surface| surface.identity.as_str() == surface_id) {
        return Err(value("Mechanical inventory must reference a declared presentation surface"));
    }
    Ok(())
}

/// One bounded owner-projection query.
fn surface_source(value: &Json, depth: usize) -> DomainResult<JsonMap> {
    if depth > 3 {
        return Err(self::value("UI surface source nesting is too deep"));
    }
    let source = object(value, "UI surface source")?;
    let kind = source.get("kind").cloned().unwrap_or(Json::Null);
    let is = |name: &str| kind == name;
    if is("literal") {
        exact_keys(source, &["kind", "value"], "UI literal source")?;
        owned_payload(&source["value"])?;
    } else if is("state") {
        exact_keys(source, &["kind", "namespace", "key"], "UI state source")?;
        validate_authority_identity_value(&source["namespace"], "UI state namespace", false)?;
        validate_authority_identity_value(&source["key"], "UI state key", false)?;
    } else if is("participants") {
        exact_keys(source, &["kind", "kinds"], "UI participant source")?;
        let kinds = array(&source["kinds"], "UI participant kinds")?;
        if kinds.is_empty() || kinds.len() > 16 || kinds.iter().any(|item| !item.is_string()) {
            return Err(self::value("UI participant source kinds are invalid"));
        }
        for item in kinds {
            validate_authority_identity_value(item, "UI participant kind", false)?;
        }
        let mut unique: Vec<&str> = kinds.iter().filter_map(Json::as_str).collect();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() != kinds.len() {
            return Err(self::value("UI participant source kinds must be unique"));
        }
    } else if is("campaign_plan") {
        exact_keys(source, &["kind", "path"], "UI Campaign Plan source")?;
        let path = array(&source["path"], "UI Campaign Plan path")?;
        if path.is_empty() || path.len() > 16 || path.iter().any(|item| !item.is_string()) {
            return Err(self::value("UI Campaign Plan path is invalid"));
        }
        for item in path {
            validate_authority_identity_value(item, "UI Campaign Plan path component", false)?;
        }
    } else if is("keyed_values") {
        exact_keys(source, &["kind", "entries"], "UI keyed values source")?;
        let entries = array(&source["entries"], "UI keyed values entries")?;
        if entries.is_empty() || entries.len() > 16 {
            return Err(self::value("UI keyed values entry count is invalid"));
        }
        for entry in entries {
            let entry = object(entry, "UI keyed values entry")?;
            exact_keys(entry, &["key", "value"], "UI keyed values entry")?;
            surface_source(&entry["key"], depth + 1)?;
            surface_source(&entry["value"], depth + 1)?;
        }
    } else if is("object") {
        exact_keys(source, &["kind", "fields"], "UI object source")?;
        let fields = object(&source["fields"], "UI object source fields")?;
        if fields.is_empty() || fields.len() > 16 {
            return Err(self::value("UI object source field count is invalid"));
        }
        for (name, field_source) in fields {
            validate_authority_identity_value(&Json::from(name.as_str()), "UI object source field", false)?;
            surface_source(field_source, depth + 1)?;
        }
    } else {
        return Err(self::value("UI surface source kind is unsupported"));
    }
    Ok(source.clone())
}

/// The distinct values among `values`, compared as JSON.
fn distinct<'a>(values: &[&'a Json]) -> Vec<&'a Json> {
    let mut unique: Vec<&Json> = Vec::with_capacity(values.len());
    for value in values {
        if !unique.contains(value) {
            unique.push(value);
        }
    }
    unique
}

fn ui_surface(value: &Json, capabilities: &[String], tools: &[String]) -> DomainResult<SurfaceDeclaration> {
    let item = object(value, "UI surface")?;
    validate_content_shape("panel_declaration", value, Some("package.json:ui_surfaces"))?;
    exact_keys(
        item,
        &[
            "id",
            "capability",
            "title",
            "icon",
            "renderer",
            "source",
            "group",
            "order",
            "default_size",
            "minimum_size",
            "default_placement",
            "allowed_placements",
            "actions",
        ],
        "UI surface",
    )?;
    let identity = validate_authority_identity_value(&item["id"], "UI surface identity", false)?;
    let capability = validate_authority_identity_value(&item["capability"], "UI surface capability", false)?;
    if !capabilities.iter().any(|known| known == capability) {
        return Err(self::value("Package surface requires one declared capability"));
    }
    let title = safe_small_label(&item["title"], "UI surface title")?;
    let icon = safe_small_label(&item["icon"], "UI surface icon")?;
    let Some(renderer) = item["renderer"].as_str().and_then(Renderer::parse) else {
        return Err(self::value("UI surface renderer is unsupported"));
    };
    let group = match &item["group"] {
        Json::Null => None,
        other => Some(validate_authority_identity_value(other, "UI group", false)?.to_owned()),
    };
    let (Some(order), Some(default_size), Some(minimum_size)) =
        (python_int(&item["order"]), python_int(&item["default_size"]), python_int(&item["minimum_size"]))
    else {
        return Err(self::value("UI surface sizes and order must be integers"));
    };
    if !(0..=10_000).contains(&order)
        || !(96 <= minimum_size && minimum_size <= default_size && default_size <= 2_000)
    {
        return Err(self::value("UI surface sizes or order are outside supported bounds"));
    }
    // In bounds, so each fits an i64.
    let (order, default_size, minimum_size) = (order as i64, default_size as i64, minimum_size as i64);
    let default_placement = &item["default_placement"];
    let placements = array(&item["allowed_placements"], "UI allowed placements")?;
    let placement_refs: Vec<&Json> = placements.iter().collect();
    let invalid_placements = placements.is_empty()
        || distinct(&placement_refs).len() != placements.len()
        || {
            let mut any_bad = false;
            for placement in placements {
                if !text_in(placement, UI_PLACEMENTS) {
                    any_bad = true;
                    break;
                }
            }
            any_bad
        }
        || !placements.iter().any(|placement| placement == default_placement);
    if invalid_placements {
        return Err(self::value("UI surface placement declaration is invalid"));
    }
    let mut actions: Vec<JsonMap> = Vec::new();
    for action_value in array(&item["actions"], "UI surface actions")? {
        let action = object(action_value, "UI surface action")?;
        // A message action only offers the player words for the GM; it runs no package tool.
        if action.contains_key("say") && !action.contains_key("intent") {
            let mut fields = vec!["id", "label", "say"];
            if action.contains_key("cost") {
                fields.push("cost");
                validate_action_cost(&action["cost"])?;
            }
            if action.contains_key("granted_when") {
                fields.push("granted_when");
            }
            exact_keys(action, &fields, "UI surface action")?;
            validate_authority_identity_value(&action["id"], "UI surface action identity", false)?;
            safe_small_label(&action["label"], "UI surface action label")?;
            validate_action_say(&action["say"])?;
            actions.push(action.clone());
            continue;
        }
        let mut action_fields = vec!["id", "label", "intent", "params"];
        if action.contains_key("cost") {
            action_fields.push("cost");
            validate_action_cost(&action["cost"])?;
        }
        if action.contains_key("say") {
            action_fields.push("say");
            validate_action_say(&action["say"])?;
        }
        // Who has the control, and where its list choices come from. The panel declaration's
        // schema holds their shape; the ruleset check holds what they say.
        for key in CONTROL_DECLARATION_KEYS {
            if action.contains_key(*key) {
                action_fields.push(key);
            }
        }
        let binding_values: Option<Vec<&Json>> = match action.get("bindings") {
            Some(Json::Object(bindings)) => Some(bindings.values().collect()),
            _ => None,
        };
        let bound = |name: &str| {
            binding_values.as_ref().is_some_and(|values| values.iter().any(|v| v.as_str() == Some(name)))
        };
        if action.contains_key("bindings") {
            action_fields.push("bindings");
        }
        if action.contains_key("actor_reference") {
            action_fields.push("actor_reference");
            if renderer != Renderer::CoordinateMap || binding_values.is_none() || !bound("actor") {
                return Err(self::value("Actor references require a coordinate map actor binding"));
            }
        }
        if action.contains_key("target_reference") {
            action_fields.push("target_reference");
            let same_reference = action.get("target_reference").unwrap_or(&Json::Null)
                == action.get("actor_reference").unwrap_or(&Json::Null);
            if renderer != Renderer::CoordinateMap
                || binding_values.is_none()
                || !(bound("target") || bound("targets"))
                || !same_reference
            {
                return Err(self::value("Target references require the coordinate map actor reference"));
            }
        }
        if (bound("spell") || bound("slot")) && !(bound("spell") && bound("slot") && bound("actor")) {
            return Err(self::value("A cast choice binds its spell, its slot and the acting actor"));
        }
        if bound("targets") && (!bound("spell") || bound("target")) {
            return Err(self::value("A recipient list requires a cast choice without a single target"));
        }
        if action.contains_key("spatial_preview") {
            action_fields.push("spatial_preview");
            // `set(action.get('bindings', {}).values())`.
            let sources = match action.get("bindings") {
                None => Vec::new(),
                Some(Json::Object(bindings)) => distinct(&bindings.values().collect::<Vec<_>>()),
                Some(other) => {
                    return Err(DomainError::uncaught(
                        "TypeError",
                        format!("JSON {} is not an object", crate::json_read::json_type(other)),
                    ))
                }
            };
            let has = |name: &str| sources.iter().any(|source| source.as_str() == Some(name));
            if !renderer.is_map() || !has("actor") || !(has("target") || has("aim_point")) {
                return Err(self::value("Segment previews require declared spatial endpoints"));
            }
        }
        exact_keys(action, &action_fields, "UI surface action")?;
        validate_authority_identity_value(&action["id"], "UI surface action identity", false)?;
        safe_small_label(&action["label"], "UI surface action label")?;
        let intent = validate_authority_identity_value(&action["intent"], "UI surface action intent", false)?;
        if !tools.iter().any(|tool| tool == intent) {
            return Err(self::value("UI surface action references an undeclared package tool"));
        }
        let params = object(&action["params"], "UI surface action parameters")?;
        if action.contains_key("bindings") {
            let Some(selections) = renderer.selections() else {
                return Err(self::value("UI selection bindings require an interactive renderer"));
            };
            let bindings = object(&action["bindings"], "UI surface selection bindings")?;
            let values: Vec<&Json> = bindings.values().collect();
            let mut invalid = bindings.is_empty()
                || bindings.len() > 16
                || bindings.keys().any(|key| params.contains_key(key));
            if !invalid {
                for source in &values {
                    if !text_in(source, selections) {
                        invalid = true;
                        break;
                    }
                }
            }
            if !invalid && distinct(&values).len() != bindings.len() {
                // Only the acting character may fill several parameters (a tool that reads both the
                // character and its state): on a map that names its actor, and on a Character panel.
                let names_actor =
                    action.get("actor_reference").and_then(Json::as_str).is_some_and(|r| !r.is_empty());
                let actor_exception = (renderer == Renderer::UnitList
                    || (renderer == Renderer::CoordinateMap && names_actor))
                    && values.iter().all(|source| {
                        source.as_str() == Some("actor")
                            || values.iter().filter(|other| *other == source).count() == 1
                    });
                invalid = !actor_exception;
            }
            if invalid {
                return Err(self::value("UI surface selection binding is invalid"));
            }
            for parameter in bindings.keys() {
                validate_authority_identity_value(
                    &Json::from(parameter.as_str()),
                    "UI surface bound parameter",
                    false,
                )?;
            }
        }
        actions.push(action.clone());
    }
    if actions.len() > MAX_SURFACE_ACTIONS {
        return Err(self::value("UI surface declares too many actions"));
    }
    // A control stands in for another one of its own panel. The rest of what makes that work is the
    // ruleset check's.
    for (index, action) in actions.iter().enumerate() {
        let Some(older) = action.get("replaces") else { continue };
        let named =
            actions.iter().enumerate().any(|(at, other)| at != index && other.get("id") == Some(older));
        if !named {
            return Err(self::value(&format!(
                "UI surface action {} replaces {older}, which isn't another action on its panel",
                action["id"]
            )));
        }
    }
    let mut actor_references: Vec<Json> = Vec::new();
    for action in &actions {
        let binds_actor = match action.get("bindings") {
            Some(Json::Object(bindings)) => bindings.values().any(|v| v.as_str() == Some("actor")),
            _ => false,
        };
        if binds_actor {
            let reference = action.get("actor_reference").cloned().unwrap_or(Json::Null);
            if !actor_references.contains(&reference) {
                actor_references.push(reference);
            }
        }
    }
    if actor_references.len() > 1 {
        return Err(self::value("Coordinate map actions must share one actor reference"));
    }
    Ok(SurfaceDeclaration {
        identity: identity.to_owned(),
        capability: capability.to_owned(),
        title: Some(title.to_owned()),
        icon: Some(icon.to_owned()),
        renderer: Some(renderer.as_str().to_owned()),
        source: Some(surface_source(&item["source"], 0)?),
        group,
        order,
        default_size,
        minimum_size,
        default_placement: default_placement.as_str().unwrap_or_default().to_owned(),
        allowed_placements: placements.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
        actions,
    })
}

const BASE_KEYS: &[&str] = &[
    "id",
    "version",
    "role",
    "metadata",
    "provenance",
    "compatibility",
    "minimum_model_capability_tier",
    "dependencies",
    "capabilities",
    "tools",
    "prompt_fragments",
    "ui_surfaces",
    "files",
    "content_sha256",
];

pub fn manifest_from_record(
    record_value: &Json,
    format_version: Option<i64>,
) -> DomainResult<PackageManifest> {
    let record = object(record_value, "Package record")?;
    let format_version = format_version.unwrap_or(if record.contains_key("content_kind") {
        4
    } else if record.contains_key("content_declarations") {
        3
    } else if record.contains_key("participant_artifacts") {
        2
    } else {
        1
    });
    if !(1..=4).contains(&format_version) {
        return Err(value("Package record format is unsupported"));
    }
    let mut expected: Vec<&str> = BASE_KEYS.to_vec();
    if format_version >= 3 {
        expected.extend(["participant_artifacts", "content_declarations"]);
        if format_version == 4 {
            expected.push("content_kind");
            if record.contains_key("state_schemas") {
                expected.push("state_schemas");
            }
        }
    } else if format_version == 2 && record.contains_key("participant_artifacts") {
        expected.push("participant_artifacts");
    }
    exact_keys(record, &expected, "Package record")?;
    let package_id = validate_authority_identity_value(&record["id"], "Package identity", false)?.to_owned();
    let version = validate_authority_identity_value(&record["version"], "Package version", false)?.to_owned();
    let content_sha =
        validate_authority_identity_value(&record["content_sha256"], "Package content SHA-256", true)?;
    if content_root_for_record(record) != content_sha {
        return Err(value("Package content-root claim does not match its canonical record"));
    }
    let role_text = validate_authority_identity_value(&record["role"], "Package role", false)?;
    let role = PackageRole::parse(role_text)
        .ok_or_else(|| DomainError::value(format!("{} is not a valid PackageRole", repr(role_text))))?;
    if format_version == 4 {
        let content_kind = &record["content_kind"];
        let is_ruleset = content_kind.as_str() == Some("ruleset");
        if !text_in(content_kind, &["ruleset", "campaign_setting", "support"])
            || (role == PackageRole::Primary) != is_ruleset
        {
            return Err(value("Package content kind does not match its role"));
        }
    }
    let metadata = object(&record["metadata"], "Package metadata")?;
    exact_keys(metadata, &["label"], "Package metadata")?;
    safe_small_label(&metadata["label"], "Package label")?;
    let provenance = object(&record["provenance"], "Package provenance")?;
    exact_keys(provenance, &["publisher", "source_sha256"], "Package provenance")?;
    safe_small_label(&provenance["publisher"], "Package publisher")?;
    validate_authority_identity_value(&provenance["source_sha256"], "Package source SHA-256", true)?;
    let compatibility = object(&record["compatibility"], "Package compatibility")?;
    exact_keys(compatibility, &["host_contract", "runtime_format", "requires"], "Package compatibility")?;
    if compatibility["host_contract"] != PACKAGE_HOST_CONTRACT {
        return Err(value("Package host contract is unsupported: host_contract must be 1"));
    }
    if compatibility["runtime_format"] != PACKAGE_RUNTIME_FORMAT {
        return Err(value("Package runtime format is unsupported: runtime_format must be 1"));
    }
    let required_features = array(&compatibility["requires"], "Package engine requirements")?;
    let feature_texts: Vec<&str> = required_features.iter().filter_map(Json::as_str).collect();
    let mut unique_features = feature_texts.clone();
    unique_features.sort_unstable();
    unique_features.dedup();
    if feature_texts.len() != required_features.len()
        || feature_texts.iter().any(|item| item.is_empty())
        || unique_features.len() != required_features.len()
    {
        return Err(value("Package engine requirements are invalid"));
    }
    if let Some(unsupported) = unique_features.iter().find(|item| !SUPPORTED_ENGINE_FEATURES.contains(item)) {
        return Err(DomainError::value(format!("Package engine feature is unsupported: {unsupported}")));
    }
    let requires = |feature: &str| feature_texts.contains(&feature);
    let mut state_schemas = Vec::new();
    let mut plan_levels = None;
    if let Some(declared) = record.get("state_schemas") {
        if role != PackageRole::Primary || !requires(STARTING_STATE_FEATURE) {
            return Err(value("Starting-state schemas require a Ruleset and declared host support"));
        }
        state_schemas = parse_state_schemas(declared)?;
        plan_levels = parse_plan_levels(declared)?;
        if state_schemas.iter().any(|item| item.visibility == "engine") && !requires(PRIVATE_STATE_FEATURE) {
            return Err(value("Private state needs declared host support"));
        }
        if state_schemas.iter().any(|item| item.required) && !requires(REQUIRED_STARTING_STATE_FEATURE) {
            return Err(value("Required starting-state keys need declared host support"));
        }
    }
    let minimum_model_capability_tier =
        validate_capability_tier_id(&record["minimum_model_capability_tier"])?.to_owned();

    let mut dependencies: Vec<ExactPackageDependency> = Vec::new();
    for dependency in array(&record["dependencies"], "Package dependencies")? {
        let item = object(dependency, "Package dependency")?;
        exact_keys(item, &["namespace", "kind", "id", "version", "content_sha256"], "Package dependency")?;
        let text = |name: &str, label: &str| -> DomainResult<String> {
            Ok(validate_authority_identity_value(&item[name], label, name == "content_sha256")?.to_owned())
        };
        let namespace = text("namespace", "Dependency namespace")?;
        let kind = text("kind", "Dependency kind")?;
        let id = text("id", "Dependency package identity")?;
        let dependency_version = text("version", "Dependency version")?;
        let sha = text("content_sha256", "Dependency content SHA-256")?;
        dependencies.push(ExactPackageDependency::new(namespace, kind, id, dependency_version, sha)?);
    }
    let mut namespaces: Vec<&str> = dependencies.iter().map(ExactPackageDependency::namespace).collect();
    namespaces.sort_unstable();
    namespaces.dedup();
    if namespaces.len() != dependencies.len() {
        return Err(value("Dependency namespaces must be unique within a package"));
    }

    let raw_capabilities = array(&record["capabilities"], "Capabilities")?;
    if raw_capabilities.iter().any(|item| !item.is_string()) {
        return Err(value("Capabilities must be strings"));
    }
    let mut capabilities = Vec::with_capacity(raw_capabilities.len());
    for capability in raw_capabilities {
        capabilities
            .push(validate_authority_identity_value(capability, "Package capability", false)?.to_owned());
    }
    if !sorted_unique(&capabilities) {
        return Err(value("Capabilities must be sorted and unique"));
    }

    let mut tools: Vec<ToolDeclaration> = Vec::new();
    for tool in array(&record["tools"], "Package tools")? {
        let item = object(tool, "Package tool")?;
        exact_keys(
            item,
            &["name", "capability", "input_schema", "state_predicates", "turn_statuses", "writers"],
            "Package tool",
        )?;
        let name = validate_authority_identity_value(&item["name"], "Package tool name", false)?.to_owned();
        let capability =
            validate_authority_identity_value(&item["capability"], "Tool capability", false)?.to_owned();
        if !capabilities.contains(&capability) {
            return Err(value("Every tool requires one declared package capability"));
        }
        let mut predicates = Vec::new();
        for predicate_value in array(&item["state_predicates"], "State predicates")? {
            let predicate = object(predicate_value, "State predicate")?;
            let shape_ok = |keys: &[&str]| {
                predicate.len() == keys.len() && keys.iter().all(|k| predicate.contains_key(*k))
            };
            if !shape_ok(&["namespace", "key", "equals"])
                && !shape_ok(&["namespace", "key", "equals", "negated"])
            {
                return Err(value("State predicate fields do not match the portable format"));
            }
            let negated = match predicate.get("negated") {
                None => false,
                Some(Json::Bool(flag)) => *flag,
                Some(_) => return Err(value("State predicate negated flag must be boolean")),
            };
            predicates.push(StatePredicate {
                namespace: validate_authority_identity_value(
                    &predicate["namespace"],
                    "State namespace",
                    false,
                )?
                .to_owned(),
                key: validate_authority_identity_value(&predicate["key"], "State key", false)?.to_owned(),
                equals: predicate["equals"].clone(),
                negated,
            });
        }
        let turns = array(&item["turn_statuses"], "TURN statuses")?;
        let writers = array(&item["writers"], "Writers")?;
        if turns.iter().any(|value| !text_in(value, &["open", "completed"])) {
            return Err(value("Tool TURN predicate is unsupported"));
        }
        if writers.iter().any(|value| !text_in(value, &["builder", "dm"])) {
            return Err(value("Tool writer predicate is unsupported"));
        }
        let input_schema = owned_payload(&item["input_schema"])?;
        validate_character_update_declaration(&input_schema, &package_id)?;
        tools.push(ToolDeclaration {
            name,
            capability,
            input_schema,
            state_predicates: predicates,
            turn_statuses: turns.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
            writers: writers.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
        });
    }
    let mut tool_names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    tool_names.sort_unstable();
    tool_names.dedup();
    if tool_names.len() != tools.len() {
        return Err(value("Package tool names must be unique"));
    }

    let no_artifacts = Json::Array(Vec::new());
    let mut participant_artifacts: Vec<ParticipantArtifactDeclaration> = Vec::new();
    for artifact in
        array(record.get("participant_artifacts").unwrap_or(&no_artifacts), "Participant artifacts")?
    {
        let item = object(artifact, "Participant artifact")?;
        let has_state_contract =
            item.contains_key("entity_state_schema") || item.contains_key("initial_state_calculations");
        let validation = match item.get("initial_state_validation") {
            Some(raw) => Some(object(raw, "Character starting-state validation")?.clone()),
            None => None,
        };
        let mut expected = vec!["kind", "schema_id", "schema_sha256", "schema"];
        if has_state_contract {
            expected.extend(["entity_state_schema", "initial_state_calculations"]);
        }
        if validation.is_some() {
            expected.push("initial_state_validation");
        }
        // The kind in the runtime's state_kinds that describes the participant's entity in full;
        // its entity-state schema is what creation and the player see, and fits within it.
        let entity_kind = match item.get("entity_kind") {
            None => None,
            Some(_) if !has_state_contract => {
                return Err(value("A participant's entity kind requires its entity-state schema"))
            }
            Some(Json::String(name)) if is_state_kind_name(name) => Some(name.clone()),
            Some(_) => return Err(value("Participant artifact entity kind is not a lowercase name")),
        };
        if entity_kind.is_some() {
            expected.push("entity_kind");
        }
        exact_keys(item, &expected, "Participant artifact")?;
        let schema = object(&item["schema"], "Participant artifact schema")?;
        let entity_state_schema = if has_state_contract {
            Some(object(&item["entity_state_schema"], "Character entity-state schema")?.clone())
        } else {
            None
        };
        let no_steps = Json::Array(Vec::new());
        let mut calculations = Vec::new();
        for step in array(
            item.get("initial_state_calculations").unwrap_or(&no_steps),
            "Character starting-state calculations",
        )? {
            calculations.push(object(step, "Character starting-state calculation")?.clone());
        }
        let schema_id = validate_authority_identity_value(
            &item["schema_id"],
            "Participant artifact schema identity",
            false,
        )?;
        if schema.get("$id").unwrap_or(&Json::Null) != &Json::from(schema_id) {
            return Err(value("Participant artifact schema identity does not match its schema"));
        }
        let schema_sha256 = validate_authority_identity_value(
            &item["schema_sha256"],
            "Participant artifact schema SHA-256",
            true,
        )?;
        let calculation_values: Vec<Json> = calculations.iter().cloned().map(Json::Object).collect();
        if participant_schema_sha256(
            schema,
            entity_state_schema.as_ref(),
            &calculation_values,
            validation.as_ref(),
        )? != schema_sha256
        {
            return Err(value("Participant artifact schema hash does not match canonical schema"));
        }
        participant_artifacts.push(
            ParticipantArtifactDeclaration::new(
                &item["kind"],
                &item["schema_id"],
                &item["schema_sha256"],
                schema.clone(),
                entity_state_schema,
                calculations,
                validation,
            )?
            .with_entity_kind(entity_kind),
        );
    }
    let mut kinds: Vec<&str> = participant_artifacts.iter().map(|item| item.kind.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.len() != participant_artifacts.len() {
        return Err(value("Participant artifact kinds must be unique"));
    }

    let content_declarations_path = if format_version >= 3 {
        Some(validate_portable_path_value(&record["content_declarations"])?.to_owned())
    } else {
        None
    };

    let mut files: Vec<PackageFile> = Vec::new();
    for file in array(&record["files"], "Package files")? {
        let item = object(file, "Package file")?;
        exact_keys(item, &["path", "bytes", "sha256"], "Package file")?;
        let Some(byte_count) = python_int(&item["bytes"]) else {
            return Err(value("Package file byte count must be an integer"));
        };
        files.push(PackageFile::from_record_values(&item["path"], byte_count, &item["sha256"])?);
    }
    let paths: Vec<&str> = files.iter().map(PackageFile::path).collect();
    if !paths.windows(2).all(|pair| pair[0] <= pair[1]) {
        return Err(value("Package file index must be sorted"));
    }
    let mut folded: Vec<String> = paths.iter().map(|path| casefold(path)).collect();
    folded.sort_unstable();
    folded.dedup();
    if folded.len() != files.len() {
        return Err(value("Package file paths collide"));
    }
    if let Some(declarations) = &content_declarations_path {
        if !paths.contains(&declarations.as_str()) {
            return Err(value("Package content declarations are not indexed as a package file"));
        }
    }

    let tool_names: Vec<String> = tools.iter().map(|tool| tool.name.clone()).collect();
    let ui_surfaces = surfaces(record, "ui_surfaces", &capabilities, &tool_names)?;
    validate_inventory_targets(&tools, &ui_surfaces)?;
    let prompt_fragments = surfaces(record, "prompt_fragments", &capabilities, &tool_names)?;
    Ok(PackageManifest {
        package_id,
        version,
        role,
        content_sha256: content_sha.to_owned(),
        canonical_json: String::from_utf8(canonical_json_bytes(record_value))
            .expect("canonical bytes are UTF-8"),
        metadata: metadata.clone(),
        provenance: provenance.clone(),
        compatibility: compatibility.clone(),
        minimum_model_capability_tier,
        dependencies,
        capabilities,
        tools,
        prompt_fragments,
        ui_surfaces,
        files,
        format_version,
        participant_artifacts,
        content_declarations_path,
        state_schemas,
        plan_levels,
    })
}

/// `surfaces(field)` inside `manifest_from_record`.
fn surfaces(
    record: &JsonMap,
    field: &str,
    capabilities: &[String],
    tools: &[String],
) -> DomainResult<Vec<SurfaceDeclaration>> {
    let mut values: Vec<SurfaceDeclaration> = Vec::new();
    for raw in array(&record[field], field)? {
        if field == "ui_surfaces" {
            values.push(ui_surface(raw, capabilities, tools)?);
            continue;
        }
        let item = object(raw, field)?;
        exact_keys(item, &["id", "capability"], field)?;
        let identity = validate_authority_identity_value(&item["id"], &format!("{field} identity"), false)?;
        let capability =
            validate_authority_identity_value(&item["capability"], &format!("{field} capability"), false)?;
        if !capabilities.iter().any(|known| known == capability) {
            return Err(value("Package surface requires one declared capability"));
        }
        values.push(SurfaceDeclaration::plain(identity.to_owned(), capability.to_owned()));
    }
    let mut identities: Vec<&str> = values.iter().map(|value| value.identity.as_str()).collect();
    identities.sort_unstable();
    identities.dedup();
    if identities.len() != values.len() {
        return Err(value("Package surface identities must be unique"));
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::{manifest_from_record, ui_surface};
    use serde_json::{json, Value as Json};

    /// A participant artifact may name the kind describing its entity in full. The name is outside
    /// the schema hash, so the artifact's schema identity stays as it was; a name that isn't a
    /// lowercase name is refused.
    #[test]
    fn a_participant_artifact_may_name_its_entity_kind() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../rulesets/srd-lite/package-record.json");
        let mut record: Json = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let seal = |record: &mut Json| {
            let root = super::super::content_root_for_record(record.as_object().unwrap());
            record["content_sha256"] = json!(root);
        };
        let named = |record: &mut Json, kind: Json| {
            record["participant_artifacts"][0]["entity_kind"] = kind;
            seal(record);
        };
        record["participant_artifacts"][0].as_object_mut().unwrap().remove("entity_kind");
        seal(&mut record);
        let before = manifest_from_record(&record, None).expect("no entity kind");
        assert_eq!(before.participant_artifacts[0].entity_kind, None);
        named(&mut record, json!("hero_2"));
        let after = manifest_from_record(&record, None).expect("a named entity kind");
        let (old, new) = (&before.participant_artifacts[0], &after.participant_artifacts[0]);
        assert_eq!(new.entity_kind.as_deref(), Some("hero_2"));
        assert_eq!(new.schema_sha256, old.schema_sha256);
        assert_eq!(old.fields_added_by(new), Some(vec![]), "naming the kind changes no saved character");
        for bad in [json!("Hero"), json!(""), json!(3), json!("2nd")] {
            named(&mut record, bad.clone());
            assert!(manifest_from_record(&record, None).is_err(), "{bad}");
        }
    }

    /// A Ruleset may say where its starting state keeps the levels a campaign runs between. A Plan's own
    /// state then says them; naming the places changes no state schema, and a broken path, or the highest
    /// level without the first, is refused.
    #[test]
    fn a_ruleset_may_say_where_a_plans_levels_are() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |path: &str| -> Json {
            serde_json::from_slice(&std::fs::read(root.join(path)).unwrap()).unwrap()
        };
        let mut record = read("rulesets/srd-lite/package-record.json");
        let named = |record: &mut Json, starting: Option<Json>, maximum: Option<Json>| {
            let state = record["state_schemas"][0].as_object_mut().unwrap();
            for (name, path) in [("starting_level", starting), ("maximum_level", maximum)] {
                state.remove(name);
                state.extend(path.map(|path| (name.to_owned(), path)));
            }
            record["content_sha256"] =
                json!(super::super::content_root_for_record(record.as_object().unwrap()));
            manifest_from_record(record, None)
        };
        let place = |name: &str| Some(json!(["advancement", name]));
        let silent = named(&mut record, None, None).expect("no levels");
        let first = named(&mut record, place("starting_level"), None).expect("a path");
        let says = named(&mut record, place("starting_level"), place("maximum_level")).expect("two paths");
        assert_eq!(first.state_schemas, silent.state_schemas);
        assert_eq!(says.state_schemas, silent.state_schemas);
        for (plan, level, highest) in
            [("last-cart-through", 2, None), ("a-debt-in-iron", 1, None), ("rift-awakening", 1, Some(12))]
        {
            let mechanics =
                read(&format!("campaign-plans/{plan}/plan.json"))["initial_state"]["mechanics"].clone();
            assert_eq!(says.plan_levels(&mechanics), Some((level, highest)), "{plan}");
            assert_eq!(first.plan_levels(&mechanics), Some((level, None)), "{plan}");
            assert_eq!(silent.plan_levels(&mechanics), None, "{plan}");
        }
        let state = |value: Json| json!([{"namespace": says.package_id, "key": "state", "value": value}]);
        for unsaid in [json!([]), Json::Null, state(json!({})), state(json!({"advancement": 2}))] {
            assert_eq!(says.plan_levels(&unsaid), None, "{unsaid}");
        }
        let word = state(json!({"advancement": {"starting_level": "two", "maximum_level": 3}}));
        assert_eq!(says.plan_levels(&word), None);
        for below in [json!(1), json!(3), json!("nine"), Json::Null] {
            let odd = state(json!({"advancement": {"starting_level": 3, "maximum_level": below}}));
            assert_eq!(says.plan_levels(&odd), Some((3, None)), "{odd}");
        }
        let other = json!([{"namespace": "example.other", "key": "state",
                            "value": {"advancement": {"starting_level": 3}}}]);
        assert_eq!(says.plan_levels(&other), None, "another package's state");
        for bad in [json!("advancement"), json!([]), json!(["entities", "$hero"]), json!([1])] {
            assert!(named(&mut record, Some(bad.clone()), None).is_err(), "{bad}");
            assert!(named(&mut record, place("starting_level"), Some(bad.clone())).is_err(), "{bad}");
        }
        assert!(named(&mut record, None, place("maximum_level")).is_err());
    }

    /// SRD Lite's shipped Character surface, with its capabilities and tools.
    fn shipped_character() -> (Json, Vec<String>, Vec<String>) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../rulesets/srd-lite/package-record.json");
        let record: Json = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let surface =
            record["ui_surfaces"].as_array().unwrap().iter().find(|s| s["id"] == "dnd-character").unwrap();
        let tools = record["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        let capabilities = vec![surface["capability"].as_str().unwrap().to_owned()];
        (surface.clone(), capabilities, tools)
    }

    fn with_action(action: Json) -> Json {
        let (mut surface, _, _) = shipped_character();
        surface["actions"] = json!([action]);
        surface
    }

    fn admitted(surface: &Json) -> bool {
        let (_, capabilities, tools) = shipped_character();
        ui_surface(surface, &capabilities, &tools).is_ok()
    }

    /// A message action carries only its words and an optional cost; a rules action may carry a
    /// cost and words too. Unknown cost keys or values, and words that aren't one short line, are refused.
    #[test]
    fn message_actions_and_costs_are_checked() {
        let (surface, capabilities, tools) = shipped_character();
        ui_surface(&surface, &capabilities, &tools).expect("the shipped Character surface");
        assert!(admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I use Rage.", "cost": {"resource": "rage"}})
        )));
        assert!(admitted(&with_action(json!({"id": "rage", "label": "Rage", "say": "I use Rage."}))));
        assert!(!admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I use Rage.", "params": {}})
        )));
        assert!(!admitted(&with_action(json!({"id": "rage", "label": "Rage", "say": "Two\nlines"}))));
        assert!(!admitted(&with_action(json!({"id": "rage", "label": "Rage", "say": " "}))));
        assert!(!admitted(&with_action(json!({"id": "rage", "label": "Rage", "say": "x".repeat(201)}))));
        assert!(!admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I rage.", "cost": {"economy": "free"}})
        )));
        assert!(!admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I rage.", "cost": {"when": "sometimes"}})
        )));
        assert!(!admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I rage.", "cost": {"price": 1}})
        )));
        assert!(!admitted(&with_action(
            json!({"id": "rage", "label": "Rage", "say": "I rage.", "cost": {}})
        )));
    }

    /// A Character panel action may give its character to several parameters; no other source
    /// may repeat there, and a party panel still binds the actor once.
    #[test]
    fn a_character_panel_may_bind_its_actor_twice() {
        let twice = json!({"id": "wind", "label": "Second Wind", "intent": "use_srd_second_wind", "params": {},
                           "bindings": {"actor": "actor", "actor_state": "actor"}});
        assert!(admitted(&with_action(twice.clone())));
        let mut party = with_action(twice);
        party["renderer"] = json!("party");
        assert!(!admitted(&party));
        let members = json!({"id": "rest", "label": "Rest", "intent": "use_srd_second_wind", "params": {},
                             "bindings": {"a": "party", "b": "party"}});
        assert!(!admitted(&with_action(members)));
    }

    /// A made-up crew panel whose one control raises a flag, with `action` as its action.
    fn crew_panel(action: Json) -> Json {
        json!({"id": "crew", "capability": "example.crew", "title": "Crew", "icon": "x",
               "renderer": "unit_list", "source": {"kind": "literal", "value": {}}, "group": null,
               "order": 0, "default_size": 180, "minimum_size": 96, "default_placement": "docked",
               "allowed_placements": ["docked"], "actions": [action]})
    }

    fn crew_admitted(action: Json) -> bool {
        crew_panel_admitted(&crew_panel(action))
    }

    fn crew_panel_admitted(panel: &Json) -> bool {
        ui_surface(panel, &["example.crew".to_owned()], &["raise_flag".to_owned()]).is_ok()
    }

    /// A list may say which of its values belong there, in one expression's text.
    #[test]
    fn a_choice_may_say_which_values_belong() {
        let filtered = |belongs: Json| {
            json!({"id": "raise", "label": "Raise a flag", "intent": "raise_flag", "params": {},
                   "bindings": {"sailor": "actor"}, "granted_when": "true",
                   "choices": {"flag": {"from": "state.flags", "where": belongs}}})
        };
        assert!(crew_admitted(filtered(json!("value != 'black'"))));
        for refused in [json!(true), json!(""), json!(["value != 'black'"]), Json::Null] {
            assert!(!crew_admitted(filtered(refused.clone())), "{refused}");
        }
        // It belongs to a list, not to the control.
        let mut control = filtered(json!("value != 'black'"));
        control["where"] = json!("true");
        assert!(!crew_admitted(control));
    }

    /// The older control has to be there, beside the one that replaces it.
    #[test]
    fn a_control_replaces_another_one_on_its_panel() {
        let newer = |older: &str| {
            json!({"id": "raise", "label": "Raise a flag", "intent": "raise_flag", "params": {},
                   "bindings": {"sailor": "actor"}, "granted_when": "true", "replaces": older})
        };
        let mut panel = crew_panel(newer("hail"));
        assert!(!crew_panel_admitted(&panel), "no other control");
        let hail = json!({"id": "hail", "label": "Hail", "say": "I hail."});
        panel["actions"] = json!([hail, newer("hail")]);
        assert!(crew_panel_admitted(&panel));
        panel["actions"] = json!([newer("hail"), hail]);
        assert!(crew_panel_admitted(&panel), "in either order");
        for missing in ["raise", "wave", "Hail"] {
            panel["actions"] = json!([hail, newer(missing)]);
            assert!(!crew_panel_admitted(&panel), "{missing}");
        }
    }

    /// A control may say who has it and where its choices come from; their shapes are checked on
    /// admission and what they say by the ruleset check.
    #[test]
    fn a_control_may_declare_who_has_it_and_its_choices() {
        let control = |extra: Json| {
            let mut action = json!({"id": "raise", "label": "Raise a flag", "intent": "raise_flag", "params": {},
                                    "bindings": {"sailor": "actor"}});
            for (key, value) in extra.as_object().unwrap() {
                action[key] = value.clone();
            }
            action
        };
        assert!(crew_admitted(control(json!({"granted_when": "actor.rank >= 1",
            "choices": {"flag": {"from": "state.flags", "label": "value"},
                        "height": {"range": {"min": "1", "max": "actor.rank"}}}}))));
        assert!(crew_admitted(
            json!({"id": "hail", "label": "Hail", "say": "I hail.", "granted_when": "true"})
        ));
        assert!(!crew_admitted(json!({"id": "hail", "label": "Hail", "say": "I hail.", "choices": {}})));
        assert!(!crew_admitted(control(json!({"replaces": ""}))));
        assert!(!crew_admitted(control(json!({"replaces": ["hail"]}))));
        assert!(!crew_admitted(
            json!({"id": "hail", "label": "Hail", "say": "I hail.", "replaces": "raise"})
        ));
        assert!(!crew_admitted(control(json!({"granted_when": ""}))));
        assert!(!crew_admitted(control(json!({"granted_when": 1}))));
        assert!(!crew_admitted(control(
            json!({"choices": {"flag": {"from": "state.flags", "pick": "one"}}})
        )));
        assert!(!crew_admitted(control(json!({"choices": {"height": {"range": {"min": "1"}}}}))));
    }

    /// A control may stand for every feature a character can use; who has each is the feature's.
    #[test]
    fn a_control_may_stand_for_every_feature() {
        let control = |per_feature: Json| {
            crew_admitted(json!({"id": "use", "label": "Use a feature", "intent": "raise_flag", "params": {},
                                 "bindings": {"sailor": "actor"}, "per_feature": per_feature}))
        };
        assert!(control(json!(true)));
        assert!(!control(json!(false)));
        assert!(!control(json!("true")));
        assert!(!crew_admitted(
            json!({"id": "hail", "label": "Hail", "say": "I hail.", "per_feature": true})
        ));
    }

    /// A surface may declare up to 32 actions.
    #[test]
    fn a_surface_declares_at_most_32_actions() {
        let action = |index: usize| json!({"id": format!("say-{index}"), "label": "Say", "say": "Hello."});
        let mut surface = with_action(action(0));
        surface["actions"] = Json::Array((0..32).map(action).collect());
        assert!(admitted(&surface));
        surface["actions"] = Json::Array((0..33).map(action).collect());
        assert!(!admitted(&surface));
    }
}
