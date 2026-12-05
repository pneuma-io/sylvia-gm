//! Sylvia's YAML writer and loader hooks against what 0.4.1 wrote and read (#625).
//!
//! `vectors/yaml_vectors.json` keeps two sections of the vectors 0.4.1's Python wrote (PyYAML
//! 6.0.3 with libyaml): 708 `safe_dump` outputs with their values, and 21 texts through the
//! three loader overrides Sylvia's bounded loaders make. The rest of that file tested the
//! hand-ported scanners and parsers, which libyaml replaced.

use serde_json::{json, Value as J};
use std::collections::HashMap;
use sylvia_base::json::float_repr;
use sylvia_base::pyyaml::{
    self, Date, DateTime, Hooks, Loaded, Loader, Mark, NodeId, NodeKind, Object, ObjectId, Value, YamlError,
};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/yaml_vectors.json")).expect("vector file is valid JSON")
}
fn mark(mark: &Mark) -> J {
    json!([mark.line, mark.column, mark.index])
}
fn python_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    match float_repr(value).as_str() {
        "Infinity" => "inf".into(),
        "-Infinity" => "-inf".into(),
        other => other.into(),
    }
}
fn value_record(loaded: &Loaded, value: &Value, ids: &mut HashMap<ObjectId, usize>) -> J {
    match value {
        Value::None => json!(["none"]),
        Value::Bool(flag) => json!(["bool", flag]),
        Value::Int(number) => json!(["int", number.to_string()]),
        Value::Float(number) => json!(["float", python_float(*number)]),
        Value::Str(text) => json!(["str", text]),
        Value::Bytes(bytes) => json!(["bytes", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()]),
        Value::DateTime(datetime) => {
            json!(["datetime", datetime.isoformat(), datetime.offset_seconds.is_some()])
        }
        Value::Date(date) => json!(["date", date.isoformat()]),
        Value::Tuple(items) => {
            json!(["tuple", items.iter().map(|item| value_record(loaded, item, ids)).collect::<Vec<_>>()])
        }
        Value::List(id) | Value::Dict(id) | Value::Set(id) => {
            if let Some(seen) = ids.get(id) {
                return json!(["ref", seen]);
            }
            let number = ids.len();
            ids.insert(*id, number);
            match loaded.object(*id) {
                Object::List(items) => {
                    json!([
                        "list",
                        number,
                        items.iter().map(|item| value_record(loaded, item, ids)).collect::<Vec<_>>()
                    ])
                }
                Object::Dict(pairs) => json!([
                    "dict",
                    number,
                    pairs
                        .iter()
                        .map(|(k, v)| json!([value_record(loaded, k, ids), value_record(loaded, v, ids)]))
                        .collect::<Vec<_>>()
                ]),
                Object::Set(items) => {
                    let mut records: Vec<J> =
                        items.iter().map(|item| value_record(loaded, item, ids)).collect();
                    records.sort_by_key(python_json_dumps);
                    json!(["set", number, records])
                }
                Object::Empty => panic!("an unfinished container"),
            }
        }
    }
}
/// `json.dumps(record)` with its default separators, the sort key the generator used for sets.
fn python_json_dumps(record: &J) -> String {
    sylvia_base::pyjson::dumps(record, sylvia_base::pyjson::Dump::DEFAULT)
}
fn error_record(error: &YamlError) -> J {
    let mut record = json!({
        "class": error.class_name(),
        "text": error.to_string(),
        "context": null, "problem": null, "note": null, "context_mark": null, "problem_mark": null,
    });
    if let Some(marked) = error.marked() {
        record["context"] = json!(marked.context);
        record["problem"] = json!(marked.problem);
        record["note"] = json!(marked.note);
        record["context_mark"] = marked.context_mark.as_ref().map_or(J::Null, mark);
        record["problem_mark"] = marked.problem_mark.as_ref().map_or(J::Null, mark);
    }
    record
}
fn holds_wide_int(record: &J) -> bool {
    match record {
        J::Array(items) => {
            (items.len() == 2
                && items[0] == "int"
                && items[1].as_str().is_some_and(|text| text.parse::<i64>().is_err()))
                || items.iter().any(holds_wide_int)
        }
        _ => false,
    }
}
/// Rebuild a Python value from its record, containers shared where the record refers back.
fn value_from_record(record: &J, objects: &mut Vec<Object>, ids: &mut HashMap<u64, ObjectId>) -> Value {
    let items = record.as_array().unwrap();
    let text = |i: usize| items[i].as_str().unwrap();
    match text(0) {
        "none" => Value::None,
        "bool" => Value::Bool(items[1].as_bool().unwrap()),
        "int" => Value::Int(text(1).parse().unwrap()),
        "float" => Value::Float(match text(1) {
            "nan" => f64::NAN,
            "inf" => f64::INFINITY,
            "-inf" => f64::NEG_INFINITY,
            other => other.parse().unwrap(),
        }),
        "str" => Value::Str(text(1).to_owned()),
        "bytes" => Value::Bytes(
            (0..text(1).len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&text(1)[i..i + 2], 16).unwrap())
                .collect(),
        ),
        "date" => Value::Date(parse_date(text(1))),
        "datetime" => Value::DateTime(parse_datetime(text(1))),
        "tuple" => Value::Tuple(
            items[1].as_array().unwrap().iter().map(|item| value_from_record(item, objects, ids)).collect(),
        ),
        "ref" => {
            let id = ids[&items[1].as_u64().unwrap()];
            match &objects[id.0] {
                Object::Dict(_) => Value::Dict(id),
                Object::Set(_) => Value::Set(id),
                _ => Value::List(id),
            }
        }
        kind @ ("list" | "dict" | "set") => {
            let id = ObjectId(objects.len());
            objects.push(match kind {
                "list" => Object::List(Vec::new()),
                "dict" => Object::Dict(Vec::new()),
                _ => Object::Set(Vec::new()),
            });
            ids.insert(items[1].as_u64().unwrap(), id);
            let children = items[2].as_array().unwrap();
            match kind {
                "list" => {
                    let built = children.iter().map(|item| value_from_record(item, objects, ids)).collect();
                    objects[id.0] = Object::List(built);
                    Value::List(id)
                }
                "dict" => {
                    let built = children
                        .iter()
                        .map(|pair| {
                            (
                                value_from_record(&pair[0], objects, ids),
                                value_from_record(&pair[1], objects, ids),
                            )
                        })
                        .collect();
                    objects[id.0] = Object::Dict(built);
                    Value::Dict(id)
                }
                _ => {
                    let built = children.iter().map(|item| value_from_record(item, objects, ids)).collect();
                    objects[id.0] = Object::Set(built);
                    Value::Set(id)
                }
            }
        }
        other => panic!("unknown record kind {other}"),
    }
}
fn parse_date(text: &str) -> Date {
    Date {
        year: text[0..4].parse().unwrap(),
        month: text[5..7].parse().unwrap(),
        day: text[8..10].parse().unwrap(),
    }
}
/// `datetime.isoformat()` back to its fields.
fn parse_datetime(text: &str) -> DateTime {
    let date = parse_date(&text[..10]);
    let rest = &text[11..];
    let (clock, offset) = match rest.find(['+', '-']) {
        Some(at) => (&rest[..at], Some(&rest[at..])),
        None => (rest, None),
    };
    let (hms, micro) = clock.split_once('.').unwrap_or((clock, "0"));
    let parts: Vec<u32> = hms.split(':').map(|p| p.parse().unwrap()).collect();
    let offset_seconds = offset.map(|offset| {
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let fields: Vec<i32> = offset[1..].split(':').map(|p| p.parse().unwrap()).collect();
        sign * (fields[0] * 3600 + fields[1] * 60 + fields.get(2).copied().unwrap_or(0))
    });
    DateTime {
        date,
        hour: parts[0],
        minute: parts[1],
        second: parts[2],
        microsecond: micro.parse().unwrap(),
        offset_seconds,
    }
}
fn value_record_root(loaded: &Loaded) -> J {
    match &loaded.root {
        Some(root) => value_record(loaded, root, &mut HashMap::new()),
        None => json!(["none"]),
    }
}
/// `_UniqueRuntimeLoader.flatten_mapping` (CSafeLoader): every authored key is unique text.
fn unique_keys_flatten(constructor: &mut pyyaml::Constructor, node: NodeId) -> Result<(), YamlError> {
    if !constructor.flagged.contains(&node) {
        let NodeKind::Mapping(pairs) = constructor.graph.node(node).kind.clone() else {
            unreachable!("called on mappings")
        };
        let mut seen: Vec<String> = Vec::new();
        for (key_node, _) in pairs {
            let key = if constructor.graph.node(key_node).tag == "tag:yaml.org,2002:merge" {
                Value::Str("<<".into())
            } else {
                constructor.construct_object(key_node, false)?
            };
            match key {
                Value::Str(text) if !seen.contains(&text) => seen.push(text),
                _ => return Err(python_error("ValueError", "Runtime fields must be unique text keys")),
            }
        }
        constructor.flagged.insert(node);
    }
    constructor.base_flatten_mapping(node)
}
/// `_SourceLoader.construct_mapping` (SafeLoader): unique text field names, from the pairs.
fn text_keys_mapping(
    constructor: &mut pyyaml::Constructor,
    node: NodeId,
    deep: bool,
) -> Result<Vec<(Value, Value)>, YamlError> {
    constructor.flatten_mapping(node)?;
    let mut result: Vec<(Value, Value)> = Vec::new();
    for (key, value) in constructor.construct_pairs(node, deep)? {
        let duplicate = result.iter().any(|(existing, _)| pyyaml::key_eq(existing, &key));
        if !matches!(key, Value::Str(_)) || duplicate {
            return Err(python_error("ValueError", "Ruleset source requires unique text field names"));
        }
        result.push((key, value));
    }
    Ok(result)
}
/// A bounded `construct_document`: count the distinct nodes before constructing.
fn node_count_document(
    constructor: &mut pyyaml::Constructor,
    root: NodeId,
) -> Result<Option<Value>, YamlError> {
    let (mut stack, mut seen) = (vec![root], std::collections::HashSet::new());
    while let Some(current) = stack.pop() {
        if !seen.insert(current) {
            continue;
        }
        match &constructor.graph.node(current).kind {
            NodeKind::Scalar(_) => {}
            NodeKind::Sequence(items) => stack.extend(items.iter().copied()),
            NodeKind::Mapping(pairs) => stack.extend(pairs.iter().flat_map(|(k, v)| [*k, *v])),
        }
    }
    if seen.len() > 12 {
        return Err(python_error("ValueError", "too many nodes"));
    }
    constructor.base_construct_document(root)
}
fn python_error(class: &'static str, message: &str) -> YamlError {
    YamlError::Python { class, message: message.to_owned() }
}
/// Whether a value record holds one of the types Sylvia does not read from YAML.
fn holds_refused_type(record: &J) -> bool {
    match record {
        J::Array(items) => {
            matches!(items.first().and_then(J::as_str), Some("date" | "datetime" | "bytes" | "set"))
                || items.iter().any(holds_refused_type)
        }
        _ => false,
    }
}

