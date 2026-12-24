//! Compare `sylvia_app::character_card_import` with 0.4.1's recorded answers: card previews, and
//! the desktop import lifecycle on one storage folder, and the lifecycle scripts on fresh ones.

mod intended;

use std::path::Path;
use sylvia_app::character_card_import::{
    confirm_card_preview, load_import_original, preview_character_card, save_character_card_import,
    stage_card_preview,
};
use sylvia_base::hash::sha256_hex;
use sylvia_base::testing::json_difference;
use sylvia_base::{b64, json, Json};
use sylvia_domain::{DomainError, DomainResult};

fn vectors() -> Json {
    json::loads(include_str!("vectors/character_card/card_vectors.json")).expect("vector file is valid JSON")
}

fn decode(text: &Json) -> Vec<u8> {
    b64::a2b_base64(text.as_str().unwrap().as_bytes(), true).unwrap()
}

/// The generator's `outcome`: an `OSError` by its class only.
fn outcome(result: DomainResult<Json>) -> Json {
    match result {
        Ok(value) => serde_json::json!({ "ok": value }),
        Err(error) => failure(&error),
    }
}

fn failure(error: &DomainError) -> Json {
    let class = error.python_class();
    if matches!(
        class,
        "OSError"
            | "FileNotFoundError"
            | "FileExistsError"
            | "PermissionError"
            | "IsADirectoryError"
            | "NotADirectoryError"
    ) {
        return serde_json::json!({ "error": class });
    }
    let diagnostics: Vec<Json> =
        error.diagnostics().iter().map(|item| Json::Object(item.as_payload())).collect();
    serde_json::json!({"error": class, "message": error.message(), "diagnostics": diagnostics})
}

/// `zlib.crc32`, for the described PNG chunk.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// The generator's `long_metadata()`, from its recipe and the shared chunks.
fn png_text(record: &Json, recipe: &Json) -> Vec<u8> {
    let chunks = &record["png_chunks"];
    let mut text = recipe["keyword"].as_str().unwrap().as_bytes().to_vec();
    text.push(0);
    let byte = recipe["byte"].as_str().unwrap().as_bytes()[0];
    text.extend(std::iter::repeat_n(byte, recipe["count"].as_u64().unwrap() as usize));
    let mut source = decode(&chunks["signature"]);
    source.extend(decode(&chunks["ihdr"]));
    source.extend((text.len() as u32).to_be_bytes());
    let mut kind_and_data = b"tEXt".to_vec();
    kind_and_data.extend(&text);
    source.extend(&kind_and_data);
    source.extend(crc32(&kind_and_data).to_be_bytes());
    source.extend(decode(&chunks["idat"]));
    source.extend(decode(&chunks["iend"]));
    source
}

#[test]
fn previews_convert_cards_as_python_does() {
    let record = vectors();
    let mut failures = Vec::new();
    for case in record["previews"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let source = if let Some(repeat) = case.get("repeat") {
            repeat[0].as_str().unwrap().repeat(repeat[1].as_u64().unwrap() as usize).into_bytes()
        } else if let Some(recipe) = case.get("png_text") {
            let source = png_text(&record, recipe);
            assert_eq!(sha256_hex(&source), case["sha256"], "{name}: the described source");
            source
        } else {
            decode(&case["source"])
        };
        let got = outcome(preview_character_card(&source).map(|preview| {
            serde_json::json!({
                "profile": preview.profile,
                "source_sha256": preview.source_sha256,
                "report": preview.report(),
            })
        }));
        let expected = intended::expected("character_card", name, &got, &case["outcome"]);
        if let Some(difference) = json_difference(&got, &expected) {
            failures.push(format!("{name}: {difference}"));
        }
    }
    intended::assert_all_met("character_card", 0);
    assert!(failures.is_empty(), "{} previews differ:\n{}", failures.len(), failures.join("\n"));
}

/// The generator's `tree`: every file under the storage folder, by path, with its SHA-256.
fn tree(storage: &Path) -> Vec<(String, String)> {
    fn walk(folder: &Path, root: &Path, found: &mut Vec<(Vec<String>, String)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, found);
            } else {
                let parts = path
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                found.push((parts, sha256_hex(std::fs::read(&path).unwrap())));
            }
        }
    }
    let mut found = Vec::new();
    walk(storage, storage, &mut found);
    found.sort();
    found.into_iter().map(|(parts, digest)| (parts.join("/"), digest)).collect()
}

