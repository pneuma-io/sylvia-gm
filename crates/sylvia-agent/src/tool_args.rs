//! A tool call's arguments checked against the tool's schema and parsed into a type where they
//! enter (`docs/architecture/tool-arguments.md`).
//!
//! Each tool declares a `#[derive(Deserialize)]` struct for its arguments and calls [`parse`]
//! once; the handler then reads fields, never the map. The text types here carry the checks
//! tools share, so a parsed value never needs checking again. A reply is a `#[derive(Serialize)]`
//! struct too, turned into its fields by [`fields`].
//!
//! A refusal names every wrong field in Claude Code's words ([`Refused::message`]): the schema's
//! issues from [`check_schema`], or the field a struct refused.

use crate::tool_reply::Reply;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::error::MechanicsValidationIssue;
use sylvia_domain::schema_admission::{validate_json_schema, validate_parameters};

/// Arguments a tool refused: one line per wrong field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    lines: Vec<String>,
}

impl Refused {
    /// `<tool> failed due to the following issue(s):` and one line per issue.
    pub(crate) fn message(&self, tool: &str) -> String {
        let noun = if self.lines.len() == 1 { "issue" } else { "issues" };
        format!("{tool} failed due to the following {noun}:\n{}", self.lines.join("\n"))
    }

    /// The tool's refusal: `{"success": false, "code": code, "error": <message>}`.
    pub(crate) fn reply(&self, tool: &str, code: &str) -> Reply {
        Reply::refused(vec![("code", code.into()), ("error", self.message(tool).into())])
    }
}

/// The arguments against the schema the model was shown, every issue at once. An optional
/// argument given as `null` counts as left out: it is removed from `arguments`, so the tool
/// never sees it; models send it for an argument they don't use. Words the checker doesn't read are left
/// to the tool: `default`, `pattern` and an `anyOf` other than the nullable form. So is a schema
/// the checker can't read, decided when the whole schema is read rather than when an argument
/// reaches the unreadable part (a Ruleset's participant schema can carry anything); a test reads
/// each fixed one.
pub(crate) fn check_schema(arguments: &mut JsonMap, schema: &Json) -> Result<(), Refused> {
    let checked = checked(schema);
    let Some(checked) = checked.as_object() else { return Ok(()) };
    let optional = |name: &str| {
        let declared =
            checked.get("properties").and_then(Json::as_object).is_some_and(|names| names.contains_key(name));
        let required = checked.get("required").and_then(Json::as_array);
        declared && !required.is_some_and(|names| names.iter().any(|item| item == name))
    };
    arguments.retain(|name, value| !(value.is_null() && optional(name)));
    if validate_json_schema(checked, "parameters").is_err() {
        return Ok(());
    }
    let Err(error) = validate_parameters(arguments, checked) else { return Ok(()) };
    match error.mechanics() {
        Some(details) => Err(Refused { lines: details.validation_issues.iter().map(issue_line).collect() }),
        None => Ok(()),
    }
}

/// The schema in the words the checker reads.
fn checked(schema: &Json) -> Json {
    let Some(words) = schema.as_object() else { return schema.clone() };
    let each = |value: &Json, read: fn(&Json) -> Json| match (value.as_object(), value.as_array()) {
        (Some(properties), _) => {
            properties.iter().map(|(name, schema)| (name.clone(), read(schema))).collect()
        }
        (_, Some(schemas)) => schemas.iter().map(read).collect(),
        _ => value.clone(),
    };
    words
        .iter()
        .filter_map(|(key, value)| match key.as_str() {
            "default" | "pattern" => None,
            "anyOf" => value
                .as_array()
                .and_then(|branches| nullable_form(branches))
                .filter(|_| !words.contains_key("type"))
                .map(|type_| ("type".to_owned(), type_)),
            "properties" | "allOf" | "oneOf" | "prefixItems" => Some((key.clone(), each(value, checked))),
            "items" | "if" | "then" | "else" | "not" | "contains" | "additionalProperties" => {
                Some((key.clone(), checked(value)))
            }
            _ => Some((key.clone(), value.clone())),
        })
        .collect()
}

/// `anyOf: [{"type": T}, {"type": "null"}]` as the checker's `"type": [T, "null"]`.
fn nullable_form(branches: &[Json]) -> Option<Json> {
    let [first, second] = branches else { return None };
    match (only_type(first)?, only_type(second)?) {
        ("null", "null") => None,
        (type_, "null") | ("null", type_) => Some(serde_json::json!([type_, "null"])),
        _ => None,
    }
}

