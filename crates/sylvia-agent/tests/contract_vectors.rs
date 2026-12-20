//! Compare the argument-contract reads and call flattening (T3a) with Python.
//!
//! Regenerate with `tests/vectors/generate_contract_vectors.py`. The cases run on the SRD Lite
//! package's two spell tools, read here from the same package record, and on a small schema
//! with `$defs` the vector file carries.

use serde_json::{json, Value as J};
use std::collections::HashMap;
use sylvia_agent::argument_contracts::{
    argument_contract, envelope_schema, read_tool_arguments, selected_schema, unwrap_arguments,
    ArgumentContract, ContractTool,
};
use sylvia_agent::tool_loader::{compact_arguments, compact_definition};
use sylvia_base::{CodedResult, JsonMap};

/// The small schema, as the generator declares it (`SMALL`).
fn small() -> JsonMap {
    let small = json!({
        "type": "object",
        "properties": {
            "mode": {"type": "string", "x-sylvia-gm-value-aliases": {"quick": "fast"}},
            "actor": {"type": "string"},
            "speed": {"$ref": "#/$defs/speed"},
            "label": {"$ref": "#/$defs/label", "description": "kept as written"},
            "count": {"type": "integer", "minimum": 1},
        },
        "required": ["mode", "speed", "count"],
        "$defs": {"speed": {"$ref": "#/$defs/number"}, "number": {"type": "number", "maximum": 30},
                  "label": {"type": "string"}},
        "x-sylvia-gm-argument-contracts": {
            "version": 1, "selector": "mode", "field": "mode_arguments", "common": ["actor"],
            "by_value": {"fast": ["speed", "label", "count"], "slow": ["count"], "none": []},
        },
    });
    small.as_object().cloned().expect("an object")
}

fn schemas() -> HashMap<String, (JsonMap, ArgumentContract)> {
    // Recorded on 0.4.1's shipped SRD Lite record (the frozen copy; see its README).
    let record: J = serde_json::from_str(include_str!(
        "../../../tests/fixtures/shipped-0.4.1/rulesets/srd-lite/package-record.json"
    ))
    .expect("the package record is JSON");
    let mut found = HashMap::new();
    for (name, index) in [("begin_srd_spell_action", 16), ("cast_spell_outside_combat", 19)] {
        let tool = &record["tools"][index];
        assert_eq!(tool["name"], name);
        found.insert(name.to_owned(), tool["input_schema"].as_object().cloned().expect("an object"));
    }
    found.insert("small".to_owned(), small());
    found
        .into_iter()
        .map(|(name, schema)| {
            let contract = argument_contract(&schema).expect("a valid contract").expect("a contract");
            (name, (schema, contract))
        })
        .collect()
}

fn outcome(result: CodedResult<J>) -> J {
    match result {
        Ok(value) => json!({"ok": value}),
        Err(error) => json!({"error": {"type": error.error_type, "message": error.message}}),
    }
}

/// The text of a value with its key order, so order differences fail too.
fn ordered(value: &J) -> String {
    serde_json::to_string(value).expect("serialisable")
}