#[test]
fn the_import_lifecycle_keeps_files_as_python_does() {
    let record = vectors();
    let scratch = std::env::temp_dir().join(format!("sgcc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (storage, folder) = (scratch.join("storage"), scratch.join("files"));
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::create_dir_all(folder.join("folder.json")).unwrap();
    for (name, data) in record["files"].as_object().unwrap() {
        std::fs::write(folder.join(name), decode(data)).unwrap();
    }
    let text = |step: &Json, key: &str| step[key].as_str().unwrap().to_owned();
    let mut failures = Vec::new();
    for (index, step) in record["lifecycle"].as_array().unwrap().iter().enumerate() {
        let op = text(step, "op");
        let got = match op.as_str() {
            "stage" => {
                outcome(stage_card_preview(&storage, &folder.join(text(step, "file"))).map(Json::Object))
            }
            "confirm" => {
                outcome(confirm_card_preview(&storage, &text(step, "digest"), None, None).map(Json::Object))
            }
            "save" => {
                let source = std::fs::read(folder.join(text(step, "file"))).unwrap();
                outcome(
                    save_character_card_import(&storage, &text(step, "operation_id"), &source, None)
                        .map(Json::Object),
                )
            }
            "load_original" => outcome(
                load_import_original(&storage, &text(step, "digest")).map(|source| sha256_hex(source).into()),
            ),
            "tamper" => {
                std::fs::write(storage.join(text(step, "path")), decode(&step["data"])).unwrap();
                serde_json::json!({ "ok": null })
            }
            other => panic!("unknown step {other}"),
        };
        let label = format!(
            "#{index} {op} {}",
            step.get("file").or(step.get("digest")).cloned().unwrap_or(Json::Null)
        );
        let expected = intended::expected("character_card_lifecycle", &label, &got, &step["outcome"]);
        if let Some(difference) = json_difference(&got, &expected) {
            failures.push(format!("{label}: {difference}"));
        }
        let files = tree(&storage);
        if let Some(size) = step.get("tree_size") {
            if files.len() as u64 != size.as_u64().unwrap() {
                failures.push(format!("{label}: {} files, Python {size}", files.len()));
            }
        } else {
            let got: Vec<Json> =
                files.into_iter().map(|(path, digest)| serde_json::json!([path, digest])).collect();
            if let Some(difference) = json_difference(&Json::Array(got), &step["tree"]) {
                failures.push(format!("{label} files: {difference}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    intended::assert_all_met("character_card_lifecycle", 0);
    assert!(failures.is_empty(), "{} lifecycle steps differ:\n{}", failures.len(), failures.join("\n"));
}

/// A file opened as a virus scanner opens it: shared for reading and writing, not deleting.
#[cfg(windows)]
fn hold(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(path).unwrap()
}

#[cfg(not(windows))]
fn hold(_: &Path) -> std::fs::File {
    unreachable!("the held-file script runs on Windows only")
}

#[cfg(windows)]
fn link(path: &Path, target: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(path)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J failed");
}

#[cfg(not(windows))]
fn link(path: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, path).unwrap();
}

#[cfg(windows)]
fn unlink(path: &Path) {
    std::fs::remove_dir(path).unwrap();
}

#[cfg(not(windows))]
fn unlink(path: &Path) {
    std::fs::remove_file(path).unwrap();
}

/// The only saved profile's folder.
fn only_profile(storage: &Path) -> std::path::PathBuf {
    let entries: Vec<_> = std::fs::read_dir(storage.join("character-profiles")).unwrap().collect();
    assert_eq!(entries.len(), 1);
    entries.into_iter().next().unwrap().unwrap().path()
}

/// `test_character_card_import_lifecycle`'s remaining situations, each script on fresh storage.
#[test]
fn import_lifecycle_scripts_keep_files_as_python_does() {
    use sylvia_app::character_profiles::save_character_profile;
    use sylvia_domain::package_library::canonical_json_bytes;
    let record = vectors();
    let text = |step: &Json, key: &str| step[key].as_str().unwrap().to_owned();
    let mut failures = Vec::new();
    let mut ran = 0;
    for (name, script) in record["scripts"].as_object().unwrap() {
        if script["windows_only"] == true && !cfg!(windows) {
            continue;
        }
        ran += 1;
        let scratch = std::env::temp_dir().join(format!("sgcs-{}-{ran}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let (storage, folder) = (scratch.join("storage"), scratch.join("files"));
        std::fs::create_dir_all(&storage).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        for (file, data) in record["script_files"].as_object().unwrap() {
            std::fs::write(folder.join(file), decode(data)).unwrap();
        }
        let mut held = None;
        for (index, step) in script["steps"].as_array().unwrap().iter().enumerate() {
            let op = text(step, "op");
            let path = || text(step, "path").split('/').fold(storage.clone(), |path, part| path.join(part));
            let done = serde_json::json!({ "ok": null });
            let got = match op.as_str() {
                "stage" => {
                    outcome(stage_card_preview(&storage, &folder.join(text(step, "file"))).map(Json::Object))
                }
                "confirm" => outcome(
                    confirm_card_preview(&storage, &text(step, "digest"), None, None).map(Json::Object),
                ),
                "save" => {
                    let source = std::fs::read(folder.join(text(step, "file"))).unwrap();
                    outcome(
                        save_character_card_import(&storage, &text(step, "operation_id"), &source, None)
                            .map(Json::Object),
                    )
                }
                "load_original" => outcome(
                    load_import_original(&storage, &text(step, "digest"))
                        .map(|source| sha256_hex(source).into()),
                ),
                "tamper" | "write" => {
                    std::fs::write(path(), decode(&step["data"])).unwrap();
                    done
                }
                "remove" => {
                    if path().is_dir() {
                        std::fs::remove_dir_all(path()).unwrap();
                    } else {
                        std::fs::remove_file(path()).unwrap();
                    }
                    done
                }
                "mkdir" => {
                    std::fs::create_dir(path()).unwrap();
                    done
                }
                "move" => {
                    std::fs::rename(path(), storage.join(text(step, "to"))).unwrap();
                    done
                }
                "link" => {
                    link(&path(), &storage.join(text(step, "target")));
                    done
                }
                "unlink" => {
                    unlink(&path());
                    done
                }
                "hold" => {
                    held = Some(hold(&path()));
                    done
                }
                "release" => {
                    held = None;
                    done
                }
                "save_profile" => outcome(
                    save_character_profile(
                        &storage,
                        &text(step, "operation_id"),
                        &canonical_json_bytes(&record["profile_example"]),
                    )
                    .map(|profile| profile.artifact_id.into()),
                ),
                "tamper_profile" => {
                    std::fs::write(only_profile(&storage).join(text(step, "name")), decode(&step["data"]))
                        .unwrap();
                    done
                }
                "move_profile" => {
                    std::fs::rename(only_profile(&storage), storage.join(text(step, "to"))).unwrap();
                    done
                }
                other => panic!("unknown step {other}"),
            };
            let label = format!("{name} #{index} {op}");
            if let Some(difference) = json_difference(&got, &step["outcome"]) {
                failures.push(format!("{label}: {difference}"));
            }
            if step.get("no_tree").is_some() {
                continue;
            }
            let files = tree(&storage);
            if let Some(size) = step.get("tree_size") {
                if files.len() as u64 != size.as_u64().unwrap() {
                    failures.push(format!("{label}: {} files, Python {size}", files.len()));
                }
            } else {
                let got: Vec<Json> =
                    files.into_iter().map(|(path, digest)| serde_json::json!([path, digest])).collect();
                if let Some(difference) = json_difference(&Json::Array(got), &step["tree"]) {
                    failures.push(format!("{label} files: {difference}"));
                }
            }
        }
        drop(held);
        let _ = std::fs::remove_dir_all(&scratch);
    }
    assert!(ran >= 12, "the scripts ran");
    assert!(failures.is_empty(), "{} script steps differ:\n{}", failures.len(), failures.join("\n"));
}

/// `test_concurrent_stage_calls_keep_actual_pending_bound`: 70 sources staged from 8 threads at
/// once leave exactly 64 previews, and the other 6 calls are refused for capacity.
#[test]
fn concurrent_stages_keep_the_pending_bound() {
    let record = vectors();
    let scratch = std::env::temp_dir().join(format!("sgcc-concurrent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (storage, folder) = (scratch.join("storage"), scratch.join("files"));
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let sources: Vec<std::path::PathBuf> = record["script_files"]
        .as_object()
        .unwrap()
        .iter()
        .take(70)
        .map(|(file, data)| {
            let path = folder.join(file);
            std::fs::write(&path, decode(data)).unwrap();
            path
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(source) = sources.get(index) else { break };
                let status = match stage_card_preview(&storage, source) {
                    Ok(staged) => staged["status"].as_str().unwrap().to_owned(),
                    Err(error) => {
                        assert!(error.message().contains("capacity"), "{}", error.message());
                        "capacity".to_owned()
                    }
                };
                results.lock().unwrap().push(status);
            });
        }
    });
    let results = results.into_inner().unwrap();
    assert_eq!(results.iter().filter(|status| *status == "preview").count(), 64);
    assert_eq!(results.iter().filter(|status| *status == "capacity").count(), 6);
    assert_eq!(std::fs::read_dir(storage.join("character-card-previews")).unwrap().count(), 64);
    let _ = std::fs::remove_dir_all(&scratch);
}
