//! What the execution vector tests share: the host, the generator's `plain(value)` and running
//! one case as `generate_execution_vectors.py`'s `run(...)` does.

use indexmap::IndexMap;
use serde_json::{json, Value as Json};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sylvia_base::testing::json_difference;
use sylvia_base::yaml::Data;
use sylvia_domain::authority::{MechanicsChoiceOption, MechanicsChoiceRequest};
use sylvia_engine::dice::Dice;
use sylvia_engine::exec::context::{ChoiceControl, NestedMode, ProcedureExecutor};
use sylvia_engine::exec::procedures::ExecProcedure;
use sylvia_engine::exec::tool::data_value;
use sylvia_engine::exec::{execute_tool, Combat, ExecError, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{float_text, Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
use sylvia_engine::ruleset::expression_names::{step_names, tool_names};
use sylvia_engine::ruleset::runtime_tables::load_runtime_tables;

pub struct Host {
    tools: IndexMap<String, ExecTool>,
    ruleset_config: Value,
    definitions: Value,
    procedures: Vec<ExecProcedure>,
    tool_names: BTreeMap<String, Arc<BTreeSet<String>>>,
    procedure_names: BTreeMap<String, Arc<BTreeSet<String>>>,
}

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.ruleset_config
    }
    fn definitions(&self) -> &Value {
        &self.definitions
    }
    fn procedures(&self) -> &[ExecProcedure] {
        &self.procedures
    }
    fn tool_names(&self, tool: &str) -> Option<Arc<BTreeSet<String>>> {
        self.tool_names.get(tool).cloned()
    }
    fn procedure_names(&self, procedure: &str) -> Option<Arc<BTreeSet<String>>> {
        self.procedure_names.get(procedure).cloned()
    }
}

/// The generator's `plain(value)`.
pub fn plain(value: &Value) -> Json {
    match value {
        Value::None => Json::Null,
        Value::Bool(flag) => json!(flag),
        Value::Int(number) => json!(number),
        Value::Float(number) if number.is_finite() => json!(number),
        Value::Float(number) => json!({"__float__": float_text(*number)}),
        Value::Str(text) => json!(&**text),
        Value::List(items) | Value::Tuple(items) => Json::Array(items.iter().map(plain).collect()),
        Value::Dict(map) => Json::Object(map.iter().map(|(key, item)| (key.clone(), plain(item))).collect()),
        Value::Object(object) => {
            let mut out = serde_json::Map::new();
            out.insert("__class__".into(), json!(object.class));
            for (name, item) in &object.fields {
                out.insert((*name).to_owned(), plain(item));
            }
            Json::Object(out)
        }
        Value::Method(_) => json!("<method>"),
    }
}

fn request_plain(request: &MechanicsChoiceRequest) -> Json {
    json!({
        "__class__": "RuntimeChoiceRequest",
        "choice_id": request.choice_id,
        "prompt": request.prompt,
        "options": request.options.iter().map(|o| json!({"__class__": "RuntimeChoiceOption", "option_id": o.option_id, "label": o.label})).collect::<Vec<_>>(),
    })
}

fn request_of(json: &Json) -> MechanicsChoiceRequest {
    MechanicsChoiceRequest {
        choice_id: json["choice_id"].as_str().unwrap().into(),
        prompt: json["prompt"].as_str().unwrap().into(),
        options: json["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| MechanicsChoiceOption {
                option_id: o["option_id"].as_str().unwrap().into(),
                label: o["label"].as_str().unwrap().into(),
            })
            .collect(),
        decline: None,
    }
}

/// A JSON value as `Data`, as `json.loads` gives it to Python: an integer stays an integer.
pub fn data_from_json(value: &Json) -> Data {
    match value {
        Json::Null => Data::None,
        Json::Bool(flag) => Data::Bool(*flag),
        Json::Number(number) => match number.as_i64() {
            Some(integer) => Data::Int(integer),
            None => Data::Float(number.as_f64().expect("a JSON number")),
        },
        Json::String(text) => Data::Str(text.clone()),
        Json::Array(items) => Data::List(items.iter().map(data_from_json).collect()),
        Json::Object(map) => {
            Data::Dict(map.iter().map(|(key, item)| (Data::Str(key.clone()), data_from_json(item))).collect())
        }
    }
}

