//! The `definitions` section: definition tables, their schemas and rows, and the lookups
//! into them.

use crate::error::EngineResult;
use crate::ruleset::pydata::{
    self, contains, in_list, in_str_set, keys_except, number_lt, repr, sorted, sorted_repr, to_str, truthy,
    unhashable,
};
use sylvia_base::pyyaml::Data;

use super::common::*;

/// `_definition_table(definitions, path)`.
fn definition_table(definitions: &[(Data, Data)], path: &str) -> Option<Vec<(Data, Data)>> {
    let mut parts = path.split('.');
    if parts.next() != Some("definitions") || !path.contains('.') {
        return None;
    }
    let mut current = Data::Dict(definitions.to_vec());
    for part in parts {
        let next = match &current {
            Data::Dict(_) => current.get_str(part).cloned()?,
            _ => return None,
        };
        current = next;
    }
    match current {
        Data::Dict(pairs) => Some(pairs),
        _ => None,
    }
}

const DEFINITION_SCHEMA_FIELDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "minimum",
    "maximum",
    "minLength",
    "uniqueItems",
];
const DEFINITION_SCHEMA_TYPES: &[&str] =
    &["string", "integer", "number", "boolean", "object", "array", "null"];

/// `_schema_value_matches(value, expected)`.
fn schema_value_matches(value: &Data, expected: Option<&Data>) -> bool {
    let Some(Data::Str(expected)) = expected else { return false };
    match expected.as_str() {
        "string" => matches!(value, Data::Str(_)),
        "integer" => matches!(value, Data::Int(_)),
        "number" => matches!(value, Data::Int(_) | Data::Float(_)),
        "boolean" => matches!(value, Data::Bool(_)),
        "object" => matches!(value, Data::Dict(_)),
        "array" => pydata::is_sequence(value),
        "null" => matches!(value, Data::None),
        _ => false,
    }
}

fn is_plain_number(value: Option<&Data>) -> bool {
    matches!(value, Some(Data::Int(_) | Data::Float(_)))
}

