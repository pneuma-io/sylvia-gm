//! Owner-invoked package workflows. This module creates no authority or connection; the store it
//! installs into is a [`PackageStorePort`].

use crate::character_rules::REPLACES;
use crate::initial_character_state::validate_initial_character_contract;
use crate::package_runtime::{
    load_authored_runtime_yaml, runtime_dot_less_write_diagnostics, validate_package_runtime,
    PackageRuntimeFailure, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH,
};
use crate::ruleset_check::PACKAGE_RECORD_PATH;
use crate::setting_character_requirements::{
    parse_setting_character_requirements, CHARACTER_REQUIREMENTS_PATH,
};
use sylvia_base::yaml::Data;
use sylvia_base::{json, Json, JsonMap};
use sylvia_domain::error::{DomainError, DomainResult, RulesetDiagnostic};
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_archive::{admit_package_archive, AdmittedPackageArchive};
use sylvia_domain::package_library::{
    campaign_setting_entries, canonical_json_bytes, PackageCandidate, PackageManifest,
    PackageSurfaceProjection, StatePredicate, SurfaceDeclaration, ToolDeclaration,
    ENGINE_FEATURE_CHARACTER_FEATURES, ENGINE_FEATURE_CHARACTER_REPLACES, ENGINE_FEATURE_DRY_RUN,
    ENGINE_FEATURE_SPATIAL_PATH_AWAY,
};
use sylvia_domain::value_ops::py_utf8_decode;
use sylvia_engine::ruleset::character_features::SECTION;
use sylvia_store::{AuthorityStore, StoreError};

const REQUIREMENTS_BYTE_LIMIT: i64 = 256 * 1024;

/// The two store operations an install needs, bytes first. Errors from admission and validation
/// convert into the store's error type, as the owner reports them.
pub trait PackageStorePort {
    type Error: From<DomainError>;

    fn stage_package_archive(
        &self,
        admitted: &AdmittedPackageArchive,
        install_id: &str,
    ) -> Result<(), Self::Error>;

    fn publish_package_archive(
        &self,
        admitted: &AdmittedPackageArchive,
        install_id: &str,
    ) -> Result<PackageCandidate, Self::Error>;

    /// Whether a published candidate already holds this exact package. Every publication admits
    /// its packages first, so the same identity's runtime passed the same checks.
    fn holds_admitted_package(&self, _identity: (&str, &str, &str)) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

impl PackageStorePort for AuthorityStore {
    type Error = StoreError;

    fn stage_package_archive(
        &self,
        admitted: &AdmittedPackageArchive,
        install_id: &str,
    ) -> Result<(), StoreError> {
        AuthorityStore::stage_package_archive(self, admitted, install_id)
    }

    fn publish_package_archive(
        &self,
        admitted: &AdmittedPackageArchive,
        install_id: &str,
    ) -> Result<PackageCandidate, StoreError> {
        AuthorityStore::publish_package_archive(self, admitted, install_id)
    }

