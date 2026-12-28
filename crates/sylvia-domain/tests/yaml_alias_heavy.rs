//! The YAML bounds trigger on the composed graph, before any alias is expanded (#625).
//!
//! The 17 alias-heavy texts the architecture review skipped (`vectors/yaml_alias_heavy.json`:
//! billion-laughs style alias trees, and large rule files whose `*` is mostly multiplication)
//! are parsed, checked with the runtime and the source limits the product uses, and constructed
//! when the check passes. Parsing builds one node per written node (an alias is a reference,
//! never a copy), so the graph stays small however large the expansion would be; the bounds
//! count the expansion without performing it, and refuse before construction. The outcomes were
//! recorded from main's loader before #625 replaced it, except that the text of 790,123 values now
//! fits a runtime (`differences/larger-rulesets-install.md`); a text main refused while constructing
//! (`ConstructorError`) is refused with a value error now.
//!
//! `SYLVIA_YAML_ALIAS_WRITE=1` rewrites the recorded outcomes; only on the commit that defines
//! them.

use serde_json::{json, Value as Json};
use std::time::{Duration, Instant};
use sylvia_base::yaml::{self, Options, YamlError};
use sylvia_domain::yaml_bounds::{validate_yaml_graph, YamlGraphLimits};

/// The package runtime loader's limits (`sylvia_app::package_runtime::GRAPH_LIMITS`).
const RUNTIME: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: 64,
    maximum_nodes: 1_200_000,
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

fn outcome(text: &str) -> Json {
    let document = match yaml::parse(text) {
        Ok(document) => document,
        Err(error) => return json!({"compose": error.to_string()}),
    };
    let Some(root) = document.root else { return json!({"compose": "empty"}) };
    let nodes = document.graph.nodes.len();
    // Parsing copies nothing: no more nodes than characters in the text.
    assert!(nodes <= text.len(), "{nodes} nodes from {} characters", text.len());
    let check = |limits| match validate_yaml_graph(&document.graph, root, limits) {
        Ok(()) => json!("ok"),
        Err(error) => json!(error.0),
    };
    let load = |limits| match validate_yaml_graph(&document.graph, root, limits) {
        Err(_) => json!("YamlShapeError"),
        Ok(()) => match document.construct(Options::default()) {
            Ok(_) => json!("loaded"),
            Err(YamlError::Value(_)) => json!("ConstructorError"),
            Err(error) => json!(error.to_string()),
        },
    };
    json!({
        "nodes": nodes,
        "runtime": check(RUNTIME),
        "source": check(SOURCE),
        "load_runtime": load(RUNTIME),
        "load_source": load(SOURCE),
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
        let actual = outcome(&text);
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
