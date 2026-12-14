//! Tool specs, toolsets, and their model-facing JSON.

use super::super::frozen_type_name;
use super::super::mode::AgentMode;
use crate::tool_args;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;
use std::sync::Arc;
use sylvia_base::CodedError;
use sylvia_base::{CodedResult, Json, JsonMap};

/// A tool's handler. An `Err` is the handler's failure text; the registry reports it as a tool
/// execution error.
pub type ToolHandler = Arc<dyn Fn(&JsonMap) -> Result<Json, String> + Send + Sync>;

/// `precondition`: whether the tool is available now.
pub type Precondition = Arc<dyn Fn() -> bool + Send + Sync>;

/// A soft check of a result; it only logs.
pub type ResultValidator = Arc<dyn Fn(&JsonMap) -> bool + Send + Sync>;

pub struct ToolsetName;

impl ToolsetName {
    pub const DM_TOOLS: &'static str = "dm_tools";
    pub const CAMPAIGN_TOOLS: &'static str = "campaign_tools";
    pub const BUILDER_TOOLS: &'static str = "builder_tools";
    pub const INTERVIEW_TOOLS: &'static str = "interview_tools";
    pub const COMMON_TOOLS: &'static str = "common_tools";
}

pub fn resolve_mode_toolsets(mode: AgentMode) -> &'static [&'static str] {
    match mode {
        AgentMode::DmSession => &[ToolsetName::DM_TOOLS, ToolsetName::CAMPAIGN_TOOLS],
        AgentMode::BuilderFreeform => &[ToolsetName::BUILDER_TOOLS, ToolsetName::INTERVIEW_TOOLS],
        AgentMode::BuilderInterview => &[ToolsetName::INTERVIEW_TOOLS],
    }
}

/// `runtime._types.ToolParameter`, as far as tool specs use it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolParameter {
    pub name: String,
    pub type_: String,
    pub required: bool,
    pub default: Json,
    pub enum_values: Json,
    pub description: Json,
}

/// `ToolSpec`: a registered tool, its schema, handler and metadata.
#[derive(Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: Json,
    pub parameters: Vec<ToolParameter>,
    pub handler: ToolHandler,
    pub toolsets: BTreeSet<&'static str>,
    pub precondition: Option<Precondition>,
    pub metadata: JsonMap,
    pub result_validator: Option<ResultValidator>,
    pub parameters_schema: Option<Json>,
}

impl std::fmt::Debug for ToolSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolSpec")
            .field("name", &self.name)
            .field("toolsets", &self.toolsets)
            .finish_non_exhaustive()
    }
}

fn key_error(key: &str) -> CodedError {
    CodedError::rejected(format!("'{key}'")).with_error_type("KeyError")
}

fn no_get(value: &Json) -> CodedError {
    CodedError::rejected(format!("'{}' object has no attribute 'get'", plain_type_name(value)))
        .with_error_type("AttributeError")
}

/// `type(value).__name__` for plain (not frozen) JSON.
fn plain_type_name(value: &Json) -> &'static str {
    match value {
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
        other => frozen_type_name(other),
    }
}

/// `mapping[key]` or `default`, refusing a non-mapping.
fn get_or<'a>(mapping: &'a Json, key: &str, default: &'a Json) -> CodedResult<&'a Json> {
    match mapping {
        Json::Object(map) => Ok(map.get(key).unwrap_or(default)),
        other => Err(no_get(other)),
    }
}

/// A JSON Schema type as a tool parameter type; a list or object is refused as unhashable.
fn tool_param_type(json_type: &Json) -> CodedResult<String> {
    if matches!(json_type, Json::Array(_) | Json::Object(_)) {
        return Err(CodedError::rejected(format!("unhashable type: '{}'", plain_type_name(json_type)))
            .with_error_type("TypeError"));
    }
    Ok(match json_type.as_str() {
        Some(kind @ ("string" | "integer" | "number" | "boolean" | "array" | "object")) => kind.to_owned(),
        _ => "string".to_owned(),
    })
}

