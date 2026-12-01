//! Desktop-update pieces the Python test audit found untested, against
//! `vectors/generate_small_vectors.py`: draft validation and its limits, the engineering-override
//! refusal, the persistent phase tables and the recovery request bound. The environment case sets process variables, so it
//! lives in this binary alone.

use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use std::path::Path;
use sylvia_base::CodedResult;
use sylvia_owner::desktop_update::recovery_service::{read_request, RecoveryLine};
use sylvia_owner::desktop_update::{drafts, runtime, storage};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/small_vectors.json")).unwrap()
}

fn outcome<T>(result: CodedResult<T>) -> J {
    match result {
        Ok(_) => json!({"ok": true}),
        Err(error) => json!({"error": [error.code, error.message]}),
    }
}

/// `build(spec)` of the generator.
fn build(spec: &J) -> J {
    let count = |key: &str| spec.get(key).and_then(J::as_u64).unwrap_or(0) as usize;
    let mut sessions = Vec::new();
    for index in 0..count("sessions") {
        let questions: Vec<J> = (0..count("questions"))
            .map(|n| json!({"question_key": format!("q{n}"), "text": "x".repeat(count("question_text"))}))
            .collect();
        sessions.push(json!({"session_id": format!("s{index}"), "text": "x".repeat(count("text")),
            "ooc_text": "x".repeat(count("ooc_text")), "ooc_open": false, "questions": questions}));
    }
    if spec.get("duplicate") == Some(&J::Bool(true)) {
        sessions.push(sessions[0].clone());
    }
    let mut value = json!({"format_version": spec.get("format_version").cloned().unwrap_or(json!(1)), "sessions": sessions});
    for (key, item) in spec.get("extra").and_then(J::as_object).into_iter().flatten() {
        value[key] = item.clone();
    }
    value
}

#[test]
fn drafts_are_validated_like_python() {
    for case in vectors()["drafts"].as_array().unwrap() {
        let got = outcome(drafts::validate_drafts(&build(&case["spec"])));
        sylvia_base::testing::assert_same_json(&got, &case["result"], case["name"].as_str().unwrap());
    }
}

#[test]
fn an_engineering_override_refuses_the_child_environment_like_python() {
    for case in vectors()["child_environment"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        for other in ["SYLVIA_GM_AUTHORITY_DATABASE", "SYLVIA_GM_OWNER_EXECUTABLE"] {
            std::env::remove_var(other);
        }
        std::env::set_var(name, "x");
        let got = match runtime::child_environment() {
            Ok(_) => json!({"ok": "environment"}),
            Err(error) => json!({"error": [error.code, error.message]}),
        };
        std::env::remove_var(name);
        sylvia_base::testing::assert_same_json(&got, &case["result"], name);
    }
}