    fn holds_admitted_package(&self, identity: (&str, &str, &str)) -> Result<bool, StoreError> {
        AuthorityStore::holds_published_package(self, identity)
    }
}

fn runtime_rejected(diagnostics: Vec<RulesetDiagnostic>) -> DomainError {
    DomainError::command_rejected_with(
        "Package runtime admission failed",
        "package_runtime_invalid",
        diagnostics,
    )
}

/// Check executable declarations without acquiring publication or campaign authority.
pub fn validate_admitted_package_runtimes(admitted: &AdmittedPackageArchive) -> DomainResult<()> {
    validate_admitted_package_runtimes_except(admitted, |_| false)
}

/// [`validate_admitted_package_runtimes`], without repeating the runtime check of a package
/// `published` already holds: its identity's content root covers the runtime and its tools.
pub fn validate_admitted_package_runtimes_except(
    admitted: &AdmittedPackageArchive,
    published: impl Fn((&str, &str, &str)) -> bool,
) -> DomainResult<()> {
    let settings: Vec<(&str, &str, &str)> =
        campaign_setting_entries(&admitted.package_lock).iter().map(|entry| entry.identity()).collect();
    for archive_file in &admitted.files {
        if archive_file.file.path() != CHARACTER_REQUIREMENTS_PATH {
            continue;
        }
        if !settings.contains(&admitted.manifests[archive_file.manifest].identity()) {
            return Err(DomainError::command_rejected(
                "Character world requirements belong in a Campaign Setting",
            ));
        }
        if archive_file.file.byte_count() > REQUIREMENTS_BYTE_LIMIT {
            return Err(DomainError::command_rejected("Setting character requirements are oversized"));
        }
        let text = py_utf8_decode(&admitted.read_file(archive_file)?).map_err(|message| {
            DomainError::Diagnosed { error_type: "UnicodeDecodeError", message, diagnostics: Vec::new() }
        })?;
        parse_setting_character_requirements(&text)?;
    }
    for (index, manifest) in admitted.manifests.iter().enumerate() {
        for declaration in &manifest.participant_artifacts {
            if let Some(schema) = &declaration.entity_state_schema {
                let calculations: Vec<Json> =
                    declaration.initial_state_calculations.iter().cloned().map(Json::Object).collect();
                let validation = declaration.initial_state_validation.clone().map(Json::Object);
                validate_initial_character_contract(schema, &calculations, validation.as_ref())?;
                let feature = ENGINE_FEATURE_CHARACTER_REPLACES;
                let replaces = validation.as_ref().is_some_and(|program| program.get(REPLACES).is_some());
                if replaces && !needs(manifest, feature) {
                    let use_of = "the starting-state validation uses replaces";
                    return Err(runtime_rejected(vec![unsaid(
                        manifest,
                        use_of,
                        feature,
                        "package_record_invalid",
                    )]));
                }
            }
        }
        if published(manifest.identity()) {
            continue;
        }
        let Some(runtime_file) = admitted
            .files
            .iter()
            .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)
        else {
            continue;
        };
        if runtime_file.file.byte_count() > PACKAGE_RUNTIME_BYTE_LIMIT as i64 {
            return Err(runtime_rejected(Vec::new()));
        }
        let runtime_bytes = admitted.read_file(runtime_file)?;
        match validate_package_runtime(&manifest.package_id, &manifest.tools, &runtime_bytes) {
            Ok(()) => {
                if let Some(unsaid) = unsaid_need(manifest, &runtime_bytes) {
                    return Err(runtime_rejected(vec![unsaid]));
                }
                // The package half of the action guarantees' build-time check.
                let problems = crate::action_guarantees::package_problems_at(
                    &manifest.package_id,
                    &manifest.tools,
                    &runtime_bytes,
                );
                if !problems.is_empty() {
                    let diagnostics = problems
                        .into_iter()
                        .map(|problem| RulesetDiagnostic {
                            code: "action_guarantees_invalid".into(),
                            phase: "runtime".into(),
                            message: problem.message,
                            file: Some(problem.file.into()),
                            path: Some(problem.path),
                            package_id: Some(manifest.package_id.clone()),
                            guidance: Some(
                                "Annotate the public action inputs the action guarantees need.".into(),
                            ),
                            ..Default::default()
                        })
                        .collect();
                    return Err(runtime_rejected(diagnostics));
                }
            }
            Err(PackageRuntimeFailure::Rejected(error)) => {
                let diagnostics = if error.diagnostics.is_empty() {
                    vec![RulesetDiagnostic {
                        code: "package_runtime_invalid".into(),
                        phase: "runtime".into(),
                        message: error.message.clone(),
                        file: Some(PACKAGE_RUNTIME_PATH.into()),
                        package_id: Some(manifest.package_id.clone()),
                        guidance: Some(
                            "Correct the generated runtime or its public action declaration.".into(),
                        ),
                        ..Default::default()
                    }]
                } else {
                    error.diagnostics
                };
                return Err(runtime_rejected(diagnostics));
            }
            Err(PackageRuntimeFailure::Uncaught { class, message }) => {
                return Err(match class {
                    "ValueError" => DomainError::value(message),
                    "TypeError" => DomainError::type_error(message),
                    other => DomainError::uncaught(other, message),
                })
            }
        }
    }
    Ok(())
}