impl ToolSpec {
    /// `ToolSpec.from_openai_schema(definition, handler=..., toolsets=...)`: the full model schema
    /// kept beside the parameter descriptors.
    pub fn from_openai_schema(
        definition: &Json,
        handler: ToolHandler,
        toolsets: &[&'static str],
    ) -> CodedResult<Self> {
        let function = match definition {
            Json::Object(map) => map.get("function").ok_or_else(|| key_error("function"))?,
            _ => {
                return Err(CodedError::rejected("list indices must be integers or slices, not str")
                    .with_error_type("TypeError"))
            }
        };
        let Json::Object(function_map) = function else { return Err(no_get(function)) };
        let name = function_map.get("name").ok_or_else(|| key_error("name"))?;
        let description = function_map.get("description").cloned().unwrap_or_else(|| Json::from(""));
        let default_schema = serde_json::json!({"type": "object", "properties": {}});
        let schema = function_map.get("parameters").unwrap_or(&default_schema).clone();
        let empty = Json::Object(JsonMap::new());
        let properties = get_or(&schema, "properties", &empty)?.clone();
        let empty_list = Json::Array(Vec::new());
        let required: Vec<Json> = match get_or(&schema, "required", &empty_list)? {
            Json::Array(items) => items.clone(),
            Json::Object(map) => map.keys().map(|key| Json::from(key.as_str())).collect(),
            Json::String(text) => text.chars().map(|c| Json::from(c.to_string())).collect(),
            other => {
                return Err(CodedError::rejected(format!(
                    "'{}' object is not iterable",
                    plain_type_name(other)
                ))
                .with_error_type("TypeError"))
            }
        };
        let mut parameters = Vec::new();
        let Json::Object(properties) = properties else { return Err(no_get(&properties)) };
        for (parameter, parameter_schema) in &properties {
            let string = Json::from("string");
            let type_ = tool_param_type(get_or(parameter_schema, "type", &string)?)?;
            parameters.push(ToolParameter {
                name: parameter.clone(),
                type_,
                required: required.iter().any(|item| item.as_str() == Some(parameter.as_str())),
                default: get_or(parameter_schema, "default", &Json::Null)?.clone(),
                enum_values: get_or(parameter_schema, "enum", &Json::Null)?.clone(),
                description: get_or(parameter_schema, "description", &Json::from(""))?.clone(),
            });
        }
        Ok(Self {
            name: name
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| sylvia_domain::json_read::python_text(name)),
            description,
            parameters,
            handler,
            toolsets: toolsets.iter().copied().collect(),
            precondition: None,
            metadata: JsonMap::new(),
            result_validator: None,
            parameters_schema: Some(schema),
        })
    }

    /// The tool's arguments are checked against its schema first, and refused with its own `code`
    /// in Claude Code's words (`docs/architecture/tool-arguments.md`). The handler gets the
    /// arguments as checked, without an optional argument given as `null`. A tool opts in once its
    /// schema says what it really takes.
    pub fn refusing_arguments_as(mut self, code: &'static str) -> Self {
        let Some(schema) = self.parameters_schema.clone() else { return self };
        let (name, handler) = (self.name.clone(), Arc::clone(&self.handler));
        self.handler = Arc::new(move |params: &JsonMap| {
            let mut given = params.clone();
            match tool_args::check_schema(&mut given, &schema) {
                Ok(()) => handler(&given),
                Err(refused) => Ok(refused.reply(&name, code).into()),
            }
        });
        self
    }

    /// A tool whose handler takes its arguments as `T`. Arguments that fit neither the schema
    /// nor `T` are refused with `code`, in the same words (`docs/architecture/tool-arguments.md`).
    pub(crate) fn typed<T: DeserializeOwned>(
        definition: &Json,
        toolsets: &[&'static str],
        code: &'static str,
        run: impl Fn(T) -> Result<Json, String> + Send + Sync + 'static,
    ) -> CodedResult<Self> {
        let name = definition["function"]["name"].as_str().unwrap_or_default().to_owned();
        let handler: ToolHandler = Arc::new(move |params: &JsonMap| match tool_args::parse(params) {
            Ok(arguments) => run(arguments),
            Err(refused) => Ok(refused.reply(&name, code).into()),
        });
        Ok(Self::from_openai_schema(definition, handler, toolsets)?.refusing_arguments_as(code))
    }
}

fn parameter_schema(parameter: &ToolParameter) -> Json {
    let mut schema = JsonMap::new();
    schema.insert("type".into(), Json::from(parameter.type_.as_str()));
    let description = if sylvia_domain::json_read::is_set(&parameter.description) {
        parameter.description.clone()
    } else {
        Json::from("")
    };
    schema.insert("description".into(), description);
    if parameter.type_ == "array" {
        schema.insert("items".into(), serde_json::json!({"type": "string"}));
    }
    if sylvia_domain::json_read::is_set(&parameter.enum_values) {
        schema.insert("enum".into(), parameter.enum_values.clone());
    }
    Json::Object(schema)
}

/// `tool_spec_to_openai(spec)`: the OpenAI function-calling definition.
pub fn tool_spec_to_openai(spec: &ToolSpec) -> Json {
    let parameters = match &spec.parameters_schema {
        Some(schema) => schema.clone(),
        None => {
            let mut properties = JsonMap::new();
            let mut required = Vec::new();
            for parameter in &spec.parameters {
                properties.insert(parameter.name.clone(), parameter_schema(parameter));
                if parameter.required && parameter.default.is_null() {
                    required.push(Json::from(parameter.name.as_str()));
                }
            }
            serde_json::json!({"type": "object", "properties": properties, "required": required})
        }
    };
    serde_json::json!({
        "type": "function",
        "function": {"name": spec.name, "description": spec.description, "parameters": parameters},
    })
}