/// `_validate_definition_schema(schema, label=label)`.
pub(super) fn validate_definition_schema(schema: &[(Data, Data)], label: &str) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    let as_data = Data::Dict(schema.to_vec());
    let unknown = keys_except(schema, DEFINITION_SCHEMA_FIELDS);
    if !unknown.is_empty() {
        errors.push(format!("{label} contains unsupported field '{}'", to_str(&sorted(&unknown)?[0])));
    }
    let expected = as_data.get_str("type");
    if !in_str_set(expected.unwrap_or(&Data::None), DEFINITION_SCHEMA_TYPES)? {
        errors.push(format!("{label} has an invalid type"));
        return Ok(errors);
    }
    let expected_text = text(expected).expect("a valid type is text");
    let mut object_only: Vec<&str> = ["additionalProperties", "properties", "required"]
        .into_iter()
        .filter(|name| contains(schema, name))
        .collect();
    object_only.sort_unstable();
    if expected_text != "object" && !object_only.is_empty() {
        errors.push(format!("{label} field '{}' is not valid for type '{expected_text}'", object_only[0]));
    }
    if expected_text != "array" && contains(schema, "items") {
        errors.push(format!("{label} field 'items' is not valid for type '{expected_text}'"));
    }
    if contains(schema, "uniqueItems")
        && (expected_text != "array" || !matches!(as_data.get_str("uniqueItems"), Some(Data::Bool(_))))
    {
        errors.push(format!("{label} uniqueItems requires an array and a boolean"));
    }
    if let Some(enum_value) = as_data.get_str("enum").filter(|v| !matches!(v, Data::None)) {
        let invalid = match enum_value {
            Data::List(items) => {
                let mut reprs: Vec<String> = items.iter().map(repr).collect();
                reprs.sort_unstable();
                reprs.dedup();
                items.is_empty()
                    || items.iter().any(|value| !schema_value_matches(value, expected))
                    || reprs.len() != items.len()
            }
            _ => true,
        };
        if invalid {
            errors.push(format!("{label} has an invalid enum"));
        }
    }
    let minimum = as_data.get_str("minimum");
    let maximum = as_data.get_str("maximum");
    for (bound_name, bound) in [("minimum", minimum), ("maximum", maximum)] {
        if contains(schema, bound_name)
            && (!matches!(expected_text, "integer" | "number") || !is_plain_number(bound))
        {
            errors.push(format!("{label} has an invalid {bound_name}"));
        }
    }
    if let (Some(low), Some(high)) = (minimum, maximum) {
        if is_plain_number(Some(low)) && is_plain_number(Some(high)) && number_lt(high, low) {
            errors.push(format!("{label} minimum exceeds maximum"));
        }
    }
    if contains(schema, "minLength")
        && (expected_text != "string"
            || !matches!(as_data.get_str("minLength"), Some(Data::Int(n)) if *n >= 0))
    {
        errors.push(format!("{label} has an invalid minimum length"));
    }
    if expected_text == "object" {
        let empty = Data::Dict(Vec::new());
        let Data::Dict(properties) = as_data.get_str("properties").unwrap_or(&empty) else {
            errors.push(format!("{label} properties are invalid"));
            return Ok(errors);
        };
        let no_required = Data::List(Vec::new());
        let required_ok = match as_data.get_str("required").unwrap_or(&no_required) {
            Data::List(items) => {
                let texts: Option<Vec<&str>> = items.iter().map(|item| text(Some(item))).collect();
                texts.is_some_and(|texts| {
                    let mut unique = texts.clone();
                    unique.sort_unstable();
                    unique.dedup();
                    unique.len() == texts.len() && texts.iter().all(|name| contains(properties, name))
                })
            }
            _ => false,
        };
        if !required_ok {
            errors.push(format!("{label} required fields are invalid"));
        }
        if !matches!(as_data.get_str("additionalProperties").unwrap_or(&Data::Bool(true)), Data::Bool(_)) {
            errors.push(format!("{label} additionalProperties must be a boolean"));
        }
        for (name, child) in properties {
            match (name, child) {
                (Data::Str(name), Data::Dict(child)) => {
                    errors.extend(validate_definition_schema(child, &format!("{label}.{name}"))?);
                }
                _ => errors.push(format!("{label} property schemas are invalid")),
            }
        }
    } else if expected_text == "array" {
        match as_data.get_str("items") {
            Some(Data::Dict(items)) => {
                errors.extend(validate_definition_schema(items, &format!("{label}.items"))?)
            }
            _ => errors.push(format!("{label} has invalid array items schema")),
        }
    }
    Ok(errors)
}

/// `==` as `item == previous` evaluates it: a float compares by value (NaN unequal).
fn plain_eq(a: &Data, b: &Data) -> bool {
    match (a, b) {
        (Data::Float(x), Data::Float(y)) => x == y,
        _ => pydata::py_eq(a, b),
    }
}