/// The type of a schema that says only its type.
fn only_type(schema: &Json) -> Option<&str> {
    schema.as_object().filter(|schema| schema.len() == 1)?.get("type")?.as_str()
}

fn listed(values: &[String]) -> String {
    values.iter().map(|value| format!("`{value}`")).collect::<Vec<_>>().join(", ")
}

/// `1 item`, `2 items`.
fn counted(count: &str, noun: &str) -> String {
    if count == "1" {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// One issue in Claude Code's words.
fn issue_line(issue: &MechanicsValidationIssue) -> String {
    let path = &issue.path;
    let number =
        |value: &Option<serde_json::Number>| value.as_ref().map_or_else(String::new, ToString::to_string);
    let (minimum, maximum) = (number(&issue.minimum), number(&issue.maximum));
    match issue.kind.as_str() {
        "missing_required_field" => format!("The required parameter `{path}` is missing"),
        "unexpected_field" => format!("An unexpected parameter `{path}` was provided"),
        "wrong_type" => format!(
            "The parameter `{path}` type is expected as `{}` but provided as `{}`",
            issue.expected_type.as_deref().unwrap_or("another type"),
            issue.actual_type.as_deref().unwrap_or("another type"),
        ),
        "invalid_enum_value" => {
            format!("The parameter `{path}` must be one of {}", listed(&issue.allowed_values))
        }
        "below_minimum" => format!("The parameter `{path}` must be at least {minimum}"),
        "above_maximum" => format!("The parameter `{path}` must be at most {maximum}"),
        "string_too_short" => {
            format!("The parameter `{path}` must be at least {}", counted(&minimum, "character"))
        }
        "string_too_long" => {
            format!("The parameter `{path}` must be at most {}", counted(&maximum, "character"))
        }
        "too_few_items" => format!("The parameter `{path}` must have at least {}", counted(&minimum, "item")),
        "too_many_items" => format!("The parameter `{path}` must have at most {}", counted(&maximum, "item")),
        "duplicate_items" => format!("The parameter `{path}` must not repeat an item"),
        "too_few_matching_items" => {
            format!(
                "The parameter `{path}` must include at least {minimum} of {}",
                listed(&issue.allowed_values)
            )
        }
        _ => format!("The parameter `{path}` is invalid"),
    }
}

/// The arguments as `T`. A refused field is named in the schema check's words, or with the rule
/// `T` adds ("must not be blank"); serde's own text never reaches the model. This reads serde's
/// wording of a missing, unknown or wrongly typed field, so if serde rewords one, the unit test
/// `a_refused_field_is_named_and_serde_text_never_reaches_the_model` fails first; until then a
/// field is still named, as "is invalid".
pub(crate) fn parse<T: DeserializeOwned>(arguments: &JsonMap) -> Result<T, Refused> {
    serde_path_to_error::deserialize(arguments).map_err(|error| {
        let path = error.path().to_string();
        let text = error.inner().to_string();
        let within = |name: &str| if path == "." { name.to_owned() } else { format!("{path}.{name}") };
        let line = if let Some(rule) = text.strip_prefix(RULE) {
            format!("The parameter `{path}` {rule}")
        } else if let Some(name) = quoted_after(&text, "missing field `") {
            format!("The required parameter `{}` is missing", within(name))
        } else if text.starts_with("unknown field `") {
            format!("An unexpected parameter `{path}` was provided")
        } else if let Some((provided, expected)) = wrong_type(&text) {
            format!("The parameter `{path}` type is expected as `{expected}` but provided as `{provided}`")
        } else {
            format!("The parameter `{path}` is invalid")
        };
        Refused { lines: vec![line] }
    })
}

/// The name in backticks after `prefix`.
fn quoted_after<'t>(text: &'t str, prefix: &str) -> Option<&'t str> {
    text.strip_prefix(prefix)?.split('`').next()
}

/// serde's `invalid type: <provided>, expected <expected>` in JSON type names.
fn wrong_type(text: &str) -> Option<(&'static str, &'static str)> {
    let (provided, expected) = text.strip_prefix("invalid type: ")?.split_once(", expected ")?;
    let provided = match provided.split([' ', '`']).next()? {
        "integer" => "integer",
        "floating" => "number",
        "string" => "string",
        "boolean" => "boolean",
        "null" | "unit" => "null",
        "sequence" => "array",
        "map" => "object",
        _ => return None,
    };
    let expected = if expected.contains("string") {
        "string"
    } else if ["i64", "u64", "i32", "u32", "usize", "integer"].iter().any(|kind| expected.contains(kind)) {
        "integer"
    } else if expected.contains("f64") || expected.contains("f32") {
        "number"
    } else if expected.contains("boolean") {
        "boolean"
    } else if expected.contains("sequence") {
        "array"
    } else if expected.contains("map") || expected.starts_with("struct") {
        "object"
    } else {
        return None;
    };
    Some((provided, expected))
}