pub fn dict(json: &Json) -> Dict {
    match Value::from_json(json) {
        Value::Dict(map) => (*map).clone(),
        _ => panic!("expected an object"),
    }
}

fn section(ruleset: &[(Data, Data)], key: &str) -> Value {
    match ruleset.iter().find(|(k, _)| matches!(k, Data::Str(text) if text == key)) {
        Some((_, value @ Data::Dict(_))) => data_value(value),
        _ => Value::dict(Dict::new()),
    }
}

/// One case's record, in the generator's shape.
pub fn outcome(case: &Json, namespace: &str, state: &Dict, participants: &Dict, procedures: bool) -> Json {
    // The document as the dict Python's `RulesetRuntime(None, document)` receives. (Not through YAML
    // text: `serde_json` writes 1e-06 as `1e-6`, which YAML 1.1 reads as a string.)
    let data = data_from_json(&case["document"]);
    let tables = match load_runtime_tables(data.as_dict().unwrap()) {
        Ok(tables) => tables,
        Err(error) => return json!({"load_error": [error.kind.name(), error.message]}),
    };
    let host = Host {
        tools: tables
            .tools
            .iter()
            .filter_map(|(name, tool)| match name {
                Data::Str(name) => Some((name.clone(), ExecTool::from_def(name, tool))),
                _ => None,
            })
            .collect(),
        ruleset_config: section(&tables.ruleset, "features"),
        definitions: section(&tables.ruleset, "definitions"),
        procedures: tables
            .procedures
            .iter()
            .filter_map(|(name, procedure)| match name {
                Data::Str(name) => Some(ExecProcedure::from_def(name, procedure)),
                _ => None,
            })
            .collect(),
        tool_names: tool_names(&Data::Dict(tables.ruleset.clone())),
        procedure_names: tables
            .procedures
            .iter()
            .filter_map(|(name, procedure)| match name {
                Data::Str(name) => Some((name.clone(), Arc::new(step_names(&procedure.steps)))),
                _ => None,
            })
            .collect(),
    };
    // As the generator's `run(..., procedures=True)`: the package's procedure executor.
    let procedure = procedures.then_some(ProcedureExecutor { depth: 0, combat: Combat::Bridge });
    let mut bridge = MemoryStateBridge::new(namespace, state, Some(participants)).unwrap();
    // A recorded direct call with no state bridge runs on its caller's own combat dict.
    let no_bridge = case.get("no_bridge") == Some(&json!(true));
    let combat = if no_bridge {
        Combat::own(case.get("combat").map(dict).unwrap_or_default())
    } else {
        Combat::Bridge
    };
    let params = dict(&case["params"]);
    let tool = case["tool"].as_str().unwrap();
    let control = case.get("choice").map(|choice| ChoiceControl {
        choice_id: choice["choice_id"].as_str().unwrap().into(),
        option_id: choice["option_id"].as_str().unwrap().into(),
        expected_request: request_of(&choice["expected_request"]),
        consumed: Cell::new(false),
        prior_answers: choice["prior_answers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| (request_of(&pair[0]), pair[1].as_str().unwrap().to_owned()))
            .collect(),
        replayed_answers: Cell::new(0),
    });
    let mut dice = Dice::new();
    let seed = case.get("seed").and_then(Json::as_i64).map(i128::from);
    // A recorded call's own fresh budget, by its limits.
    let budget = case.get("budget").map(|limits| ExecutionBudget {
        max_operations: limits[0].as_u64().unwrap(),
        max_call_depth: limits[1].as_u64().unwrap(),
        preflight_only: limits.get(2).and_then(Json::as_bool).unwrap_or(false),
        ..ExecutionBudget::default()
    });
    let result = dice.seeded_rolls(seed, |dice| {
        execute_tool(
            tool,
            &params,
            &host,
            (!no_bridge).then_some(&mut bridge),
            combat.clone(),
            budget.as_ref(),
            dice,
            control.as_ref(),
            procedure.clone(),
            NestedMode::Package,
        )
    });
    let control_record = control.as_ref().map(|c| json!([c.consumed.get(), c.replayed_answers.get()]));
    let result = match result {
        Ok(result) => result,
        Err(ExecError::Suspended(request)) => {
            let mut record = json!({"raise": ["MechanicsChoiceSuspended", "Package mechanic is awaiting an authorized choice"],
                                    "request": request_plain(&request)});
            if let Some(control) = control_record {
                record["control"] = control;
            }
            return record;
        }
        Err(error) => return json!({"raise": [error.class_name(), error.message()]}),
    };
    let mut record = json!({"result": plain(&result.to_value())});
    if let Some(control) = control_record {
        record["control"] = control;
    }
    if no_bridge {
        return record;
    }
    match (bridge.mutations(), bridge.participant_mutations()) {
        (Ok(mutations), Ok(participants)) => {
            record["mutations"] =
                Json::Array(mutations.into_iter().map(|m| json!([m.namespace, m.key, m.value])).collect());
            record["participant_mutations"] = Json::Array(
                participants.into_iter().map(|m| json!([m.participant_id, Json::Object(m.data)])).collect(),
            );
        }
        (Err(error), _) | (_, Err(error)) => {
            record["mutations_raise"] = json!([error.class_name(), error.message()])
        }
    }
    record
}

/// Compare every case of the vector file `name`; `wide_int` cases expect the integer-range refusal and
/// shuffled lists compare as multisets. `vectors/execution.port-differences.json` gives the values
/// this engine makes on purpose where the recording has others: a case's number, then each value's
/// place in its record.
pub fn check_all(name: &str, vectors: &Json, minimum: usize) {
    let differences: Json =
        serde_json::from_str(include_str!("../vectors/execution.port-differences.json")).expect("valid JSON");
    let differences = differences["files"][name].as_object().expect("this file's differences");
    let namespace = vectors["namespace"].as_str().unwrap();
    let state = dict(&vectors["state"]);
    let states: IndexMap<String, Dict> = vectors
        .get("states")
        .and_then(Json::as_object)
        .map(|states| states.iter().map(|(name, state)| (name.clone(), dict(state))).collect())
        .unwrap_or_default();
    let procedures = vectors.get("procedures") == Some(&json!(true));
    let participants = dict(&vectors["participants"]);
    // Recorded runs (`execution_runs`): each case may name its own participants and namespace.
    let participant_sets: IndexMap<String, Dict> = vectors
        .get("participant_sets")
        .and_then(Json::as_object)
        .map(|sets| sets.iter().map(|(name, set)| (name.clone(), dict(set))).collect())
        .unwrap_or_default();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > minimum);
    for index in differences.keys() {
        assert!(index.parse::<usize>().is_ok_and(|index| index < cases.len()), "{index} names no case");
    }
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let case_state = case.get("state").and_then(Json::as_str).map_or(&state, |name| &states[name]);
        let case_participants = case
            .get("participants")
            .and_then(Json::as_str)
            .map_or(&participants, |name| &participant_sets[name]);
        let case_namespace = case.get("namespace").and_then(Json::as_str).unwrap_or(namespace);
        // A recorded case may name its tool document in the file's `documents` table.
        let expanded;
        let case = match case["document"].as_str() {
            Some(name) => {
                expanded = {
                    let mut copy = case.clone();
                    copy["document"] = vectors["documents"][name].clone();
                    copy
                };
                &expanded
            }
            None => case,
        };
        let mut actual = outcome(case, case_namespace, case_state, case_participants, procedures);
        if case.get("wide_int") == Some(&json!(true)) {
            let error = actual["result"]["error"].as_str().unwrap_or_default();
            if !(actual["result"]["success"] == json!(false)
                && error.contains(sylvia_base::text::INT_RANGE_MESSAGE))
            {
                failures.push(format!("case {index}: expected the integer-range refusal, rust {actual}"));
            }
            continue;
        }
        let mut wanted = case.clone();
        for (place, value) in
            differences.get(&index.to_string()).and_then(Json::as_object).into_iter().flatten()
        {
            *wanted.pointer_mut(place).unwrap_or_else(|| panic!("case {index} records nothing at {place}")) =
                value.clone();
        }
        // A `require` error is a template: where the recorded refusal kept its `{path}` text as
        // written, this engine's error is that text with each placeholder filled in.
        if let (Some(template), Some(error)) = (
            wanted.pointer("/result/error").and_then(Json::as_str),
            actual.pointer("/result/error").and_then(Json::as_str),
        ) {
            if template != error && sylvia_base::testing::fills_template(template, error) {
                actual["result"]["error"] = json!(template);
            }
        }
        // A refusal from an inner call also lists the ids that nothing is saved under; the
        // recorded one only names them in its text.
        if wanted.pointer("/result/failure_kind") == Some(&json!("precondition")) {
            let named: Vec<String> = wanted["result"]["error"]
                .as_str()
                .and_then(|error| error.strip_prefix("Parameter validation failed: Entity '"))
                .and_then(|rest| rest.split_once("' not found"))
                .map(|(id, _)| id.to_owned())
                .into_iter()
                .collect();
            if !named.is_empty() {
                wanted["result"]["unknown_references"] = json!(named);
            }
        }
        for key in [
            "document",
            "tool",
            "params",
            "seed",
            "choice",
            "shuffled",
            "state",
            "deferred",
            "audit",
            "namespace",
            "participants",
            "no_bridge",
            "combat",
            "budget",
        ] {
            wanted.as_object_mut().unwrap().shift_remove(key);
        }
        if let Some(names) = case.get("shuffled").and_then(Json::as_array) {
            for name in names.iter().filter_map(Json::as_str) {
                for record in [&mut actual, &mut wanted] {
                    if let Some(Json::Array(items)) = record.pointer_mut(&format!("/result/context/{name}")) {
                        items.sort_by_key(|item| item.to_string());
                    }
                }
            }
        }
        if let Some(names) = case.get("deferred").and_then(Json::as_array) {
            // `defer` names each call with `uuid4()[:8]`; the generator pins it to zeros.
            let mut ids: Vec<String> =
                names.iter().filter_map(Json::as_str).map(|n| format!("/result/context/{n}")).collect();
            if let Some(Json::Array(calls)) = actual.pointer("/result/context/_deferred_calls") {
                ids.extend((0..calls.len()).map(|i| format!("/result/context/_deferred_calls/{i}/call_id")));
            }
            for id in ids {
                if let Some(slot) = actual.pointer_mut(&id) {
                    if slot.as_str().is_some_and(|t| {
                        t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    }) {
                        *slot = json!("00000000");
                    }
                }
            }
        }
        // The record's own fields are an envelope of the test's making; each field's value is
        // Python's, compared with its key order and number forms.
        let envelope = |record: &Json| {
            record.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>()
        };
        let difference = if envelope(&actual) == envelope(&wanted) {
            actual.as_object().unwrap().iter().find_map(|(key, value)| {
                json_difference(value, &wanted[key]).map(|difference| format!("{key}: {difference}"))
            })
        } else {
            Some(format!("fields {:?} != {:?}", envelope(&actual), envelope(&wanted)))
        };
        if let Some(difference) = difference {
            failures.push(format!(
                "case {index}: {}\n  {difference}\n  python {wanted}\n  rust   {actual}",
                case["document"]["tools"]["main"]["effects"]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(5)]
    );
}
