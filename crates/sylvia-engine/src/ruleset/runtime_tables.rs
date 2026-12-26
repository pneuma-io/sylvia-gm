//! A Ruleset runtime's loading step: the tool and procedure tables a package runtime is
//! checked against.
//!
//! The tables keep whatever values the Ruleset holds (there is no validation here), so the
//! fields are the loaded [`Data`] as is.

use super::data_ops::{self, declared};
use super::parameter_declarations::resolve_parameter_declarations;
use super::schema_validator::validate_parameter_declarations;
use crate::error::{EngineError, EngineResult};
use sylvia_base::yaml::Data;

/// One declared tool parameter, its fields as authored.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolParameter {
    pub name: Data,
    pub kind: Data,
    pub resolve: Data,
    pub required: Data,
    pub default: Data,
    pub enum_values: Data,
    pub description: Data,
    pub minimum: Data,
    pub maximum: Data,
    pub items: Data,
    pub min_items: Data,
    pub max_items: Data,
    pub unique_items: Data,
    pub from_state: Data,
}

/// The key a tool declares its [`ToolDef::failed_values`] under.
pub const FAILED_VALUES: &str = "failed_values";

/// The key a tool declares its [`ToolDef::works_out`] under.
pub const WORKS_OUT: &str = "works_out";

/// The names a tool's `works_out` gives, with the expression each is worked out from, in order.
pub fn worked_out(tool: &Data) -> Vec<(&str, &str)> {
    tool.get_str(WORKS_OUT).map(named_values).unwrap_or_default()
}

