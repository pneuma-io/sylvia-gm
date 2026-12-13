//! Local diagnostics against the recorded vectors (`tests/vectors/diagnostics_vectors.*.json`):
//! repeat counts, rotation and expiry, legacy and unapproved fields, a failed save, a failing or
//! unstartable writer, an interrupted replace and an abrupt death. Cases that arm the fault plan
//! run only with sylvia-owner's test-only `fault-plan` feature.

use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_owner::diagnostics::{Fields, LocalDiagnostics};

/// This platform's vectors: the writer's files are text, so their bytes follow its line endings.
fn vectors() -> J {
    #[cfg(windows)]
    let text = include_str!("vectors/diagnostics_vectors.windows.json");
    #[cfg(not(windows))]
    let text = include_str!("vectors/diagnostics_vectors.linux.json");
    serde_json::from_str(text).unwrap()
}

/// The generator's `files_of`: each file as its lines, parsed where they are JSON.
fn files_of(root: &Path) -> J {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    let mut found = serde_json::Map::new();
    let mut named: Vec<(String, PathBuf)> = paths
        .into_iter()
        .map(|path| (path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), path))
        .collect();
    named.sort();
    for (name, path) in named {
        let raw = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let rows: Vec<J> = text
            .lines()
            .map(|line| {
                serde_json::from_str(line)
                    .unwrap_or_else(|_| json!({"text": line.chars().take(120).collect::<String>()}))
            })
            .collect();
        found.insert(name, J::Array(rows));
    }
    J::Object(found)
}

/// The generator's `without_platform` then `alias`.
fn alias(value: &J) -> J {
    fn strip(value: &J) -> J {
        match value {
            J::Object(map) => J::Object(
                map.iter()
                    .map(|(key, item)| {
                        (key.clone(), if key == "platform" { json!("<platform>") } else { strip(item) })
                    })
                    .collect(),
            ),
            J::Array(items) => J::Array(items.iter().map(strip).collect()),
            other => other.clone(),
        }
    }
    // Keys sorted as the vectors were, so ids are numbered in the same order.
    fn sorted(value: &J) -> J {
        match value {
            J::Object(map) => {
                let ordered: std::collections::BTreeMap<&String, J> =
                    map.iter().map(|(key, item)| (key, sorted(item))).collect();
                J::Object(ordered.into_iter().map(|(key, item)| (key.clone(), item)).collect())
            }
            J::Array(items) => J::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    let text = serde_json::to_string(&sorted(&strip(value))).unwrap();
    let hex = regex::Regex::new("[0-9a-f]{32}").unwrap();
    let mut seen: HashMap<String, String> = HashMap::new();
    let replaced = hex.replace_all(&text, |found: &regex::Captures<'_>| {
        let next = seen.len() + 1;
        seen.entry(found[0].to_string()).or_insert_with(|| format!("<id:{next}>")).clone()
    });
    serde_json::from_str(&replaced).unwrap()
}

fn run(case: &J, index: usize) -> J {
    let folder = std::env::temp_dir().join(format!("sylvia-diag-vectors-{}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (relative, raw) in case.get("seed").and_then(J::as_object).into_iter().flatten() {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let seeded = sylvia_owner::desktop_update::manifest::b64decode_strict(raw.as_str().unwrap()).unwrap();
        std::fs::write(path, seed_as_this_version(&seeded)).unwrap();
    }
    let now = Arc::new(Mutex::new(case.get("clock").and_then(J::as_f64).unwrap_or(1_800_000_000.0)));
    let mut instance: Option<LocalDiagnostics> = None;
    let mut previews: HashMap<String, String> = HashMap::new();
    let mut faults = support_faults::Steps::default();
    let mut results = Vec::new();
    let preview = |instance: &LocalDiagnostics, step: &J| {
        let text = |key: &str| step.get(key).cloned().unwrap_or(json!(""));
        let kind = step.get("kind").cloned().unwrap_or(json!("app_problem"));
        instance.preview(Some(&kind), Some(&text("reproduction")), Some(&text("feedback"))).unwrap()
    };
    for step in case["steps"].as_array().unwrap() {
        let name = step["op"].as_str().unwrap();
        let result = match name {
            "new" => {
                let clock = Arc::clone(&now);
                instance =
                    Some(LocalDiagnostics::with_clock(&folder, Box::new(move || *clock.lock().unwrap())));
                J::Null
            }
            "advance" => {
                *now.lock().unwrap() += step["seconds"].as_f64().unwrap();
                J::Null
            }
            "record" => {
                let fields = &step["fields"];
                let text = |key: &str| fields.get(key).and_then(J::as_str);
                let record = Fields {
                    operation: text("operation"),
                    outcome: text("outcome"),
                    error_code: text("error_code"),
                    error_type: text("error_type"),
                    ..Fields::default()
                };
                let mut first = None;
                for _ in 0..step.get("times").and_then(J::as_u64).unwrap_or(1) {
                    *now.lock().unwrap() += step.get("advance").and_then(J::as_f64).unwrap_or(0.0);
                    let id = instance.as_ref().unwrap().record(step["event"].as_str().unwrap(), record);
                    first.get_or_insert(id);
                }
                json!(first)
            }
            "rows" => {
                let made = preview(instance.as_ref().unwrap(), &json!({}));
                serde_json::from_str::<J>(made["content"].as_str().unwrap()).unwrap()["diagnostics"].clone()
            }
            "preview" => {
                let made = preview(instance.as_ref().unwrap(), step);
                let key = step.get("save").and_then(J::as_str).unwrap_or("preview").to_string();
                previews.insert(key, made["preview_id"].as_str().unwrap().to_string());
                serde_json::from_str(made["content"].as_str().unwrap()).unwrap()
            }
            "save" => {
                let identity = &previews[step["preview"].as_str().unwrap()];
                match instance.as_ref().unwrap().save(identity, &folder.join(step["path"].as_str().unwrap()))
                {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => json!({"error": error.message}),
                }
            }
            "wait_storage" => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    let made = preview(instance.as_ref().unwrap(), &json!({}));
                    let status = serde_json::from_str::<J>(made["content"].as_str().unwrap()).unwrap()
                        ["storage_status"]
                        .clone();
                    if status == step["status"] || std::time::Instant::now() > deadline {
                        break status;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            "close" => {
                instance.as_ref().unwrap().close();
                J::Null
            }
            "files" => files_of(&folder),
            "write" => {
                let path = folder.join(step["path"].as_str().unwrap());
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, step["text"].as_str().unwrap()).unwrap();
                J::Null
            }
            "inject_private" => {
                let path = folder.join("diagnostics/runtime.jsonl");
                let text = std::fs::read_to_string(&path).unwrap();
                let mut rows: Vec<J> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
                let first = rows[0].as_object_mut().unwrap();
                first.insert("prompt".into(), json!("PRIVATE"));
                first.insert("nested".into(), json!({"token": "PRIVATE"}));
                first.insert("error_type".into(), json!("PRIVATE"));
                let lines: Vec<String> = rows.iter().map(|row| serde_json::to_string(row).unwrap()).collect();
                std::fs::write(
                    &path,
                    lines.join("\n") + "\n{\"partial\":\n" + &"[".repeat(2000) + &"]".repeat(2000),
                )
                .unwrap();
                J::Null
            }
            "fault" => faults.arm(step, &folder),
            "clear_faults" => faults.clear(),
            other => panic!("unknown step {other}"),
        };
        results.push(json!({"op": name, "result": result}));
    }
    faults.clear();
    if let Some(instance) = instance {
        instance.close();
    }
    let _ = std::fs::remove_dir_all(&folder);
    alias(&J::Array(results))
}

/// The fault plan's `fault` and `clear_faults` steps (the feature only).
mod support_faults {
    use serde_json::Value as J;
    use std::path::Path;

    #[derive(Default)]
    pub struct Steps {
        #[cfg(feature = "fault-plan")]
        armed: Option<sylvia_owner::desktop_update::faults::Armed>,
    }

    impl Steps {
        #[cfg_attr(
            not(feature = "fault-plan"),
            expect(unused_variables, reason = "the arguments are read only by the fault-plan build")
        )]
        pub fn arm(&mut self, step: &J, root: &Path) -> J {
            #[cfg(feature = "fault-plan")]
            {
                use sylvia_owner::desktop_update::faults::{arm, Fault};
                self.armed = None;
                let faults = step["faults"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| {
                        let mut fault: Fault = serde_json::from_value(value.clone()).unwrap();
                        fault.source = fault.source.map(|path| root.join(path));
                        fault.target = fault.target.map(|path| root.join(path));
                        fault
                    })
                    .collect();
                self.armed = Some(arm(faults));
            }
            J::Null
        }

        pub fn clear(&mut self) -> J {
            #[cfg(feature = "fault-plan")]
            {
                self.armed = None;
            }
            J::Null
        }
    }
}