/// Something a runtime may use that only newer engines know: the word it is written with, the engine
/// feature a package that uses it needs, the code of the finding, and whether the runtime uses it.
type Newer = (&'static str, &'static str, &'static str, fn(&Data) -> bool);

const NEWER: [Newer; 3] = [
    (SECTION, ENGINE_FEATURE_CHARACTER_FEATURES, "character_features_invalid", |runtime| {
        runtime.get_str(SECTION).is_some()
    }),
    ("dry_run", ENGINE_FEATURE_DRY_RUN, "package_runtime_invalid", |runtime| {
        holds(runtime, |item| item.get_str("dry_run").is_some_and(|body| body.get_str("do").is_some()))
    }),
    ("away_from", ENGINE_FEATURE_SPATIAL_PATH_AWAY, "package_runtime_invalid", |runtime| {
        holds(runtime, |item| {
            let query = item.get_str("spatial_query").and_then(|asked| asked.get_str("query"));
            query.is_some_and(|query| query.get_str("away_from").is_some())
        })
    }),
];

/// Whether `item`, or anything inside it, is what `sought` looks for.
fn holds(item: &Data, sought: fn(&Data) -> bool) -> bool {
    sought(item)
        || match item {
            Data::Dict(entries) => entries.iter().any(|(_, value)| holds(value, sought)),
            Data::List(items) => items.iter().any(|value| holds(value, sought)),
            _ => false,
        }
}

/// What a runtime uses that only newer engines know, in a package that doesn't say it needs one.
/// An older app would call the runtime damaged instead of saying what it lacks.
fn unsaid_need(manifest: &PackageManifest, runtime: &[u8]) -> Option<RulesetDiagnostic> {
    // Few packages write any of the words, and only those are read again.
    let text = std::str::from_utf8(runtime).ok()?;
    let unmet: Vec<&Newer> =
        NEWER.iter().filter(|(word, feature, ..)| !needs(manifest, feature) && text.contains(word)).collect();
    if unmet.is_empty() {
        return None;
    }
    let read = load_authored_runtime_yaml(runtime)?;
    let (word, feature, code, _) = unmet.into_iter().find(|(.., used)| used(&read))?;
    Some(unsaid(manifest, &format!("the runtime uses {word}"), feature, code))
}

/// Whether a package says it needs `feature`.
fn needs(manifest: &PackageManifest, feature: &str) -> bool {
    let needs = manifest.compatibility.get("requires").and_then(Json::as_array);
    needs.is_some_and(|needs| needs.iter().any(|need| need.as_str() == Some(feature)))
}

/// The finding for a use of `feature` that the package doesn't say it needs.
fn unsaid(manifest: &PackageManifest, use_of: &str, feature: &str, code: &str) -> RulesetDiagnostic {
    RulesetDiagnostic {
        code: code.into(),
        phase: "package_record".into(),
        message: format!("{use_of}, and the package doesn't say it needs '{feature}'"),
        file: Some(PACKAGE_RECORD_PATH.into()),
        path: Some("$.compatibility.requires".into()),
        package_id: Some(manifest.package_id.clone()),
        guidance: Some(format!("Add '{feature}' to compatibility.requires.")),
        ..Default::default()
    }
}

/// The authoring corrections admission doesn't enforce, so packages already installed keep
/// playing: the Builder's draft check and publication, and `cargo xtask srd-lite check`, run this
/// after [`validate_admitted_package_runtimes`]. It refuses a runtime with a dot-less write
/// (`runtime_dot_less_write_diagnostics`).
pub fn validate_admitted_package_authoring(admitted: &AdmittedPackageArchive) -> DomainResult<()> {
    let mut diagnostics = Vec::new();
    for (index, manifest) in admitted.manifests.iter().enumerate() {
        let Some(runtime_file) = admitted
            .files
            .iter()
            .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)
        else {
            continue;
        };
        let runtime_bytes = admitted.read_file(runtime_file)?;
        diagnostics.extend(runtime_dot_less_write_diagnostics(&manifest.package_id, &runtime_bytes));
    }
    if diagnostics.is_empty() {
        return Ok(());
    }
    Err(DomainError::command_rejected_with(
        "Package runtime writes fields the rules never read",
        "package_runtime_invalid",
        diagnostics,
    ))
}

