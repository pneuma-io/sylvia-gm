//! What the Builder turn and its tools share, as a leaf of the crate's import graph (#635): the
//! tools' exported definitions (`builder_tool_specs.json`) and the domain-error conversion the turn
//! and the submit handler report with. The turn assembles the tools and the submit handler runs the
//! turn; both depend on this module, and it depends on neither.

use std::sync::OnceLock;
use sylvia_base::{pyjson, CodedError, Json, JsonMap};
use sylvia_domain::error::DomainError;

/// `builder_tool_specs.json`'s `constant` definitions, read once.
fn specs() -> &'static JsonMap {
    static SPECS: OnceLock<JsonMap> = OnceLock::new();
    SPECS.get_or_init(|| match pyjson::loads(include_str!("builder_tool_specs.json")) {
        Ok(Json::Object(mut specs)) => match specs.shift_remove("constant") {
            Some(Json::Object(constant)) => constant,
            _ => panic!("builder_tool_specs.json has no constant definitions"),
        },
        _ => panic!("builder_tool_specs.json is exported JSON"),
    })
}

pub(super) fn definition(name: &str) -> &'static Json {
    specs().get(name).unwrap_or_else(|| panic!("no exported definition for {name}"))
}

/// A Builder tool's exported definition (`builder_tool_specs.json`), for the modules that port
/// its handler.
pub(crate) fn exported_definition(name: &str) -> &'static Json {
    definition(name)
}

/// A domain error as the owner reports it: its rejection, or Python's uncaught class.
pub(crate) fn domain_coded(error: DomainError) -> CodedError {
    let class = error.python_class();
    error
        .rejection()
        .unwrap_or_else(|| CodedError::new("internal_error", error.message()).with_error_type(class))
}
