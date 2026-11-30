//! Builder source ingestion against Python (`tests/vectors/builder_sources/builder_source_runs.json`,
//! written by `generate_builder_source_runs.py` with `pypdf`): each case selects files, ingests
//! them (again for a replay, then other files for a reused identity, then a rollback where the
//! case says) and must match Python's answers and the workspace left, file by file.
//!
//! A PDF's extracted text is a declared difference (`pdf-extract` against `pypdf`), so its
//! `char_count` and its text file's bytes are not compared; everything else is: which files are
//! accepted and refused, every refusal's class, code and message, the identities, hashes, byte
//! and page counts and paths. Files too large to commit are made at test time from the recipes
//! the record carries.
//!
//! One case is a declared difference (differences row): a PDF nested 100 levels deep (99 arrays
//! in a page dictionary), deeper than `lopdf` reads, is refused as malformed, where `pypdf` reads
//! it. The test checks that Python accepted it and that Rust refuses it, leaving nothing.

mod common;

use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_store::builder_source_ingest::{
    ingest_builder_sources, rollback_builder_source_batch, IngestedBuilderSourceBatch,
};
use sylvia_store::StoreError;

fn vectors() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/builder_sources")
}

fn failure(error: &StoreError) -> Json {
    let coded = error.rejection().unwrap_or_else(|| panic!("an unexpected failure: {error}"));
    json!({"error": coded.error_type.unwrap_or("CommandRejected"), "code": coded.code, "message": coded.message})
}

/// `projection(batch, workspace)`: the safe projections, a PDF's `char_count` left out.
fn projection(batch: &IngestedBuilderSourceBatch, workspace: &Path) -> Json {
    let sources: Vec<Json> = batch
        .sources
        .iter()
        .map(|source| {
            let mut item = source.safe_projection();
            if source.media_type == "application/pdf" {
                item.insert("char_count".into(), Json::Null);
            }
            Json::Object(item)
        })
        .collect();
    let root = std::fs::canonicalize(workspace).unwrap();
    let batch_path = std::fs::canonicalize(&batch.batch_path).unwrap();
    let relative = batch_path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
    json!({"sources": sources, "batch_path": relative, "created": batch.created})
}

/// `tree(workspace, pdf_text=...)`: each path's SHA-256 (null for a PDF's text) or "dir".
fn tree(workspace: &Path, pdf_text: &HashSet<String>) -> Json {
    fn walk(folder: &Path, prefix: &str, pdf_text: &HashSet<String>, found: &mut sylvia_base::JsonMap) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if path.is_dir() {
                found.insert(relative.clone(), "dir".into());
                walk(&path, &relative, pdf_text, found);
            } else {
                let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
                let digest = if pdf_text.contains(&stem) {
                    Json::Null
                } else {
                    sha256_hex(std::fs::read(&path).unwrap()).into()
                };
                found.insert(relative, digest);
            }
        }
    }
    let mut found = sylvia_base::JsonMap::new();
    if workspace.exists() {
        walk(workspace, "", pdf_text, &mut found);
    }
    Json::Object(found)
}

fn run(case: &Json, scratch: &Path, generated: &Path) -> Json {
    let workspace = scratch.join("workspace");
    let fixture = |name: &str| vectors().join("files").join(name);
    let mut selected = Vec::new();
    for name in case["files"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        selected.push(match name {
            "<directory>" => {
                let folder = scratch.join("a-folder.txt");
                std::fs::create_dir_all(&folder).unwrap();
                folder
            }
            "<missing>" => scratch.join("missing.txt"),
            _ if generated.join(name).exists() => generated.join(name),
            _ => fixture(name),
        });
    }
    let batch_id = case.get("batch_id").and_then(Json::as_str);
    let mut steps = Vec::new();
    let mut batch: Option<IngestedBuilderSourceBatch> = None;
    let mut pdf_text = HashSet::new();
    let mut attempt = |paths: &[PathBuf], steps: &mut Vec<Json>| match ingest_builder_sources(
        &workspace, paths, batch_id,
    ) {
        Ok(made) => {
            pdf_text.extend(
                made.sources
                    .iter()
                    .filter(|source| source.media_type == "application/pdf")
                    .map(|source| source.source_id.clone()),
            );
            steps.push(json!({"ok": projection(&made, &workspace)}));
            batch = Some(made);
        }
        Err(error) => steps.push(failure(&error)),
    };
    attempt(&selected, &mut steps);
    if case.get("repeat").and_then(Json::as_bool) == Some(true) {
        attempt(&selected, &mut steps);
    }
    if let Some(then) = case.get("then").and_then(Json::as_array) {
        let paths: Vec<PathBuf> = then.iter().map(|name| fixture(name.as_str().unwrap())).collect();
        attempt(&paths, &mut steps);
    }
    if case.get("rollback").and_then(Json::as_bool) == Some(true) {
        if let Some(batch) = &batch {
            steps.push(match rollback_builder_source_batch(batch) {
                Ok(()) => json!({"ok": "rolled back"}),
                Err(error) => failure(&error),
            });
        }
    }
    json!({"steps": steps, "tree": tree(&workspace, &pdf_text)})
}

#[test]
fn ingestion_matches_python() {
    let record = common::read_json("tests/vectors/builder_sources/builder_source_runs.json");
    // The committed fixtures are the ones Python read.
    for (name, digest) in record["files"].as_object().unwrap() {
        let bytes = std::fs::read(vectors().join("files").join(name)).unwrap();
        assert_eq!(sha256_hex(bytes), digest.as_str().unwrap(), "fixture {name}");
    }
    let folder = common::work_folder("builder_source_ingest");
    let generated = folder.join("generated");
    std::fs::create_dir_all(&generated).unwrap();
    for (name, recipe) in record["generated"].as_object().unwrap() {
        let text = recipe["text"]
            .as_str()
            .unwrap()
            .repeat(usize::try_from(recipe["count"].as_u64().unwrap()).unwrap());
        std::fs::write(generated.join(name), text).unwrap();
    }
    let mut failures = Vec::new();
    for (index, expected) in record["runs"].as_array().unwrap().iter().enumerate() {
        let case = &expected["case"];
        let scratch = folder.join(format!("case-{index:02}"));
        std::fs::create_dir_all(&scratch).unwrap();
        let actual = run(case, &scratch, &generated);
        let mut wanted = json!({"steps": expected["steps"], "tree": expected["tree"]});
        if case["name"] == "PDF nested 99 deep" {
            assert_eq!(expected["steps"][0]["ok"]["created"], true, "Python reads 100 levels");
            wanted = json!({"steps": [{"error": "CommandRejected", "code": "command_rejected",
                "message": "Selected PDF source is malformed or unsupported"}], "tree": {}});
        }
        if actual != wanted {
            failures.push(format!(
                "{}:\n  Python {}\n  Rust   {}",
                case["name"].as_str().unwrap(),
                serde_json::to_string(&wanted).unwrap(),
                serde_json::to_string(&actual).unwrap()
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
    assert!(failures.is_empty(), "{} of the cases differ:\n{}", failures.len(), failures.join("\n"));
}