/// Bounded admission, then bytes-first staging before one authority publication.
pub fn install_package_archive<S: PackageStorePort>(
    store: &S,
    source: &[u8],
    install_id: &str,
) -> Result<PackageCandidate, S::Error> {
    let admitted = admit_package_archive(source)?;
    // A Plan's world snapshot usually repeats an installed Ruleset, whose runtime already passed
    // these checks; checking it again costs seconds on the player's first adventure answer.
    let mut published = Vec::new();
    for manifest in &admitted.manifests {
        if store.holds_admitted_package(manifest.identity())? {
            published.push(manifest.identity());
        }
    }
    validate_admitted_package_runtimes_except(&admitted, |identity| published.contains(&identity))?;
    store.stage_package_archive(&admitted, install_id)?;
    store.publish_package_archive(&admitted, install_id)
}

/// Give deterministic code an owned snapshot and recapture its result.
pub fn run_migration_outside_sqlite(
    state: &JsonMap,
    migrate: impl FnOnce(JsonMap) -> Json,
) -> DomainResult<JsonMap> {
    let Json::Object(captured) = migrate(state.clone()) else {
        return Err(DomainError::command_rejected_with(
            "Package migration must return canonical state",
            "migration_invalid",
            Vec::new(),
        ));
    };
    if captured.keys().any(|key| !key.contains('.')) {
        return Err(DomainError::command_rejected_with(
            "Package migration returned invalid state identities",
            "migration_invalid",
            Vec::new(),
        ));
    }
    Ok(captured)
}

pub fn declaration_admitted(
    declaration: &ToolDeclaration,
    state: &JsonMap,
    turn_status: &str,
    writer: &str,
    declared_capabilities: &[String],
) -> bool {
    if !declared_capabilities.contains(&declaration.capability) {
        return false;
    }
    if !declaration.turn_statuses.iter().any(|status| status == turn_status)
        || !declaration.writers.iter().any(|known| known == writer)
    {
        return false;
    }
    state_predicates_match(&declaration.state_predicates, state)
}

/// One Ruleset-authored predicate set against authoritative state.
pub fn state_predicates_match(predicates: &[StatePredicate], state: &JsonMap) -> bool {
    predicates.iter().all(|predicate| predicate_matches(predicate, state))
}

/// The key through one namespaced state root and optional nested fields; a missing value equals
/// nothing. A field that holds an entity's id leads on to that entity's own fields, so
/// `combat.active_actor.hp` is the acting creature's.
fn predicate_matches(predicate: &StatePredicate, state: &JsonMap) -> bool {
    let exact = format!("{}.{}", predicate.namespace, predicate.key);
    let value = match state.get(&exact) {
        Some(value) => Some(value),
        None => {
            let (root, nested) = match predicate.key.split_once('.') {
                Some((root, nested)) => (root, Some(nested)),
                None => (predicate.key.as_str(), None),
            };
            let mut value = state.get(&format!("{}.{root}", predicate.namespace));
            if let Some(nested) = nested {
                let entities = state.get(&format!("{}.entities", predicate.namespace));
                for field in nested.split('.') {
                    if let Some(id) = value.and_then(Json::as_str) {
                        value = entities.and_then(|entities| entities.get(id));
                    }
                    value = value.and_then(Json::as_object).and_then(|map| map.get(field));
                    if value.is_none() {
                        break;
                    }
                }
            }
            value
        }
    };
    let matches = value.is_some_and(|value| same_value(value, &predicate.equals));
    matches != predicate.negated
}

