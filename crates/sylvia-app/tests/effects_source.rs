//! A Builder Ruleset's `effects` section: compiled to `ui/effects.json`, required as
//! `effects.v1`, checked against the `play_effect` steps, and admitted with the package.

use serde_json::json;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;
use sylvia_domain::error::DomainError;
use sylvia_domain::package_library::canonical_json_bytes;

const VECTORS: &str = include_str!("vectors/package_library_vectors.json");

/// The package library vectors' small Ruleset, made installable, with a `play_effect` step.
fn source(recipe: &str) -> Json {
    let vectors = json::loads(VECTORS).unwrap();
    let mut source = vectors["small"].clone();
    for edit in vectors["installable"].as_array().unwrap() {
        let path: Vec<String> = edit[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| match part {
                Json::String(key) => key.clone(),
                index => index.to_string(),
            })
            .collect();
        *source.pointer_mut(&format!("/{}", path.join("/"))).unwrap() = edit[2].clone();
    }
    let step = json!({"play_effect": {"recipe": recipe}});
    source["mechanic_families"]["roll"]["effects"].as_array_mut().unwrap().push(step);
    source
}

fn effects() -> Json {
    json!({
        "format": 1,
        "palettes": {"fire": {"core": "#FFF3D1", "glow": "#FF8A2A", "edge": "#C2410C"}},
        "recipes": {"fire_bolt": {"palette": "fire", "steps": [
            {"component": "projectile", "anchor": "targets", "style": "orb", "travel_ms": 380},
            {"component": "impact", "anchor": "targets", "style": "flare", "when": ["hit"]}
        ]}}
    })
}

fn compile(source: &Json) -> Result<sylvia_app::ruleset_source::CompiledRulesetSource, DomainError> {
    compile_ruleset_source(json::dumps(source, Dump::DEFAULT).as_bytes())
}

fn diagnostic_code(error: &DomainError) -> String {
    error.diagnostics().first().map(|diagnostic| diagnostic.code.clone()).unwrap_or_default()
}

#[test]
fn an_effects_section_becomes_the_package_file() {
    let mut source = source("fire_bolt");
    source["effects"] = effects();
    let compiled = compile(&source).unwrap();
    assert!(compiled.required_engine_features.iter().any(|feature| feature == "effects.v1"));
    let (_, bytes) = compiled.draft.payloads.iter().find(|(path, _)| path == "ui/effects.json").unwrap();
    assert_eq!(bytes, &canonical_json_bytes(&effects()));
    materialize_package_archive(&[compiled.draft]).unwrap();
}

#[test]
fn every_literal_recipe_needs_its_entry() {
    let error = compile(&source("fire_bolt")).unwrap_err();
    assert_eq!(diagnostic_code(&error), "ruleset_source_effect_recipe_unknown");
    let mut source = source("frost_ray");
    source["effects"] = effects();
    let error = compile(&source).unwrap_err();
    assert_eq!(diagnostic_code(&error), "ruleset_source_effect_recipe_unknown");
    assert!(error.diagnostics()[0].message.contains("'frost_ray'"));
}

#[test]
fn a_bad_effects_section_is_refused_with_its_field() {
    let mut source = source("fire_bolt");
    source["effects"] = effects();
    source["effects"]["recipes"]["fire_bolt"]["steps"][1]["style"] = json!("blast");
    let error = compile(&source).unwrap_err();
    assert_eq!(diagnostic_code(&error), "ruleset_source_effects_invalid");
    let diagnostic = &error.diagnostics()[0];
    assert_eq!(diagnostic.path.as_deref(), Some("$.effects"));
    assert!(diagnostic.message.contains("recipes.fire_bolt.steps[1].style"), "{}", diagnostic.message);
}

#[test]
fn effect_files_need_a_ruleset_that_requires_effects() {
    let mut source = source("fire_bolt");
    source["effects"] = effects();
    let draft = compile(&source).unwrap().draft;
    let mut record = draft.record.clone();
    let requires = record["compatibility"]["requires"].as_array_mut().unwrap();
    requires.retain(|feature| feature != "effects.v1");
    let draft = NormalizedPackageDraft::new(record, draft.payloads.clone(), draft.format_version);
    let error = materialize_package_archive(&[draft]).unwrap_err();
    assert_eq!(error.code(), Some("package_effects_invalid"), "{error:?}");
    assert!(error.diagnostics()[0].message.contains("requires effects.v1"));
}