/// An error record without its marks: class, then problem and context, or the text.
fn error_gist(record: &J) -> J {
    if record["problem"].is_null() {
        json!([record["class"], record["text"]])
    } else {
        json!([record["class"], record["context"], record["problem"]])
    }
}

/// The settings writer writes what 0.4.1 wrote, byte for byte, so a settings file is as it was.
#[test]
fn safe_dump_writes_what_0_4_1_wrote() {
    let vectors = vectors();
    let dumps = vectors["dumps"].as_array().unwrap();
    assert!(dumps.len() > 600);
    let mut failures = Vec::new();
    let mut wide = 0;
    for dump in dumps {
        if holds_wide_int(&dump["value"]) {
            // differences.md row 5: such a value cannot be loaded, so it is never dumped.
            wide += 1;
            continue;
        }
        let mut objects = Vec::new();
        let root = value_from_record(&dump["value"], &mut objects, &mut HashMap::new());
        let loaded = Loaded { root: Some(root), objects };
        let expected = dump["text"].as_str().expect("every vector dump succeeded");
        match pyyaml::safe_dump(&loaded) {
            Ok(text) if text == expected => {}
            other => {
                failures.push(format!("{}\n  expected {expected:?}\n  got      {other:?}", dump["value"]))
            }
        }
    }
    assert!(wide < 20, "{wide} dumps hold integers beyond i64");
    let shown = failures.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
    assert!(failures.is_empty(), "{} of {} dumps differ:\n{shown}", failures.len(), dumps.len());
}