/// [`worked_out`] from the declaration itself ([`ToolDef::works_out`]).
pub fn named_values(works_out: &Data) -> Vec<(&str, &str)> {
    let Data::List(entries) = works_out else { return Vec::new() };
    entries
        .iter()
        .filter_map(|entry| match (entry.get_str("name"), entry.get_str("value")) {
            (Some(Data::Str(name)), Some(Data::Str(value))) => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub name: Data,
    pub description: Data,
    pub parameters: Vec<ToolParameter>,
    pub pre_conditions: Data,
    pub effects: Data,
    pub narrative: Data,
    pub metadata: Data,
    pub range: Data,
    /// Named values worked out from the inputs before the pre-conditions, which they, the cost and
    /// the effects read.
    pub works_out: Data,
    /// What a run the player or GM decided pays (`resources.rs`); `None` when it pays nothing.
    pub spends: Data,
    /// `refuse` when a value the tool can't work out refuses the whole run
    /// (`exec/failed_values.rs`); `None` when that value is empty and the run goes on.
    pub failed_values: Data,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcedureDef {
    pub name: Data,
    pub trigger: Data,
    pub description: Data,
    pub condition: Data,
    pub steps: Data,
    pub narrative: Data,
}

/// The loaded tables, in the Ruleset's order.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeTables {
    /// The resolved Ruleset data.
    pub ruleset: Vec<(Data, Data)>,
    pub tools: Vec<(Data, ToolDef)>,
    pub procedures: Vec<(Data, ProcedureDef)>,
    /// Tools whose first effect is a literal-false `require`.
    pub permanently_refused: Vec<Data>,
}

impl RuntimeTables {
    /// One top-level section of the resolved Ruleset data.
    pub fn section(&self, key: &str) -> Option<&Data> {
        self.ruleset
            .iter()
            .find(|(name, _)| matches!(name, Data::Str(text) if text == key))
            .map(|(_, value)| value)
    }

    /// The `tools` section's definitions as authored, in order; none when it isn't a mapping.
    pub fn authored_tools(&self) -> &[(Data, Data)] {
        self.section("tools").and_then(Data::as_dict).unwrap_or_default()
    }

    pub fn tool(&self, name: &str) -> Option<&ToolDef> {
        self.tools
            .iter()
            .find(|(key, _)| matches!(key, Data::Str(text) if text == name))
            .map(|(_, tool)| tool)
    }
}

/// The key's value (`default` when absent), or `default_when_falsy` when that is falsy.
fn get_or(map: &Data, key: &str, default: Data) -> Data {
    match map.get_str(key) {
        Some(value) if declared(value) => value.clone(),
        _ => default,
    }
}

fn get(map: &Data, key: &str, default: Data) -> Data {
    map.get_str(key).cloned().unwrap_or(default)
}

/// The dicts among a `parameters` list's items (an absent or falsy value is an empty list).
/// A mapping iterates its keys and text its characters, neither of which is a dict; anything
/// else is not iterable.
fn parameter_items(value: &Data) -> EngineResult<Vec<&Data>> {
    match value {
        Data::List(items) | Data::Tuple(items) | Data::Set(items) => {
            Ok(items.iter().filter(|item| matches!(item, Data::Dict(_))).collect())
        }
        Data::Dict(_) | Data::Str(_) | Data::Bytes(_) => Ok(Vec::new()),
        other => {
            Err(EngineError::type_error(format!("'{}' object is not iterable", data_ops::type_name(other))))
        }
    }
}

/// Builds the tables: a `ValueError` with the declaration errors joined by `"; "`, or what
/// building the tables raises.
pub fn load_runtime_tables(data: &[(Data, Data)]) -> EngineResult<RuntimeTables> {
    let declaration_errors = validate_parameter_declarations(data)?;
    if !declaration_errors.is_empty() {
        return Err(EngineError::value(declaration_errors.join("; ")));
    }
    let ruleset = resolve_parameter_declarations(data).map_err(|error| EngineError::value(error.message))?;
    tables_of_resolved(ruleset)
}

/// The tables of Ruleset data whose parameter declarations are already checked and resolved:
/// the `ruleset` of tables [`load_runtime_tables`] built.
pub fn tables_of_resolved(ruleset: Vec<(Data, Data)>) -> EngineResult<RuntimeTables> {
    let root = Data::Dict(ruleset);
    let mut tools = Vec::new();
    if let Some(Data::Dict(raw_tools)) = root.get_str("tools") {
        for (name, definition) in raw_tools {
            if !matches!(definition, Data::Dict(_)) {
                continue;
            }
            let mut parameters = Vec::new();
            for parameter in parameter_items(&get_or(definition, "parameters", Data::List(Vec::new())))? {
                parameters.push(ToolParameter {
                    name: get(parameter, "name", Data::Str(String::new())),
                    kind: get(parameter, "type", Data::Str("string".into())),
                    resolve: get(parameter, "resolve", Data::None),
                    required: get(parameter, "required", Data::Bool(true)),
                    default: get(parameter, "default", Data::None),
                    enum_values: get(parameter, "enum_values", Data::None),
                    description: get(parameter, "description", Data::None),
                    minimum: get(parameter, "minimum", Data::None),
                    maximum: get(parameter, "maximum", Data::None),
                    items: get(parameter, "items", Data::None),
                    min_items: get(parameter, "min_items", Data::None),
                    max_items: get(parameter, "max_items", Data::None),
                    unique_items: get(parameter, "unique_items", Data::None),
                    from_state: get(parameter, "from_state", Data::None),
                });
            }
            let tool = ToolDef {
                name: name.clone(),
                description: get(definition, "description", Data::Str(String::new())),
                parameters,
                pre_conditions: get_or(definition, "pre_conditions", Data::List(Vec::new())),
                effects: get_or(definition, "effects", Data::List(Vec::new())),
                narrative: get_or(definition, "narrative", Data::Dict(Vec::new())),
                metadata: get_or(definition, "metadata", Data::Dict(Vec::new())),
                range: get(definition, "range", Data::None),
                works_out: get(definition, WORKS_OUT, Data::None),
                spends: get(definition, "spends", Data::None),
                failed_values: get(definition, FAILED_VALUES, Data::None),
            };
            // A later duplicate key replaces the earlier tool in place, as a dict assignment does.
            match tools
                .iter_mut()
                .find(|(key, _): &&mut (Data, ToolDef)| sylvia_base::yaml::data_key_eq(key, name))
            {
                Some(slot) => slot.1 = tool,
                None => tools.push((name.clone(), tool)),
            }
        }
    }
    let mut permanently_refused = Vec::new();
    for (name, tool) in &tools {
        if refused_from_the_start(&tool.effects)? {
            permanently_refused.push(name.clone());
        }
    }
    let mut procedures = Vec::new();
    if let Some(Data::Dict(raw_procedures)) = root.get_str("procedures") {
        for (name, definition) in raw_procedures {
            if !matches!(definition, Data::Dict(_)) {
                continue;
            }
            procedures.push((
                name.clone(),
                ProcedureDef {
                    name: name.clone(),
                    trigger: get(definition, "trigger", Data::Str(String::new())),
                    description: get(definition, "description", Data::Str(String::new())),
                    condition: get(definition, "condition", Data::None),
                    steps: get_or(definition, "steps", Data::List(Vec::new())),
                    narrative: get_or(definition, "narrative", Data::Dict(Vec::new())),
                },
            ));
        }
    }
    let Data::Dict(ruleset) = root else { unreachable!("built as a mapping above") };
    Ok(RuntimeTables { ruleset, tools, procedures, permanently_refused })
}

/// Whether the tool's first effect is a `require` whose condition is `false` or `"false"`.
fn refused_from_the_start(effects: &Data) -> EngineResult<bool> {
    if !declared(effects) {
        return Ok(false);
    }
    let first = match effects {
        Data::List(items) | Data::Tuple(items) => &items[0],
        Data::Dict(_) => return Err(EngineError::of(crate::error::ErrorKind::KeyError, "0")),
        Data::Str(_) => {
            return Err(EngineError::of(
                crate::error::ErrorKind::AttributeError,
                "'str' object has no attribute 'get'",
            ))
        }
        other => {
            return Err(EngineError::type_error(format!(
                "'{}' object is not subscriptable",
                data_ops::type_name(other)
            )))
        }
    };
    let Data::Dict(_) = first else {
        return Err(EngineError::of(
            crate::error::ErrorKind::AttributeError,
            format!("'{}' object has no attribute 'get'", data_ops::type_name(first)),
        ));
    };
    let Some(require @ Data::Dict(_)) = first.get_str("require") else {
        return Ok(false);
    };
    Ok(match require.get_str("condition") {
        Some(Data::Bool(false)) => true,
        Some(condition) => condition == &Data::Str("false".into()),
        None => false,
    })
}