/// No private Campaign Plan reads in a player-facing projection. A list or object kind is a type
/// error.
fn player_safe_source(source: &Json) -> DomainResult<bool> {
    let Some(source) = source.as_object() else { return Ok(false) };
    let kind = source.get("kind").unwrap_or(&Json::Null);
    match kind {
        Json::String(kind) if kind == "keyed_values" => match source.get("entries") {
            // `isinstance(entries, Sequence)`: a list, or a string (whose characters are not
            // mappings, so only an empty string passes).
            Some(Json::Array(entries)) => {
                for entry in entries {
                    let Some(entry) = entry.as_object() else { return Ok(false) };
                    if !player_safe_source(entry.get("key").unwrap_or(&Json::Null))?
                        || !player_safe_source(entry.get("value").unwrap_or(&Json::Null))?
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Some(Json::String(text)) => Ok(text.is_empty()),
            _ => Ok(false),
        },
        Json::String(kind) if kind == "object" => {
            let Some(fields) = source.get("fields").and_then(Json::as_object) else { return Ok(false) };
            for child in fields.values() {
                if !player_safe_source(child)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Json::String(kind) => Ok(matches!(kind.as_str(), "state" | "participants" | "literal")),
        Json::Array(_) | Json::Object(_) => Err(sylvia_domain::value_ops::py_unhashable(kind)),
        _ => Ok(false),
    }
}

pub fn project_surfaces(
    prompts: &[SurfaceDeclaration],
    ui: &[SurfaceDeclaration],
    active_capabilities: &[String],
) -> DomainResult<PackageSurfaceProjection> {
    let active = |item: &SurfaceDeclaration| active_capabilities.contains(&item.capability);
    let mut active_ui: Vec<&SurfaceDeclaration> = Vec::new();
    for item in ui {
        if active(item) && player_safe_source(&item.source.clone().map(Json::Object).unwrap_or(Json::Null))? {
            active_ui.push(item);
        }
    }
    Ok(PackageSurfaceProjection {
        prompt_fragment_ids: prompts
            .iter()
            .filter(|item| active(item))
            .map(|item| item.identity.clone())
            .collect(),
        ui_surface_ids: active_ui.iter().map(|item| item.identity.clone()).collect(),
        ui_surfaces: active_ui
            .iter()
            .map(|item| {
                let Json::Object(surface) = serde_json::json!({
                    "id": item.identity,
                    "title": item.title,
                    "icon": item.icon,
                    "renderer": item.renderer,
                    "source": item.source,
                    "group": item.group,
                    "order": item.order,
                    "default_size": item.default_size,
                    "minimum_size": item.minimum_size,
                    "default_placement": item.default_placement,
                    "allowed_placements": item.allowed_placements,
                    "actions": item.actions,
                }) else {
                    unreachable!("an object")
                };
                surface
            })
            .collect(),
    })
}

pub fn projection_bytes(projection: &PackageSurfaceProjection) -> Vec<u8> {
    canonical_json_bytes(&serde_json::json!({
        "prompt_fragment_ids": projection.prompt_fragment_ids,
        "ui_surface_ids": projection.ui_surface_ids,
        "ui_surfaces": projection.ui_surfaces,
    }))
}

/// Whether two manifests agree on everything but their content hash and dependencies.
pub fn dependency_only_manifest_rebind(original_json: &str, current_json: &str) -> DomainResult<bool> {
    let read = |text: &str| -> DomainResult<Json> {
        let mut value = json::loads(text).map_err(|error| DomainError::Diagnosed {
            error_type: "JSONDecodeError",
            message: error.message,
            diagnostics: Vec::new(),
        })?;
        match &mut value {
            Json::Object(map) => {
                map.shift_remove("content_sha256");
                map.shift_remove("dependencies");
            }
            // `list.pop(index)` takes one argument.
            Json::Array(_) => return Err(DomainError::type_error("pop expected at most 1 argument, got 2")),
            other => {
                return Err(DomainError::uncaught(
                    "AttributeError",
                    format!(
                        "'{}' object has no attribute 'pop'",
                        sylvia_domain::value_ops::py_type_name(other)
                    ),
                ))
            }
        }
        Ok(value)
    };
    let (original, current) = (read(original_json)?, read(current_json)?);
    Ok(same_value(&original, &current))
}
