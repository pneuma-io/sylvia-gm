//! The process environment, and the `SYLVIA_GM_` overrides read from it:
//! `SYLVIA_GM_PROVIDERS__OPENCODE_GO__API_KEY` sets `providers.opencode_go.api_key`.
//!
//! Names are matched without regard to case on Windows, where a later duplicate of a name
//! replaces an earlier one, and exactly elsewhere.

use super::data::from_json;
use super::ConfigFailure;
use sylvia_base::text::{self, IntParseError};
use sylvia_base::yaml::{data_key_eq, Data};

/// The process environment at one moment.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// Names and values in the order the system gives them; upper-case names on Windows. A value
    /// that is not UTF-8 is `None`, refused when read (differences row 3).
    vars: Vec<(String, Option<String>)>,
    case_insensitive: bool,
}

impl Environment {
    /// The current process environment.
    pub fn current() -> Self {
        let vars = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok())))
            .collect();
        Self::from_vars(vars, cfg!(windows))
    }

    /// A snapshot from given variables, with Windows (`case_insensitive`) or POSIX naming.
    pub fn from_vars(vars: Vec<(String, Option<String>)>, case_insensitive: bool) -> Self {
        if !case_insensitive {
            return Self { vars, case_insensitive };
        }
        let mut environment = Self { vars: Vec::new(), case_insensitive };
        for (name, value) in vars {
            environment.set(&name, value);
        }
        environment
    }

    /// Text values only, POSIX naming: for tests.
    pub fn of(pairs: &[(&str, &str)]) -> Self {
        Self::from_vars(pairs.iter().map(|(k, v)| ((*k).to_owned(), Some((*v).to_owned()))).collect(), false)
    }

    /// The value of `name`, if it is set.
    pub fn get(&self, name: &str) -> Option<Result<&str, ConfigFailure>> {
        let name = self.name(name);
        self.vars
            .iter()
            .find(|(existing, _)| *existing == name)
            .map(|(_, value)| value.as_deref().ok_or_else(surrogate_refusal))
    }

    /// This snapshot with `pairs` set, replacing a variable of the same name.
    #[must_use]
    pub fn with(mut self, pairs: &[(&str, &str)]) -> Self {
        for (name, value) in pairs {
            self.set(name, Some((*value).to_owned()));
        }
        self
    }

    /// Every variable, in order.
    pub fn items(&self) -> impl Iterator<Item = (&str, Result<&str, ConfigFailure>)> {
        self.vars.iter().map(|(name, value)| (name.as_str(), value.as_deref().ok_or_else(surrogate_refusal)))
    }

    fn name(&self, name: &str) -> String {
        if self.case_insensitive {
            text::upper(name)
        } else {
            name.to_owned()
        }
    }

    fn set(&mut self, name: &str, value: Option<String>) {
        let name = self.name(name);
        match self.vars.iter_mut().find(|(existing, _)| *existing == name) {
            Some(slot) => slot.1 = value,
            None => self.vars.push((name, value)),
        }
    }
}

fn surrogate_refusal() -> ConfigFailure {
    ConfigFailure::NotUtf8Environment("an environment value is not valid UTF-8 (differences.md row 3)".into())
}

/// `config` with every variable named `prefix` + `A__B__C` set at the lower-cased path
/// `a.b.c`, creating or replacing mappings on the way.
pub fn apply_env_overrides(config: &Data, env: &Environment, prefix: &str) -> Result<Data, ConfigFailure> {
    let mut result = config.clone();
    for (name, value) in env.items() {
        let Some(path) = name.strip_prefix(prefix) else { continue };
        let value = value?;
        if path.is_empty() {
            continue;
        }
        let key_parts: Vec<String> = path.split("__").map(str::to_lowercase).collect();
        let parsed = coerce_value(value, &result, &key_parts)?;
        set_nested(&mut result, &key_parts, parsed);
    }
    Ok(result)
}

/// An override's value: JSON for one that looks like an array or object, else read as the
/// type of the value already at the path (text when there is none).
fn coerce_value(env_value: &str, config: &Data, key_parts: &[String]) -> Result<Data, ConfigFailure> {
    let stripped = text::strip(env_value);
    if stripped.starts_with('[') || stripped.starts_with('{') {
        if let Some(parsed) = json_loads(env_value)? {
            return Ok(parsed);
        }
    }
    let existing = key_parts.iter().try_fold(config, |at, part| at.get_str(part));
    match existing {
        Some(Data::Bool(_)) => {
            Ok(Data::Bool(matches!(env_value.to_lowercase().as_str(), "true" | "1" | "yes")))
        }
        Some(Data::Int(_)) => match text::parse_int(env_value) {
            Ok(number) => Ok(Data::Int(number)),
            Err(IntParseError::OutOfRange { .. }) => {
                Err(ConfigFailure::Invalid(text::INT_RANGE_MESSAGE.into()))
            }
            Err(IntParseError::Invalid(error)) => Err(ConfigFailure::Invalid(error.message)),
        },
        Some(Data::Float(_)) => text::parse_float(env_value)
            .map(Data::Float)
            .map_err(|error| ConfigFailure::Invalid(error.message)),
        _ => Ok(Data::Str(env_value.to_owned())),
    }
}

/// `text` as JSON, `None` when it is not JSON (the override then stays text). JSON Sylvia cannot
/// hold (integers beyond 64 bits, `NaN`, `Infinity`, floats beyond range: differences rows 1 and
/// 2) is refused, never read as text.
fn json_loads(text: &str) -> Result<Option<Data>, ConfigFailure> {
    match sylvia_base::json::loads(text) {
        Ok(value) => from_json(&value).map(Some),
        Err(error) => {
            let message = error.to_string();
            if message.contains("outside the supported 64-bit range")
                || message.contains("number out of range")
                || has_non_finite_literal(text)
            {
                Err(ConfigFailure::Invalid(format!("{message} (differences.md rows 1 and 2)")))
            } else {
                Ok(None)
            }
        }
    }
}

/// Whether `NaN`, `Infinity` or `-Infinity` appears outside a string.
fn has_non_finite_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index += 1;
            }
            b'N' if text[index..].starts_with("NaN") => return true,
            b'I' if text[index..].starts_with("Infinity") => return true,
            _ => index += 1,
        }
    }
    false
}

/// Set `value` at `key_parts` in `target`, a mapping, creating mappings on the way and replacing
/// anything else there.
fn set_nested(target: &mut Data, key_parts: &[String], value: Data) {
    let (last, parents) = key_parts.split_last().expect("at least one part");
    let mut current = target;
    for part in parents {
        current = entry(current, part);
        if current.as_dict().is_none() {
            *current = Data::Dict(Vec::new());
        }
    }
    *entry(current, last) = value;
}

/// The value under `key` in `mapping`, added as `None` at the end when missing.
fn entry<'a>(mapping: &'a mut Data, key: &str) -> &'a mut Data {
    let pairs = mapping.as_dict_mut().expect("a mapping at every level");
    let key = Data::Str(key.to_owned());
    let index = match pairs.iter().position(|(existing, _)| data_key_eq(existing, &key)) {
        Some(index) => index,
        None => {
            pairs.push((key, Data::None));
            pairs.len() - 1
        }
    };
    &mut pairs[index].1
}