/// `_validate_definition_value(value, schema, label=label)`.
fn validate_definition_value(value: &Data, schema: &Data, label: &str) -> EngineResult<Errors> {
    let expected = schema.get_str("type");
    if !schema_value_matches(value, expected) {
        return Ok(vec![format!("{label} has invalid type")]);
    }
    let mut errors = Errors::new();
    if let Some(Data::List(choices)) = schema.get_str("enum") {
        if !in_list(value, choices) {
            errors.push(format!("{label} is outside its enum"));
        }
    }
    let value_is_number = matches!(value, Data::Int(_) | Data::Float(_));
    if let Some(minimum) = schema.get_str("minimum").filter(|m| is_plain_number(Some(m))) {
        if value_is_number && number_lt(value, minimum) {
            errors.push(format!("{label} is below its minimum"));
        }
    }
    if let Some(maximum) = schema.get_str("maximum").filter(|m| is_plain_number(Some(m))) {
        if value_is_number && number_lt(maximum, value) {
            errors.push(format!("{label} is above its maximum"));
        }
    }
    if let (Some(minimum), Data::Str(text)) = (schema.get_str("minLength"), value) {
        let length = i64::try_from(text.chars().count()).expect("length fits");
        let short = match minimum {
            Data::Int(n) => length < *n,
            Data::Bool(flag) => length < i64::from(*flag),
            _ => false,
        };
        if short {
            errors.push(format!("{label} is shorter than its minimum length"));
        }
    }
    let expected_text = text(expected).unwrap_or("");
    if expected_text == "object" {
        if let Data::Dict(value_pairs) = value {
            let empty = Data::Dict(Vec::new());
            let no_required = Data::List(Vec::new());
            if let (Data::Dict(properties), Data::List(required)) = (
                schema.get_str("properties").unwrap_or(&empty),
                schema.get_str("required").unwrap_or(&no_required),
            ) {
                let mut missing = Vec::new();
                for name in required {
                    if let Some(error) = unhashable(name) {
                        return Err(error);
                    }
                    if !value_pairs.iter().any(|(key, _)| sylvia_base::pyyaml::data_key_eq(key, name)) {
                        missing.push(name.clone());
                    }
                }
                if let Some(first) = missing.first() {
                    errors.push(format!("{label} is missing required field '{}'", to_str(first)));
                }
                if matches!(schema.get_str("additionalProperties"), Some(Data::Bool(false))) {
                    let extra: Vec<Data> = value_pairs
                        .iter()
                        .filter(|(key, _)| {
                            !properties.iter().any(|(name, _)| sylvia_base::pyyaml::data_key_eq(name, key))
                        })
                        .map(|(key, _)| key.clone())
                        .collect();
                    let extra = sorted(&extra)?;
                    if let Some(first) = extra.first() {
                        errors.push(format!("{label} contains undeclared field '{}'", to_str(first)));
                    }
                }
                for (name, child_value) in value_pairs {
                    let child = properties
                        .iter()
                        .find(|(key, _)| sylvia_base::pyyaml::data_key_eq(key, name))
                        .map(|(_, child)| child);
                    if let Some(child @ Data::Dict(_)) = child {
                        errors.extend(validate_definition_value(
                            child_value,
                            child,
                            &format!("{label}.{}", to_str(name)),
                        )?);
                    }
                }
            }
        }
    } else if expected_text == "array" && pydata::is_sequence(value) {
        let items = match value {
            Data::List(items) | Data::Tuple(items) => items,
            _ => unreachable!(),
        };
        if matches!(schema.get_str("uniqueItems"), Some(Data::Bool(true)))
            && items
                .iter()
                .enumerate()
                .any(|(index, item)| items[..index].iter().any(|previous| plain_eq(item, previous)))
        {
            errors.push(format!("{label} items must be unique"));
        }
        if let Some(item_schema @ Data::Dict(_)) = schema.get_str("items") {
            for (index, item) in items.iter().enumerate() {
                errors.extend(validate_definition_value(item, item_schema, &format!("{label}[{index}]"))?);
            }
        }
    }
    Ok(errors)
}

fn is_discriminated(schema: &[(Data, Data)]) -> bool {
    contains(schema, "discriminator") || contains(schema, "variants")
}

/// `_validate_definition_row_schema(schema, label=label)`.
fn validate_definition_row_schema(schema: &[(Data, Data)], label: &str) -> EngineResult<Errors> {
    let as_data = Data::Dict(schema.to_vec());
    if !is_discriminated(schema) {
        let mut errors = validate_definition_schema(schema, label)?;
        if !matches!(as_data.get_str("type"), Some(Data::Str(t)) if t == "object") {
            errors.push(format!("{label} must describe object rows"));
        }
        if !matches!(as_data.get_str("additionalProperties"), Some(Data::Bool(false))) {
            errors.push(format!("{label} must set additionalProperties to false"));
        }
        return Ok(errors);
    }
    let mut errors = Errors::new();
    let unknown = keys_except(schema, &["discriminator", "variants"]);
    if !unknown.is_empty() {
        errors.push(format!("{label} contains unsupported field '{}'", to_str(&sorted(&unknown)?[0])));
    }
    if !text(as_data.get_str("discriminator")).is_some_and(is_identifier) {
        errors.push(format!("{label} has an invalid discriminator"));
    }
    let Some(Data::Dict(variants)) = as_data.get_str("variants").filter(|v| truthy(v)) else {
        errors.push(format!("{label} has invalid variants"));
        return Ok(errors);
    };
    for (name, variant_schema) in variants {
        let variant_label = format!("{label} variant {}", repr(name));
        let (Data::Str(variant_name), Data::Dict(variant)) = (name, variant_schema) else {
            errors.push(format!("{label} has invalid variants"));
            continue;
        };
        if variant_name.is_empty() {
            errors.push(format!("{label} has invalid variants"));
            continue;
        }
        errors.extend(validate_definition_schema(variant, &variant_label)?);
        if !matches!(variant_schema.get_str("type"), Some(Data::Str(t)) if t == "object") {
            errors.push(format!("{variant_label} must describe an object payload"));
        }
        if !matches!(variant_schema.get_str("additionalProperties"), Some(Data::Bool(false))) {
            errors.push(format!("{variant_label} must set additionalProperties to false"));
        }
    }
    Ok(errors)
}