/// The version these vectors were recorded at.
const REFERENCE_VERSION: &str = "0.4.1";

/// Rows seeded as recorded, but with this build's version: a seed stands for rows the running
/// build wrote earlier, which the owner keeps (rows of another version are a different case).
/// `sylvia-compare` sends `${owner_version}` in place of the recorded version for the same reason.
fn seed_as_this_version(seeded: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(seeded) else { return seeded.to_vec() };
    let mut text = text.to_owned();
    for key in ["app_version", "build_version"] {
        text = text.replace(
            &format!("\"{key}\":\"{REFERENCE_VERSION}\""),
            &format!("\"{key}\":\"{}\"", sylvia_owner::diagnostics::VERSION),
        );
    }
    text.into_bytes()
}

/// This build's product version mapped back to the reference's throughout a case's output. In
/// these vectors the product version is the only such string (in rows, support reports and their
/// line-by-line previews), so the vectors keep testing the same behaviour when it moves, as
/// `sylvia-compare --owner-version` does for the sessions.
fn map_product_version(value: &mut J) {
    match value {
        J::Object(map) => map.values_mut().for_each(map_product_version),
        J::Array(items) => items.iter_mut().for_each(map_product_version),
        J::String(text) if text.contains(sylvia_owner::diagnostics::VERSION) => {
            *text = text.replace(sylvia_owner::diagnostics::VERSION, REFERENCE_VERSION);
        }
        _ => {}
    }
}

#[test]
fn local_diagnostics_behave_like_python() {
    for (index, case) in vectors()["cases"].as_array().unwrap().iter().enumerate() {
        let faulted = case["steps"].as_array().unwrap().iter().any(|step| step["op"] == "fault");
        if faulted && !cfg!(feature = "fault-plan") {
            continue;
        }
        let mut got = run(case, index);
        map_product_version(&mut got);
        sylvia_base::testing::assert_same_json(&got, &case["recorded"], case["name"].as_str().unwrap());
    }
}