#[test]
fn the_phase_tables_match_python() {
    let phases = &vectors()["phases"];
    let names = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<BTreeSet<_>>();
    let expected = |key: &str| {
        phases[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(names(&storage::PHASES), expected("persistent"));
    assert_eq!(names(&storage::EMPTY_TERMINAL_PHASES), expected("empty_terminal"));
    let moves: std::collections::BTreeMap<String, J> = storage::UPDATE_MOVES
        .iter()
        .map(|(start, ends)| {
            let mut ends: Vec<&str> = ends.to_vec();
            ends.sort_unstable();
            ((*start).to_string(), json!(ends))
        })
        .collect();
    let moves: serde_json::Map<String, J> = moves.into_iter().collect();
    sylvia_base::testing::assert_same_json(&J::Object(moves), &phases["moves"], "moves");
}

/// A draft save whose write fails keeps the previous snapshot (the fault plan only).
#[cfg(feature = "fault-plan")]
#[test]
fn a_failed_draft_write_keeps_the_previous_snapshot_like_python() {
    use sylvia_owner::desktop_update::faults::{arm, Fault};
    let case = &vectors()["draft_write_fault"];
    let folder = std::env::temp_dir().join(format!("sylvia-draft-fault-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let store = drafts::DraftStore::new(&folder).unwrap();
    let draft = json!({"format_version": 1, "sessions": [{
        "session_id": "builder-fictional", "text": "Fictional unsent action", "ooc_text": "Keep private",
        "ooc_open": true, "questions": [{"question_key": "question-1", "text": "A monk"}]}]});
    let saved = |result: CodedResult<J>| match result {
        Ok(value) => json!({"ok": value}),
        Err(error) => json!({"error": [error.code, error.message]}),
    };
    sylvia_base::testing::assert_same_json(&saved(store.save(&draft)), &case["first"], "first");
    let failed = {
        let _armed = arm(vec![Fault {
            point: "drafts.atomic_receipt".into(),
            target: Some(folder.join(".desktop-drafts.json")),
            exact: true,
            error: Some("update".into()),
            code: Some("journal_failed".into()),
            message: Some("Controlled disk-full failure".into()),
            ..Fault::default()
        }]);
        saved(store.save(&case["second"]))
    };
    sylvia_base::testing::assert_same_json(&failed, &case["failed"], "failed");
    sylvia_base::testing::assert_same_json(&saved(store.load()), &case["loaded"], "loaded");
    let _ = std::fs::remove_dir_all(&folder);
}

/// `ensure_directory` and the payload copy through a real directory alias, nested and relative paths.
#[test]
fn paths_through_an_alias_are_refused_like_python() {
    use sylvia_owner::desktop_update::manifest::PayloadFile;
    use sylvia_owner::desktop_update::replacement::copy_file;
    use sylvia_owner::desktop_update::storage::ensure_directory;
    let case = &vectors()["path_safety"];
    let folder = std::env::temp_dir().join(format!("sylvia-path-safety-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    // Resolved like Python's `resolve()`, without Windows' `\\?\` prefix the owner never receives.
    let resolved = folder.canonicalize().unwrap().to_string_lossy().into_owned();
    let folder = std::path::PathBuf::from(resolved.strip_prefix(r"\\?\").unwrap_or(&resolved));
    let outside = folder.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("sentinel"), b"unchanged").unwrap();
    let link = folder.join("alias");
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let unit = |result: CodedResult<()>| match result {
        Ok(()) => json!({"ok": null}),
        Err(error) => json!({"error": [error.code, error.message]}),
    };
    let same = |got: J, key: &str| sylvia_base::testing::assert_same_json(&got, &case[key], key);
    same(unit(ensure_directory(&link.join("newdir").join("nested"))), "mkdir through an alias");
    std::fs::write(folder.join("source"), b"inert payload").unwrap();
    let row = PayloadFile {
        path: "copied".into(),
        size: 13,
        sha256: sylvia_base::hash::sha256_hex(b"inert payload"),
    };
    same(
        unit(copy_file(&folder.join("source"), &link.join("newdir").join("copied"), &row)),
        "copy through an alias",
    );
    let mut names: Vec<String> = std::fs::read_dir(&outside)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    same(json!(names), "outside afterwards");
    let nested = folder.join("owned").join("nested");
    same(json!([unit(ensure_directory(&nested)), unit(ensure_directory(&nested))]), "nested owned folder");
    same(unit(ensure_directory(Path::new("relative-unsafe"))), "relative path");
    #[cfg(windows)]
    let _ = std::fs::remove_dir(&link);
    #[cfg(not(windows))]
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The diagnostics' fixed OS names, and this machine's.
#[test]
fn os_names_are_python_s_fixed_set() {
    for row in vectors()["os_names"].as_array().unwrap() {
        if let Some(target) = row["rust"].as_str() {
            assert_eq!(sylvia_owner::diagnostics::os_name(target), row["os"].as_str().unwrap(), "{row}");
        }
    }
    let named = sylvia_owner::diagnostics::platform()["os"].clone();
    let expected = match std::env::consts::OS {
        "windows" => "windows",
        "linux" => "linux",
        "macos" => "macos",
        _ => "other",
    };
    assert_eq!(named, json!(expected));
}

/// `recovery_line(spec)` of the generator.
fn recovery_line(spec: &J) -> String {
    let pad = "x".repeat(usize::try_from(spec["pad"].as_u64().unwrap()).unwrap());
    let body = match spec["shape"].as_str().unwrap() {
        "object" => format!("{{\"text\":\"{pad}\"}}"),
        "array" => format!("[\"{pad}\"]"),
        "broken" => format!("{{\"text\":\"{pad}"),
        other => panic!("unknown shape {other}"),
    };
    if spec["newline"].as_bool().unwrap() {
        body + "\n"
    } else {
        body
    }
}

#[test]
fn recovery_requests_are_bounded_like_python() {
    for case in vectors()["recovery_reads"].as_array().unwrap() {
        let line = recovery_line(&case["spec"]);
        assert_eq!(J::from(line.len()), case["bytes"], "{}", case["spec"]);
        let got = outcome(read_request(RecoveryLine::Line(line)));
        sylvia_base::testing::assert_same_json(&got, &case["result"], case["spec"].to_string());
    }
}