/// `_validate_definition_row(row, schema, label=label)`.
fn validate_definition_row(row: &Data, schema: &[(Data, Data)], label: &str) -> EngineResult<Errors> {
    let schema_data = Data::Dict(schema.to_vec());
    if !is_discriminated(schema) {
        return validate_definition_value(row, &schema_data, label);
    }
    let Data::Dict(row_pairs) = row else {
        return Ok(vec![format!("{label} has invalid type")]);
    };
    let (Some(Data::Str(discriminator)), Some(Data::Dict(variants))) =
        (schema_data.get_str("discriminator"), schema_data.get_str("variants"))
    else {
        return Ok(Vec::new());
    };
    let Some(selected) = row.get_str(discriminator) else {
        return Ok(vec![format!("{label} is missing discriminator '{discriminator}'")]);
    };
    let variant = match selected {
        Data::Str(name) => variants.iter().find(|(key, _)| matches!(key, Data::Str(k) if k == name)),
        _ => None,
    };
    let Some((_, variant_schema)) = variant else {
        return Ok(vec![format!("{label} selects undeclared variant {}", repr(selected))]);
    };
    if !matches!(variant_schema, Data::Dict(_)) {
        return Ok(Vec::new());
    }
    let payload: Vec<(Data, Data)> = row_pairs
        .iter()
        .filter(|(key, _)| !matches!(key, Data::Str(k) if k == discriminator))
        .cloned()
        .collect();
    validate_definition_value(&Data::Dict(payload), variant_schema, label)
}

/// `_validate_definition_row_schemas(definitions, schemas)`.
pub(super) fn validate_definition_row_schemas(
    definitions: &[(Data, Data)],
    schemas: &[(Data, Data)],
) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    for (table_path, schema) in schemas {
        let label = format!("Definition table '{}' schema", to_str(table_path));
        let Some(path) = text(Some(table_path)).filter(|path| path.starts_with("definitions.")) else {
            errors.push("Definition row schema paths must start with 'definitions.'".into());
            continue;
        };
        let Data::Dict(schema_pairs) = schema else {
            errors.push(format!("{label} must be a mapping"));
            continue;
        };
        let schema_errors = validate_definition_row_schema(schema_pairs, &label)?;
        let failed = !schema_errors.is_empty();
        errors.extend(schema_errors);
        let Some(table) = definition_table(definitions, path) else {
            errors.push(format!("{label} targets a missing table"));
            continue;
        };
        if failed {
            continue;
        }
        for (key, row) in &table {
            errors.extend(validate_definition_row(
                row,
                schema_pairs,
                &format!("Definition table '{path}' row {}", repr(key)),
            )?);
        }
    }
    Ok(errors)
}

