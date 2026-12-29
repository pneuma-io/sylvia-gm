//! The rulesets that come with Sylvia stay well below the size limits of a rules file and of a record.
//! Over one a player couldn't install or customise them, so growth has to show here first.

use super::*;
use crate::package_materializer::{RECORD_BYTE_LIMIT, RECORD_NODE_LIMIT};
use std::path::Path;

const RECORD: &str = "package-record.json";

/// Bytes and nodes of a runtime, the nodes as admission counts them: as written, and with its
/// parameter declarations filled in, whichever is more.
fn size(runtime: &[u8]) -> (usize, usize) {
    let raw = load_yaml(runtime, false).expect("it loads");
    let mut nodes = validate_shape(&raw).expect("it is within the limits");
    let Data::Dict(pairs) = &raw else { panic!("a runtime is a mapping") };
    let filled = resolve_parameter_declarations_with(pairs, &mut |value: &Data| {
        nodes = nodes.max(validate_shape(value)?);
        Ok::<(), PackageRuntimeError>(())
    });
    assert!(filled.is_ok(), "its parameter declarations fill in");
    (runtime.len(), nodes)
}

/// One thing counted in a ruleset, and the limit on it.
struct Count {
    file: &'static str,
    unit: &'static str,
    used: usize,
    limit: usize,
    name: &'static str,
    /// Where the limit is, and what has to change with it.
    raise: &'static str,
}

fn runtime_counts((bytes, nodes): (usize, usize)) -> [Count; 2] {
    let raise =
        "crates/sylvia-app/src/package_runtime.rs, together with what its comment names, the \"limits\" \
                 in package_runtime.procedural.json and docs/reference/content-formats.md";
    let count =
        |unit, used, limit, name| Count { file: PACKAGE_RUNTIME_PATH, unit, used, limit, name, raise };
    [
        count("bytes", bytes, PACKAGE_RUNTIME_BYTE_LIMIT, "PACKAGE_RUNTIME_BYTE_LIMIT"),
        count("nodes", nodes, MAX_RUNTIME_NODES, "MAX_RUNTIME_NODES"),
    ]
}

/// A record as `copy_library_source` writes it into the Builder's folder, with indents.
fn record_counts(record: &Json) -> [Count; 2] {
    fn nodes(value: &Json) -> usize {
        1 + match value {
            Json::Array(items) => items.iter().map(nodes).sum(),
            _ => value.as_object().map_or(0, |map| map.values().map(nodes).sum()),
        }
    }
    let written = sylvia_base::json::dumps(record, sylvia_base::json::Dump::INDENT2.ascii(false));
    let raise = "crates/sylvia-app/src/package_materializer.rs";
    let count = |unit, used, limit, name| Count { file: RECORD, unit, used, limit, name, raise };
    [
        count("bytes", written.len() + 1, RECORD_BYTE_LIMIT, "RECORD_BYTE_LIMIT"),
        count("nodes", nodes(record), RECORD_NODE_LIMIT, "RECORD_NODE_LIMIT"),
    ]
}

/// What to do about `ruleset` for each count that leaves less than a tenth of its limit.
fn crowded(ruleset: &str, counts: &[Count]) -> Vec<String> {
    let crowded = counts.iter().filter(|count| count.used * 10 > count.limit * 9);
    crowded
        .map(|Count { file, unit, used, limit, name, raise }| {
            format!(
                "{ruleset}'s {file} holds {used} of {limit} {unit}, so less than a tenth of {name} is left. \
                 Past it nobody can install or customise the ruleset. Make the file smaller, or raise the limit \
                 in {raise}."
            )
        })
        .collect()
}

#[test]
fn shipped_rulesets_leave_room_below_the_size_limits() {
    let rulesets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets");
    let mut measured = [0, 0];
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(&rulesets).unwrap() {
        let folder = entry.unwrap().path();
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let mut counts = Vec::new();
        if let Ok(runtime) = std::fs::read(folder.join(PACKAGE_RUNTIME_PATH)) {
            counts.extend(runtime_counts(size(&runtime)));
            measured[0] += 1;
        }
        if let Ok(record) = std::fs::read(folder.join(RECORD)) {
            counts.extend(record_counts(&serde_json::from_slice(&record).unwrap()));
            measured[1] += 1;
        }
        for Count { file, unit, used, limit, .. } in &counts {
            println!("{name}: {file} holds {used} of {limit} {unit}");
        }
        problems.extend(crowded(&name, &counts));
    }
    assert!(!measured.contains(&0), "no ruleset was measured in {}", rulesets.display());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_crowded_ruleset_is_told_which_limit_and_what_to_do() {
    let (bytes, nodes) = (PACKAGE_RUNTIME_BYTE_LIMIT / 10 * 9, MAX_RUNTIME_NODES / 10 * 9);
    assert_eq!(crowded("ledger", &runtime_counts((bytes, nodes))), Vec::<String>::new());
    let told = crowded("ledger", &runtime_counts((bytes, nodes + 1)));
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("1080001 of 1200000 nodes"), "{}", told[0]);
    assert!(told[0].contains("MAX_RUNTIME_NODES") && told[0].contains("raise the limit"), "{}", told[0]);
    let told = crowded("ledger", &runtime_counts((bytes + 10, nodes)));
    assert!(told.len() == 1 && told[0].contains("PACKAGE_RUNTIME_BYTE_LIMIT"), "{told:?}");
    let told =
        crowded("ledger", &record_counts(&serde_json::json!({"remark": "x".repeat(RECORD_BYTE_LIMIT)})));
    assert!(told.len() == 1 && told[0].contains("RECORD_BYTE_LIMIT"), "{told:?}");
}

/// The limits a Builder reads with the format are the ones admission holds a runtime to.
#[test]
fn the_format_states_the_limits_admission_uses() {
    let format = sylvia_domain::content::get_content_definition("package_runtime").unwrap();
    let stated = format.values().find_map(|part| find(part, "limits"));
    assert_eq!(
        stated.expect("the format states its limits"),
        &serde_json::json!({
            "bytes": PACKAGE_RUNTIME_BYTE_LIMIT,
            "depth": MAX_RUNTIME_DEPTH,
            "nodes": MAX_RUNTIME_NODES,
            "object_members": MAX_OBJECT_MEMBERS,
        })
    );
}

fn find<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    let map = value.as_object()?;
    map.get(key).or_else(|| map.values().find_map(|child| find(child, key)))
}