/// The prefix of a field rule's error, which [`parse`] reads back.
const RULE: &str = "rule: ";

fn rule<E: serde::de::Error>(text: &str) -> E {
    E::custom(format!("{RULE}{text}"))
}

/// A reply struct's fields, in declaration order. `T` serializes to an object.
pub(crate) fn fields<T: Serialize>(reply: &T) -> JsonMap {
    serde_json::to_value(reply)
        .and_then(serde_json::from_value)
        .expect("a tool reply serializes to a JSON object")
}

/// The arguments of a tool that takes none.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoArguments {}

/// Text that is not empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonEmpty(pub(crate) String);

impl<'de> Deserialize<'de> for NonEmpty {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Err(rule("must not be empty"));
        }
        Ok(Self(text))
    }
}

/// Text that is not only whitespace. The value keeps its whitespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonBlank(pub(crate) String);

impl<'de> Deserialize<'de> for NonBlank {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if sylvia_base::text::strip(&text).is_empty() {
            return Err(rule("must not be blank"));
        }
        Ok(Self(text))
    }
}

/// A list with at least one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OneOrMore<T>(pub(crate) Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OneOrMore<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let items = Vec::deserialize(deserializer)?;
        if items.is_empty() {
            return Err(rule("must not be empty"));
        }
        Ok(Self(items))
    }
}

/// For `#[serde(deserialize_with = "nullable")]` on an `Option` field: the field must be
/// present, and `null` reads as `None`. Without it serde reads a missing `Option` field as
/// `None` too.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

/// Whether the checker reads `schema` for these arguments; for the test over fixed schemas.
#[cfg(test)]
pub(crate) fn readable(schema: &Json) -> bool {
    validate_json_schema(checked(schema).as_object().expect("an object schema"), "parameters").is_ok()
}