/// `_validate_definition_lookups(owners, definitions, definition_row_schemas)`.
pub(super) fn validate_definition_lookups(
    owners: &[(String, Data, Data)],
    definitions: &[(Data, Data)],
    row_schemas: &[(Data, Data)],
) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    let allowed = ["table", "key", "default", "required", "exact_selector"];
    for (owner_label, tool_def, effects) in owners {
        let parameters_value = tool_def.get_str("parameters").cloned().unwrap_or(Data::List(Vec::new()));
        let mut parameters: Vec<(Data, Data)> = Vec::new();
        for parameter in iterate(&parameters_value)? {
            if let Data::Dict(_) = parameter {
                if let Some(name @ Data::Str(_)) = parameter.get_str("name").cloned() {
                    match parameters.iter_mut().find(|(key, _)| sylvia_base::pyyaml::data_key_eq(key, &name))
                    {
                        Some((_, slot)) => *slot = parameter.clone(),
                        None => parameters.push((name, parameter.clone())),
                    }
                }
            }
        }
        let mut found = Vec::new();
        iter_effects(effects, &mut found);
        for effect in found {
            let Some(body @ Data::Dict(body_pairs)) = effect.get_str("table_lookup") else { continue };
            let location = format!("{owner_label}: table_lookup");
            let unknown = keys_except(body_pairs, &allowed);
            if !unknown.is_empty() {
                errors.push(format!("{location} has unsupported fields: {}", sorted_repr(&unknown)?));
            }
            let store_as = effect.get_str("store_as").cloned().unwrap_or(Data::Str("_table_result".into()));
            if !text(Some(&store_as)).is_some_and(is_private_identifier) {
                errors.push(format!("{location} store_as must be a private context identifier"));
            }
            let required = body.get_str("required").cloned().unwrap_or(Data::Bool(false));
            let exact_selector = body.get_str("exact_selector").cloned().unwrap_or(Data::Bool(false));
            let Data::Bool(required) = required else {
                errors.push(format!("{location} required must be a boolean"));
                continue;
            };
            let Data::Bool(exact_selector) = exact_selector else {
                errors.push(format!("{location} exact_selector must be a boolean"));
                continue;
            };
            if required && contains(body_pairs, "default") {
                errors.push(format!("{location} cannot combine required with default"));
            }
            if exact_selector && !required {
                errors.push(format!("{location} exact_selector requires required: true"));
            }
            let table_path = body.get_str("table").cloned().unwrap_or(Data::None);
            let table = text(Some(&table_path)).and_then(|path| definition_table(definitions, path));
            if required && table.is_none() {
                errors.push(format!("{location} required table '{}' does not exist", to_str(&table_path)));
            }
            let (true, Some(table)) = (exact_selector, table) else { continue };
            let Data::Str(path) = &table_path else { continue };
            let row_schema = row_schemas.iter().find(|(key, _)| matches!(key, Data::Str(k) if k == path));
            if !matches!(row_schema, Some((_, Data::Dict(_)))) {
                errors.push(format!("{location} exact selector requires a definition row schema"));
            }
            let selector_name = body.get_str("key").cloned().unwrap_or(Data::None);
            if let Some(error) = unhashable(&selector_name) {
                return Err(error);
            }
            let selector = parameters
                .iter()
                .find(|(key, _)| sylvia_base::pyyaml::data_key_eq(key, &selector_name))
                .map(|(_, p)| p);
            let selector_ok = matches!(selector_name, Data::Str(_))
                && selector.is_some_and(|selector| {
                    matches!(selector.get_str("type"), Some(Data::Str(t)) if t == "enum")
                        && matches!(
                            selector.get_str("required").unwrap_or(&Data::Bool(true)),
                            Data::Bool(true)
                        )
                });
            if !selector_ok {
                errors.push(format!("{location} exact selector must name a required enum parameter"));
                continue;
            }
            let enum_values = selector.and_then(|s| s.get_str("enum_values"));
            let values: Option<Vec<&str>> = match enum_values {
                Some(Data::List(items)) if !items.is_empty() => {
                    items.iter().map(|item| text(Some(item))).collect()
                }
                _ => None,
            };
            let unique = values.as_ref().is_some_and(|values| {
                let mut copy = values.clone();
                copy.sort_unstable();
                copy.dedup();
                copy.len() == values.len()
            });
            let Some(values) = values.filter(|_| unique) else {
                errors.push(format!("{location} selector enum values must be unique strings"));
                continue;
            };
            let same_keys = values
                .iter()
                .all(|value| table.iter().any(|(key, _)| matches!(key, Data::Str(k) if k == value)))
                && table.iter().all(|(key, _)| matches!(key, Data::Str(k) if values.contains(&k.as_str())));
            if !same_keys {
                errors.push(format!("{location} selector enum must exactly match table keys"));
            }
            for (key, row) in &table {
                if !matches!(row, Data::Dict(_)) {
                    errors.push(format!("{location} row {} must be a mapping", repr(key)));
                }
            }
        }
    }
    Ok(errors)
}
