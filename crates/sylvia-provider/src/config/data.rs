//! Settings values ([`Data`]) and JSON (#628): reading JSON into settings values, the JSON text
//! the settings file stores, the JSON the owner replies with, and the type names settings
//! messages use.

use super::ConfigFailure;
use sylvia_base::pyjson::float_repr;
use sylvia_base::pystr::INT_RANGE_MESSAGE;
use sylvia_base::pyyaml::Data;
use sylvia_base::{Json, JsonMap};

/// The type name configuration messages use for a value (`list`, `dict`, `str`, `NoneType`...),
/// as Sylvia's settings errors have always worded it.
pub(crate) fn type_name(value: &Data) -> &'static str {
    match value {
        Data::None => "NoneType",
        Data::Bool(_) => "bool",
        Data::Int(_) => "int",
        Data::Float(_) => "float",
        Data::Str(_) => "str",
        Data::Bytes(_) => "bytes",
        Data::Date(_) => "date",
        Data::DateTime(_) => "datetime",
        Data::Tuple(_) => "tuple",
        Data::List(_) => "list",
        Data::Dict(_) => "dict",
        Data::Set(_) => "set",
    }
}

/// A float's shortest text (`inf`, `nan`, `1e+16`, ...).
fn float_text(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    float_repr(value)
}

/// A settings value as the JSON text the settings file stores (separators `", "` and `": "`,
/// non-ASCII escaped unless `ensure_ascii` is false, `NaN` and `Infinity` allowed). A value JSON
/// cannot hold is refused.
pub(crate) fn json_dumps(value: &Data, ensure_ascii: bool) -> Result<String, ConfigFailure> {
    let mut out = String::new();
    write_json(value, ensure_ascii, &mut out)?;
    Ok(out)
}

fn json_string(text: &str, ensure_ascii: bool) -> String {
    let options = sylvia_base::pyjson::Dump::DEFAULT.ascii(ensure_ascii);
    sylvia_base::pyjson::dumps(&Json::String(text.to_owned()), options)
}

fn json_float(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        float_repr(value)
    }
}

fn write_json(value: &Data, ensure_ascii: bool, out: &mut String) -> Result<(), ConfigFailure> {
    match value {
        Data::None => out.push_str("null"),
        Data::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Data::Int(number) => out.push_str(&number.to_string()),
        Data::Float(number) => out.push_str(&json_float(*number)),
        Data::Str(text) => out.push_str(&json_string(text, ensure_ascii)),
        Data::List(items) | Data::Tuple(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_json(item, ensure_ascii, out)?;
            }
            out.push(']');
        }
        Data::Dict(pairs) => {
            out.push('{');
            for (index, (key, item)) in pairs.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                let key_text = match key {
                    Data::Str(text) => text.clone(),
                    Data::Float(number) => json_float(*number),
                    Data::Bool(flag) => if *flag { "true" } else { "false" }.into(),
                    Data::Int(number) => number.to_string(),
                    Data::None => "null".into(),
                    other => {
                        return Err(ConfigFailure::python(
                            "TypeError",
                            format!("keys must be str, int, float, bool or None, not {}", type_name(other)),
                        ))
                    }
                };
                out.push_str(&json_string(&key_text, ensure_ascii));
                out.push_str(": ");
                write_json(item, ensure_ascii, out)?;
            }
            out.push('}');
        }
        other => {
            return Err(ConfigFailure::python(
                "TypeError",
                format!("Object of type {} is not JSON serializable", type_name(other)),
            ))
        }
    }
    Ok(())
}

/// A JSON value as a settings value: integers stay integers, and an integer beyond 64 bits is
/// refused.
pub fn from_json(value: &Json) -> Result<Data, ConfigFailure> {
    Ok(match value {
        Json::Null => Data::None,
        Json::Bool(flag) => Data::Bool(*flag),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(int), _) if !number.is_f64() => Data::Int(int),
            (None, _) if number.is_u64() => {
                return Err(ConfigFailure::python("ValueError", INT_RANGE_MESSAGE))
            }
            (_, Some(float)) => Data::Float(float),
            _ => return Err(ConfigFailure::python("ValueError", INT_RANGE_MESSAGE)),
        },
        Json::String(text) => Data::Str(text.clone()),
        Json::Array(items) => Data::List(items.iter().map(from_json).collect::<Result<_, _>>()?),
        Json::Object(map) => Data::Dict(
            map.iter()
                .map(|(key, item)| Ok((Data::Str(key.clone()), from_json(item)?)))
                .collect::<Result<_, _>>()?,
        ),
    })
}

/// A JSON value from a dict whose keys and values are all text, for callers that need one.
pub(crate) fn text_map_json(pairs: &[(String, String)]) -> Json {
    let mut map = JsonMap::new();
    for (key, value) in pairs {
        map.insert(key.clone(), Json::String(value.clone()));
    }
    Json::Object(map)
}

/// A settings mapping's key as reply text, as 0.4.1's replies wrote it: text as it is, digits, a
/// float's shortest text, `True`/`False`, `None`, and a date or date and time in ISO form. (YAML
/// 1.1 reads a key such as `on` as a boolean, so this keeps saved settings projecting the same.)
/// A list or mapping key, which settings never hold, is its JSON.
fn key_text(key: &Data) -> String {
    match key {
        Data::Str(text) => text.clone(),
        Data::Int(number) => number.to_string(),
        Data::Float(number) => float_text(*number),
        Data::Bool(flag) => if *flag { "True" } else { "False" }.into(),
        Data::None => "None".into(),
        Data::Date(date) => date.isoformat(),
        Data::DateTime(datetime) => datetime.isoformat_with(' '),
        other => reply_json(other).map(|json| json.to_string()).unwrap_or_default(),
    }
}

/// A settings value as the JSON the owner replies with: keys as [`key_text`], sets as lists sorted
/// by their compact sorted JSON, tuples as lists; a value JSON cannot hold, or a float that is not
/// finite, is refused.
pub fn reply_json(value: &Data) -> Result<Json, ConfigFailure> {
    Ok(match value {
        Data::None => Json::Null,
        Data::Bool(flag) => Json::Bool(*flag),
        Data::Int(number) => Json::from(*number),
        Data::Float(number) => serde_json::Number::from_f64(*number).map(Json::Number).ok_or_else(|| {
            ConfigFailure::python(
                "ValueError",
                format!("Out of range float values are not JSON compliant: {}", float_text(*number)),
            )
        })?,
        Data::Str(text) => Json::String(text.clone()),
        Data::List(items) | Data::Tuple(items) => {
            Json::Array(items.iter().map(reply_json).collect::<Result<_, _>>()?)
        }
        Data::Set(items) => {
            let mut projected = items.iter().map(reply_json).collect::<Result<Vec<_>, _>>()?;
            let key = |item: &Json| sylvia_base::pyjson::dumps(item, sylvia_base::pyjson::Dump::CANONICAL);
            projected.sort_by_key(key);
            Json::Array(projected)
        }
        Data::Dict(pairs) => {
            let mut map = JsonMap::new();
            for (key, item) in pairs {
                map.insert(key_text(key), reply_json(item)?);
            }
            Json::Object(map)
        }
        other => {
            return Err(ConfigFailure::python(
                "TypeError",
                format!("Owner projection type is not JSON-compatible: {}", type_name(other)),
            ))
        }
    })
}