/// For each typed tool's test: `T` and the tool's schema agree on arguments generated from the
/// schema. Whatever the schema refuses, `T` refuses too, so a caller without the schema check is
/// no looser; whatever it passes, `T` takes, or refuses with a rule that names the field.
#[cfg(test)]
pub(crate) fn assert_agrees<T: DeserializeOwned>(definition: &Json) {
    let parameters = &definition["function"]["parameters"];
    let schema = parameters.as_object().expect("a tool definition with parameters");
    let properties = schema.get("properties").and_then(Json::as_object).cloned().unwrap_or_default();
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .collect();
    let mut values: Vec<Json> = serde_json::json!([
        null, true, false, 0, 1, -1, 5, 1.5, 64, "", " ", "a", "ruleset", [], ["a"], [1], [""], {}, {"a": 1},
        "0000000000000000000000000000000000000000000000000000000000000000",
    ])
    .as_array()
    .cloned()
    .unwrap_or_default();
    for property in properties.values() {
        values.extend(property.get("enum").and_then(Json::as_array).into_iter().flatten().cloned());
    }
    let base: JsonMap = required
        .iter()
        .map(|name| {
            let first = values.iter().find(|value| {
                let one: JsonMap = [((*name).to_owned(), (*value).clone())].into_iter().collect();
                check_schema(&mut one.clone(), parameters).map_or_else(
                    |refused| !refused.lines.iter().any(|line| line.contains(&format!("`{name}`"))),
                    |()| true,
                )
            });
            ((*name).to_owned(), first.cloned().unwrap_or(Json::Null))
        })
        .collect();
    let mut cases = vec![JsonMap::new(), base.clone()];
    for name in properties.keys() {
        for value in &values {
            let mut case = base.clone();
            case.insert(name.clone(), value.clone());
            cases.push(case);
        }
        let mut without = base.clone();
        without.shift_remove(name);
        cases.push(without);
    }
    let mut extra = base;
    extra.insert("unexpected".into(), Json::from(1));
    cases.push(extra);
    for case in cases {
        let mut given = case.clone();
        match check_schema(&mut given, parameters) {
            Err(_) => {
                assert!(parse::<T>(&case).is_err(), "the struct takes {case:?}, which the schema refuses")
            }
            Ok(()) => {
                if let Err(refused) = parse::<T>(&given) {
                    assert!(
                        refused.lines.iter().all(|line| !line.ends_with("is invalid")),
                        "the struct refuses {case:?}, which the schema passes, without a rule: {refused:?}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Example {
        name: NonBlank,
        #[serde(deserialize_with = "nullable")]
        parent: Option<NonEmpty>,
        #[serde(default)]
        limit: Option<i64>,
    }

    fn example(value: serde_json::Value) -> Result<Example, Refused> {
        parse(value.as_object().expect("an object"))
    }

    #[test]
    fn arguments_parse_into_their_type_or_are_refused() {
        assert_eq!(
            example(json!({"name": " a ", "parent": null})).unwrap(),
            Example { name: NonBlank(" a ".into()), parent: None, limit: None }
        );
        assert_eq!(example(json!({"name": "a", "parent": "p", "limit": 3})).unwrap().limit, Some(3));
        for refused in [
            json!({"name": "a"}),
            json!({"name": "  ", "parent": null}),
            json!({"name": "a", "parent": ""}),
            json!({"name": "a", "parent": null, "other": 1}),
            json!({"name": "a", "parent": null, "limit": 3.0}),
            json!({"name": "a", "parent": null, "limit": true}),
            json!({"name": 5, "parent": null}),
        ] {
            assert!(example(refused.clone()).is_err(), "{refused} parsed");
        }
    }

    /// Whether the checker can read a schema is decided from the whole schema, nested parts
    /// included, not from the arguments that happen to arrive; words it leaves to the tool are
    /// dropped at any depth.
    #[test]
    fn a_schema_is_read_whole_before_any_argument_is_checked() {
        let unreadable = json!({"type": "object", "properties": {
            "a": {"type": "string"},
            "b": {"type": "object", "properties": {"c": {"type": "string", "oneOf": [{"type": "string"}]}}},
        }});
        assert!(!readable(&unreadable));
        for arguments in [json!({"a": 5}), json!({"a": 5, "b": {"c": 1}})] {
            let mut arguments = arguments.as_object().unwrap().clone();
            assert!(check_schema(&mut arguments, &unreadable).is_ok(), "{arguments:?}");
        }
        let nested = json!({"type": "object", "properties": {"b": {"type": "object",
            "additionalProperties": {"type": "string", "pattern": "^x$", "default": "x"}}}});
        assert!(readable(&nested));
        let mut arguments = json!({"b": {"c": 1}}).as_object().unwrap().clone();
        let refused = check_schema(&mut arguments, &nested).unwrap_err();
        assert_eq!(refused.lines.len(), 1, "{refused:?}");
    }

    /// The first test to fail if serde rewords the messages [`parse`] reads.
    #[test]
    fn a_refused_field_is_named_and_serde_text_never_reaches_the_model() {
        let line = |value: serde_json::Value| example(value).unwrap_err().lines.join("\n");
        assert_eq!(line(json!({"name": " ", "parent": null})), "The parameter `name` must not be blank");
        assert_eq!(
            line(json!({"name": 5, "parent": null})),
            "The parameter `name` type is expected as `string` but provided as `integer`"
        );
        assert_eq!(
            line(json!({"name": "a", "parent": null, "limit": 1.5})),
            "The parameter `limit` type is expected as `integer` but provided as `number`"
        );
        assert_eq!(line(json!({"name": "a"})), "The required parameter `parent` is missing");
        assert_eq!(
            line(json!({"name": "a", "parent": null, "other": 1})),
            "An unexpected parameter `other` was provided"
        );
    }

    #[test]
    fn schema_issues_are_listed_in_claude_codes_words() {
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["action", "path"],
            "properties": {
                "action": {"type": "string", "enum": ["list", "read"]},
                "path": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 8},
                "pages": {"type": "array", "maxItems": 1, "items": {"type": "string", "minLength": 1}},
            },
        });
        let arguments = json!({"action": "write", "limit": "5", "extra": 1, "pages": ["", "b"]});
        let refused = check_schema(&mut arguments.as_object().unwrap().clone(), &schema).unwrap_err();
        assert_eq!(
            refused.message("inspect"),
            "inspect failed due to the following issues:\n\
             The parameter `action` must be one of `list`, `read`\n\
             An unexpected parameter `extra` was provided\n\
             The parameter `limit` type is expected as `integer` but provided as `string`\n\
             The parameter `pages` must have at most 1 item\n\
             The parameter `pages[0]` must be at least 1 character\n\
             The required parameter `path` is missing"
        );
    }
}
