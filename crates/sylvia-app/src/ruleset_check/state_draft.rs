//! The state-declaration draft of a package's runtime (`sylvia_engine::ruleset::state_draft`),
//! read as the check reads runtimes: the authored YAML with its parameter declarations resolved.

use crate::package_runtime::{load_authored_runtime_yaml, PACKAGE_RUNTIME_PATH};
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::package_archive::AdmittedPackageArchive;
use sylvia_engine::ruleset::expression_names::any_private;
pub use sylvia_engine::ruleset::expression_names::AnyPrivate;
use sylvia_engine::ruleset::resolve_parameter_declarations;
use sylvia_engine::ruleset::state_draft::draft;
pub use sylvia_engine::ruleset::state_draft::{
    Declared, FieldType, FieldUse, Kind, StateDraft, Table, ELEMENT, ENGINE_COMBAT_FIELDS,
    ENGINE_ENTITY_FIELDS, HOST_PARTICIPANT_FIELDS, PARTICIPANT_KIND,
};

/// One package's draft, with its record (which declares participant and campaign state today).
#[derive(Debug, Clone)]
pub struct PackageStateDraft {
    pub package_id: String,
    pub draft: StateDraft,
    pub record: Json,
    /// The tools the name check gives every private name, and what that leaves unchecked.
    pub any_private: Vec<AnyPrivate>,
}

/// The draft of every package in `admitted` that has a runtime the check can read.
pub fn package_drafts(admitted: &AdmittedPackageArchive) -> Vec<PackageStateDraft> {
    let mut drafts = Vec::new();
    for (index, manifest) in admitted.manifests.iter().enumerate() {
        let runtime = admitted
            .files
            .iter()
            .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)
            .and_then(|file| admitted.read_file(file).ok());
        let Some(Data::Dict(pairs)) = runtime.as_deref().and_then(load_authored_runtime_yaml) else {
            continue;
        };
        let Ok(resolved) = resolve_parameter_declarations(&pairs) else { continue };
        let record: Json = serde_json::from_str(&manifest.canonical_json).unwrap_or(Json::Null);
        let ruleset = Data::Dict(resolved);
        drafts.push(PackageStateDraft {
            package_id: manifest.package_id.clone(),
            draft: draft(&ruleset, &declared(&record)),
            any_private: any_private(&ruleset),
            record,
        });
    }
    drafts
}

/// What a record declares or writes outside the tools: the campaign state's declared fields
/// (`state_schemas`, key `state`), a participant entity's declared state (`entity_state_schema`),
/// the fields its starting calculations set, and the schema of a participant's sheet.
pub(crate) fn declared(record: &Json) -> Declared {
    let mut declared = Declared::default();
    for schema in record["state_schemas"].as_array().into_iter().flatten() {
        if schema["key"] == "state" {
            if let Some(properties) = schema["schema"]["properties"].as_object() {
                declared.state.extend(properties.keys().cloned());
            }
        }
    }
    for artifact in record["participant_artifacts"].as_array().into_iter().flatten() {
        if artifact["schema"].as_object().is_some() && declared.participant_data.is_none() {
            declared.participant_data = Some(artifact["schema"].clone());
        }
        if let Some(properties) = artifact["entity_state_schema"]["properties"].as_object() {
            declared.participant.extend(properties.keys().cloned());
        }
        for step in artifact["initial_state_calculations"].as_array().into_iter().flatten() {
            if let Some(field) = step["set"]["field"].as_str() {
                declared.participant.insert(field.split('.').next().unwrap_or_default().to_owned());
            }
        }
    }
    declared
}
