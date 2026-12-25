//! A Builder Ruleset's `effects` section: compiled to `ui/effects.json`, required as
//! `effects.v1` (as a priced route is by its own name), checked against the `play_effect` steps, and admitted with the package.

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
    source_with(json!({"play_effect": {"recipe": recipe}}))
}

/// The same Ruleset with `step` as the last effect of its roll.
fn source_with(step: Json) -> Json {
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

const ROUTE_PRICING: &str = "spatial_route_pricing.v1";

#[test]
fn what_prices_a_route_is_named_as_a_feature() {
    let names_it = |step: Json| {
        let compiled = compile(&source_with(step)).unwrap();
        compiled.required_engine_features.iter().any(|feature| feature == ROUTE_PRICING)
    };
    let mut walk = json!({"for_each": {"collection": [], "as": "point", "do": [
        {"set": {"field": "seen", "value": true}}
    ]}});
    let mut route = json!({"spatial_query": {"operation": "circle_route", "query": {
        "map_id": "map", "moving_entity_id": "one", "destination": {"x": 1, "y": 1}, "moving_radius": 0.5,
        "circles": []
    }}, "store_as": "route"});
    assert!(!names_it(walk.clone()));
    assert!(!names_it(route.clone()));
    walk["for_each"]["along_route"] = json!(true);
    route["spatial_query"]["query"]["thorough"] = json!(true);
    assert!(names_it(walk));
    assert!(names_it(route));
}

#[test]
fn srd_lite_names_what_its_moves_need() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite");
    let rules = std::fs::read_to_string(folder.join("runtime/ruleset.yaml")).unwrap();
    let record = json::loads(&std::fs::read_to_string(folder.join("package-record.json")).unwrap()).unwrap();
    assert!(rules.contains("along_route: true") && rules.contains("thorough: true"));
    assert!(record["compatibility"]["requires"].as_array().unwrap().contains(&json!(ROUTE_PRICING)));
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

/// A 16-bit PCM WAV file, mono at 8000 Hz, of `bytes` bytes of sound.
fn wav(bytes: usize) -> Vec<u8> {
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&u32::try_from(36 + bytes).unwrap().to_le_bytes());
    file.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data");
    file.extend_from_slice(&u32::try_from(bytes).unwrap().to_le_bytes());
    file.resize(file.len() + bytes, 0);
    file
}

/// The draft with extra files, each linked from the package's content declarations.
fn with_files(draft: NormalizedPackageDraft, files: Vec<(&str, Vec<u8>)>) -> NormalizedPackageDraft {
    let mut payloads = draft.payloads.clone();
    let (_, declarations) =
        payloads.iter_mut().find(|(name, _)| name == "content/content-declarations.json").unwrap();
    let mut value = json::loads(std::str::from_utf8(declarations).unwrap()).unwrap();
    let artifacts = value["inclusions"][0]["links"]["artifacts"].as_array_mut().unwrap();
    artifacts.extend(files.iter().map(|(path, _)| json!(path)));
    artifacts.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    *declarations = canonical_json_bytes(&value);
    payloads.extend(files.into_iter().map(|(path, bytes)| (path.to_owned(), bytes)));
    NormalizedPackageDraft::new(draft.record.clone(), payloads, draft.format_version)
}

#[test]
fn packaged_sounds_are_admitted_or_refused_with_the_package() {
    let mut source = source("fire_bolt");
    source["effects"] = effects();
    source["effects"]["sounds"] = json!({"thud": {"file": "ui/sounds/thud.wav", "volume": 0.8}});
    source["effects"]["recipes"]["fire_bolt"]["steps"][0]["sound"] = json!("thud");
    let draft = compile(&source).unwrap().draft;
    let credit = json!({"format": 1, "files": {"ui/sounds/thud.wav": {
        "attribution": "", "author": "Publisher", "licence": "own-work", "source_url": "", "title": "Thud"
    }}});
    let good = with_files(
        draft.clone(),
        vec![("ui/sounds/sources.json", canonical_json_bytes(&credit)), ("ui/sounds/thud.wav", wav(8000))],
    );
    materialize_package_archive(&[good]).unwrap();
    let big = with_files(
        draft,
        vec![("ui/sounds/sources.json", canonical_json_bytes(&credit)), ("ui/sounds/thud.wav", wav(300_000))],
    );
    let error = materialize_package_archive(&[big]).unwrap_err();
    assert_eq!(error.code(), Some("package_effects_invalid"), "{error:?}");
    let diagnostic = &error.diagnostics()[0];
    assert_eq!(diagnostic.file.as_deref(), Some("ui/sounds/thud.wav"));
    assert!(diagnostic.message.contains("above its limit of 262144"), "{}", diagnostic.message);
}
