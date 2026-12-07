//! The YAML bounds trigger on the composed graph, before any alias is expanded (#625).
//!
//! The 17 alias-heavy texts the architecture review skipped (`vectors/yaml_alias_heavy.json`:
//! billion-laughs style alias trees, and large rule files whose `*` is mostly multiplication)
//! are composed, checked with the runtime and the source limits the product uses, and loaded
//! through a bounded `construct_document` hook. Composing builds one node per written node (an
//! alias is a reference, never a copy), so the graph stays small however large the expansion
//! would be; the bounds count the expansion without performing it, and refuse before
//! construction. The outcomes were recorded from main's loader before #625 replaced it.
//!
//! `SYLVIA_YAML_ALIAS_WRITE=1` rewrites the recorded outcomes; only on the commit that defines
//! them.

use serde_json::{json, Value as Json};
use std::time::{Duration, Instant};
use sylvia_base::yaml::{self, Constructor, Hooks, Loader, NodeId, Value, YamlError};
use sylvia_domain::yaml_bounds::{validate_yaml_graph, YamlGraphLimits};

/// The package runtime loader's limits (`sylvia_app::package_runtime::GRAPH_LIMITS`; 600,000 nodes
/// since port difference 76).
const RUNTIME: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: 64,
    maximum_nodes: 600_000,
    maximum_object_members: Some(25_000),
    count_mapping_keys: false,
};

/// The Ruleset source loader's limits (`sylvia_app::ruleset_source`).
const SOURCE: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: 64,
    maximum_nodes: 250_000,
    maximum_object_members: None,
    count_mapping_keys: true,
};

fn bounded_runtime(constructor: &mut Constructor, root: NodeId) -> Result<Option<Value>, YamlError> {
    validate_yaml_graph(constructor.graph, root, RUNTIME)?;
    constructor.base_construct_document(root)
}

fn bounded_source(constructor: &mut Constructor, root: NodeId) -> Result<Option<Value>, YamlError> {
    validate_yaml_graph(constructor.graph, root, SOURCE)?;
    constructor.base_construct_document(root)
}

fn outcome(text: &str, loader: Loader) -> Json {
    let composed = match yaml::compose(text, loader) {
        Ok(composed) => composed,
        Err(error) => return json!({"compose": error.class_name()}),
    };
    let Some(root) = composed.root else { return json!({"compose": "empty"}) };
    let nodes = composed.graph.nodes.len();
    // Composing copies nothing: no more nodes than characters in the text.
    assert!(nodes <= text.len(), "{nodes} nodes from {} characters", text.len());
    let check = |limits| match validate_yaml_graph(&composed.graph, root, limits) {
        Ok(()) => json!("ok"),
        Err(error) => json!(error.0),
    };
    let load = |hook: fn(&mut Constructor, NodeId) -> Result<Option<Value>, YamlError>| {
        let hooks = Hooks { construct_document: Some(hook), ..Hooks::default() };
        match yaml::load(text, loader, hooks) {
            Ok(_) => json!("loaded"),
            Err(error) => json!(error.class_name()),
        }
    };
    json!({
        "nodes": nodes,
        "runtime": check(RUNTIME),
        "source": check(SOURCE),
        "load_runtime": load(bounded_runtime),
        "load_source": load(bounded_source),
    })
}

#[test]
fn alias_heavy_yaml_is_bounded_before_expansion() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/yaml_alias_heavy.json");
    let mut vectors: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let write = std::env::var_os("SYLVIA_YAML_ALIAS_WRITE").is_some();
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array_mut().unwrap();
    assert_eq!(cases.len(), 17);
    for case in cases {
        let text = case["text"].as_str().unwrap().to_owned();
        let started = Instant::now();
        let actual = outcome(&text, Loader::C);
        // A bound that expanded first would take far longer than this.
        assert!(started.elapsed() < Duration::from_secs(20), "{}: {:?}", case["source"], started.elapsed());
        if write {
            case["outcome"] = actual;
        } else if case["outcome"] != actual {
            failures.push(format!("{}: main {}, now {actual}", case["source"], case["outcome"]));
        }
    }
    if write {
        std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&vectors).unwrap())).unwrap();
        return;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
