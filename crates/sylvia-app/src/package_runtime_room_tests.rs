//! The rulesets that come with Sylvia stay well below the size limits of a rules file. Over either
//! limit a player couldn't install them at all, so growth has to show here first.

use super::*;
use std::path::Path;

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

/// What to do about `ruleset` when less than a tenth of a limit is left.
fn crowded(ruleset: &str, (bytes, nodes): (usize, usize)) -> Vec<String> {
    [
        ("PACKAGE_RUNTIME_BYTE_LIMIT", "bytes", bytes, PACKAGE_RUNTIME_BYTE_LIMIT),
        ("MAX_RUNTIME_NODES", "nodes", nodes, MAX_RUNTIME_NODES),
    ]
    .into_iter()
    .filter(|(_, _, used, limit)| used * 10 > limit * 9)
    .map(|(name, unit, used, limit)| {
        format!(
            "{ruleset}'s {PACKAGE_RUNTIME_PATH} holds {used} of {limit} {unit}, so less than a tenth of \
             {name} is left. Past it nobody can install the ruleset. Make the file smaller, or raise the \
             limit in crates/sylvia-app/src/package_runtime.rs together with what its comment names, the \
             \"limits\" in package_runtime.procedural.json and docs/reference/content-formats.md."
        )
    })
    .collect()
}

#[test]
fn shipped_rulesets_leave_room_below_the_size_limits() {
    let rulesets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets");
    let mut measured = 0;
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(&rulesets).unwrap() {
        let folder = entry.unwrap().path();
        let Ok(runtime) = std::fs::read(folder.join(PACKAGE_RUNTIME_PATH)) else { continue };
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let size = size(&runtime);
        println!("{name}: {} bytes, {} nodes", size.0, size.1);
        problems.extend(crowded(&name, size));
        measured += 1;
    }
    assert!(measured > 0, "no ruleset has a {PACKAGE_RUNTIME_PATH} in {}", rulesets.display());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_crowded_ruleset_is_told_which_limit_and_what_to_do() {
    let (bytes, nodes) = (PACKAGE_RUNTIME_BYTE_LIMIT / 10 * 9, MAX_RUNTIME_NODES / 10 * 9);
    assert_eq!(crowded("ledger", (bytes, nodes)), Vec::<String>::new());
    let told = crowded("ledger", (bytes, nodes + 1));
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("1080001 of 1200000 nodes"), "{}", told[0]);
    assert!(told[0].contains("MAX_RUNTIME_NODES") && told[0].contains("raise the limit"), "{}", told[0]);
    let told = crowded("ledger", (bytes + 10, nodes));
    assert!(told.len() == 1 && told[0].contains("PACKAGE_RUNTIME_BYTE_LIMIT"), "{told:?}");
}

/// The limits a Builder reads with the format are the ones admission holds a runtime to.
#[test]
fn the_format_states_the_limits_admission_uses() {
    let format = Json::Object(sylvia_domain::content::get_content_definition("package_runtime").unwrap());
    let stated = find(&format, "limits").expect("the format states its limits");
    assert_eq!(
        stated,
        &serde_json::json!({
            "bytes": PACKAGE_RUNTIME_BYTE_LIMIT,
            "depth": MAX_RUNTIME_DEPTH,
            "nodes": MAX_RUNTIME_NODES,
            "object_members": MAX_OBJECT_MEMBERS,
        })
    );
}

fn find<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    let Json::Object(map) = value else { return None };
    map.get(key).or_else(|| map.values().find_map(|child| find(child, key)))
}