#[test]
fn contract_reads_and_flattening_match_python() {
    let vectors: J = serde_json::from_str(include_str!("vectors/contract_vectors.json"))
        .expect("vector file is valid JSON");
    let schemas = schemas();
    let cases = vectors["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 38);
    for (index, case) in cases.iter().enumerate() {
        let actual = match case["function"].as_str().expect("a function") {
            "selected_schema" => {
                let (schema, contract) = &schemas[case["schema"].as_str().expect("a schema")];
                outcome(selected_schema(schema, contract, &case["value"]).map(|found| json!(found)))
            }
            "unwrap_arguments" => {
                let (schema, contract) = &schemas[case["schema"].as_str().expect("a schema")];
                let arguments = case["arguments"].as_object().expect("arguments");
                outcome(
                    unwrap_arguments(arguments, schema, contract).map(|(flat, issues)| json!([flat, issues])),
                )
            }
            "read_tool_arguments" => {
                let tools: Vec<ContractTool> = case["tools"]
                    .as_array()
                    .expect("tools")
                    .iter()
                    .map(|pair| {
                        let listed = pair[0].as_str().expect("a listed name").to_owned();
                        (listed, schemas[pair[1].as_str().expect("a schema")].clone())
                    })
                    .collect();
                outcome(read_tool_arguments(&case["parameters"], &tools).map(J::Object))
            }
            other => panic!("unknown function {other}"),
        };
        assert_eq!(ordered(&actual), ordered(&case["expected"]), "case {index}: {}", case["function"]);
    }
}

/// The current SRD Lite record's tool `name`: its input schema and contract.
fn current_tool(name: &str) -> (JsonMap, ArgumentContract) {
    let record: J = serde_json::from_str(include_str!("../../../rulesets/srd-lite/package-record.json"))
        .expect("the package record is JSON");
    let tool = record["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["name"] == name)
        .expect("the tool");
    let schema = tool["input_schema"].as_object().cloned().expect("an object");
    let contract = argument_contract(&schema).expect("a valid contract").expect("a contract");
    (schema, contract)
}

/// The definition text a schema gives, as the loader shows it.
fn shown(name: &str, schema: &JsonMap) -> String {
    let tool = json!({"name": name, "parameters": schema});
    compact_definition(tool.as_object().expect("an object"), None).expect("a definition")
}

/// A read of the in-combat and reaction casts for one spell gives that spell's inputs; with the
/// common inputs the envelope shows, it is a fraction of the flat schema the read gave before
/// these tools had a contract (41,012 characters for one spell in a live fight). A flat call is
/// still taken as it was.
#[test]
fn a_cast_read_for_one_spell_gives_that_spells_inputs() {
    for (name, spell) in
        [("cast_spell", "bless"), ("cast_spell", "fireball"), ("cast_srd_reaction_spell", "shield")]
    {
        let (schema, contract) = current_tool(name);
        let tools: Vec<ContractTool> = vec![(name.to_owned(), (schema.clone(), contract.clone()))];
        let read = read_tool_arguments(&json!({"tool": name, "value": spell}), &tools).expect("a read");
        assert_eq!(read["status"], "ok", "{name} {spell}: {read:?}");
        let given: Vec<&String> =
            read["arguments"]["properties"].as_object().expect("inputs").keys().collect();
        let own: Vec<&String> = contract.by_value[spell].iter().collect();
        assert_eq!(given, own, "{name} {spell}");

        let envelope = envelope_schema(&schema, &contract).expect("an envelope");
        let mut kept: Vec<&String> = envelope["properties"].as_object().expect("inputs").keys().collect();
        kept.sort();
        let mut expected: Vec<&String> = contract.common.iter().collect();
        expected.push(&contract.selector);
        expected.push(&contract.field);
        expected.sort();
        assert_eq!(kept, expected, "{name}");

        let selected =
            selected_schema(&schema, &contract, &json!(spell)).expect("a schema").expect("the spell");
        let read_size = shown(name, &envelope).len() + compact_arguments(&selected).expect("arguments").len();
        let flat_size = shown(name, &schema).len();
        assert!(read_size * 4 < flat_size, "{name} {spell}: {read_size} of {flat_size}");
    }

    let (schema, contract) = current_tool("cast_spell");
    let flat = json!({"spell": "bless", "caster_state": "cleric-state", "targets": ["a", "b"],
                      "material_component_available": true});
    let flat = flat.as_object().expect("an object");
    let (unwrapped, issues) = unwrap_arguments(flat, &schema, &contract).expect("flattened");
    assert_eq!((&unwrapped, issues.len()), (flat, 0));
    let nested = json!({"spell": "bless", "caster_state": "cleric-state", "targets": ["a", "b"],
                        "spell_arguments": {"material_component_available": true}});
    let (unwrapped, issues) =
        unwrap_arguments(nested.as_object().expect("an object"), &schema, &contract).expect("flattened");
    assert_eq!((&unwrapped, issues.len()), (flat, 0));
}