/// Every text 0.4.1's writer produced reads back to its value with `safe_load`, the settings
/// reader; then the value written again reads back the same (the settings round trip). A text
/// holding a date, binary data or a set reads there too, and `load`, which package runtimes and
/// Ruleset sources use, refuses it with a `ConstructorError` (differences.md row Y2).
///
/// A few texts never read back to the value written, in 0.4.1 either (a line break such as NEL
/// inside a quoted scalar folds to a space): they are listed in `reads_differently`, and the
/// loader still reads them as 0.4.1's loaders did (checked when #625 replaced the loader).
#[test]
fn files_0_4_1_wrote_load_back_and_round_trip() {
    let vectors = vectors();
    let listed: Vec<&str> =
        vectors["reads_differently"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    let mut differently = Vec::new();
    let (mut loaded_count, mut refused) = (0, 0);
    for dump in vectors["dumps"].as_array().unwrap() {
        let text = dump["text"].as_str().unwrap();
        if holds_wide_int(&dump["value"]) {
            continue;
        }
        if holds_refused_type(&dump["value"]) {
            let error = pyyaml::load(text, Loader::Pure, Hooks::default()).expect_err(text);
            assert_eq!(error.class_name(), "ConstructorError", "{text:?}");
            assert!(error.to_string().contains("quote the value to keep it as text"), "{error}");
            refused += 1;
        }
        let first = pyyaml::safe_load(text).unwrap_or_else(|error| panic!("{text:?}: {error}"));
        if value_record_root(&first) != dump["value"] {
            differently.push(text);
        }
        let again = pyyaml::safe_load(&pyyaml::safe_dump(&first).unwrap()).unwrap();
        assert_eq!(value_record_root(&first), value_record_root(&again), "{text:?}");
        loaded_count += 1;
    }
    assert!(loaded_count > 600 && refused == 42, "{loaded_count} read, {refused} refused by load");
    assert_eq!(differently, listed, "the texts that read back differently from the value written");
}

/// The overrides of Sylvia's bounded loaders give 0.4.1's values and refusals. Marks and their
/// wording are libyaml's now, so a YAML error compares by class, context and problem.
#[test]
fn loader_hooks_keep_their_outcomes() {
    let vectors = vectors();
    let cases = vectors["hooks"].as_array().unwrap();
    assert!(cases.len() >= 20);
    let loaders: [(&str, Loader, Hooks); 3] = [
        ("unique_keys", Loader::C, Hooks { flatten_mapping: Some(unique_keys_flatten), ..Hooks::default() }),
        ("text_keys", Loader::Pure, Hooks { construct_mapping: Some(text_keys_mapping), ..Hooks::default() }),
        (
            "node_count",
            Loader::Pure,
            Hooks { construct_document: Some(node_count_document), ..Hooks::default() },
        ),
    ];
    for case in cases {
        let text = case["text"].as_str().unwrap();
        for (name, loader, hooks) in &loaders {
            let expected = &case[*name];
            let refused_tag = ["!!timestamp", "!!binary", "!!set", "!!omap", "!!pairs"]
                .iter()
                .any(|tag| text.contains(tag));
            if refused_tag || expected.get("value").is_some_and(holds_refused_type) {
                let error = pyyaml::load(text, *loader, *hooks).expect_err(text);
                assert_eq!(error.class_name(), "ConstructorError", "{name} {text:?}");
                continue;
            }
            match pyyaml::load(text, *loader, *hooks) {
                Ok(loaded) => {
                    assert_eq!(json!({"value": value_record_root(&loaded)}), *expected, "{name} {text:?}")
                }
                // A refused type is refused before the override looks at the mapping, so a text
                // 0.4.1 refused for a repeated key in a set is now refused for the set.
                Err(error) if error.to_string().contains("quote the value to keep it as text") => {
                    assert!(expected.get("error").is_some(), "{name} {text:?}: 0.4.1 refused it too");
                }
                Err(error) => {
                    let actual = error_gist(&error_record(&error));
                    assert_eq!(actual, error_gist(&expected["error"]), "{name} {text:?}");
                }
            }
        }
    }
}

/// differences.md row 10: a date reached twice is written in full each time, where Python
/// anchored the one object. Sylvia no longer reads dates from YAML, so only a value built in code
/// can hold one.
#[test]
fn a_date_reached_twice_is_written_in_full() {
    let date = Value::Date(Date { year: 2026, month: 1, day: 1 });
    let objects =
        vec![Object::Dict(vec![(Value::Str("a".into()), date.clone()), (Value::Str("b".into()), date)])];
    let loaded = Loaded { root: Some(Value::Dict(ObjectId(0))), objects };
    assert_eq!(pyyaml::safe_dump(&loaded).unwrap(), "a: 2026-01-01\nb: 2026-01-01\n");
}

/// Marks name the stream they were read from.
#[test]
fn marks_name_their_stream() {
    let error = pyyaml::load_named("a: [1\n", "<byte string>", Loader::C, Hooks::default()).unwrap_err();
    assert!(error.to_string().contains("in \"<byte string>\", line 1"), "{error}");
}

/// Callers wrap these in their own errors and move graphs and values between tasks.
#[test]
fn errors_graphs_and_values_are_send_and_sync() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<YamlError>();
    send_sync::<pyyaml::Composed>();
    send_sync::<Loaded>();
}

/// differences.md rows 3 and 5: a lone surrogate escape and integers beyond the signed 64-bit
/// range are refused, through both loaders.
#[test]
fn lone_surrogates_and_wide_integers_are_refused() {
    for loader in [Loader::Pure, Loader::C] {
        // libyaml's scanner refuses the escape itself.
        let surrogate = pyyaml::load(r#"a: "\uD800""#, loader, Hooks::default()).unwrap_err();
        assert_eq!(surrogate.class_name(), "ScannerError", "{surrogate}");
        assert!(surrogate.to_string().contains("found invalid Unicode character escape code"), "{surrogate}");
        for text in
            ["a: 9223372036854775808\n", "a: -9223372036854775809\n", "a: !!int 99999999999999999999\n"]
        {
            let wide = pyyaml::load(text, loader, Hooks::default()).unwrap_err();
            assert_eq!(wide.to_string(), sylvia_base::pystr::INT_RANGE_MESSAGE, "{text:?}");
        }
        let edge = pyyaml::load("a: -9223372036854775808\n", loader, Hooks::default()).unwrap();
        assert_eq!(edge.to_json().unwrap(), json!({"a": i64::MIN}));
    }
}
