//! What the Builder turn and its tools share, as a leaf of the crate's import graph: the
//! tools' exported definitions (`builder_tool_specs.json`) and the domain-error conversion the turn
//! and the submit handler report with. The turn assembles the tools and the submit handler runs the
//! turn; both depend on this module, and it depends on neither.

use std::sync::OnceLock;
use sylvia_base::{json, CodedError, Json, JsonMap};
use sylvia_domain::error::DomainError;

/// `builder_tool_specs.json`'s `constant` definitions, read once.
fn specs() -> &'static JsonMap {
    static SPECS: OnceLock<JsonMap> = OnceLock::new();
    SPECS.get_or_init(|| match json::loads(include_str!("builder_tool_specs.json")) {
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

/// A domain error as the owner reports it: its rejection, or its uncaught class.
pub(crate) fn domain_coded(error: DomainError) -> CodedError {
    let class = error.python_class();
    error
        .rejection()
        .unwrap_or_else(|| CodedError::new("internal_error", error.message()).with_error_type(class))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each Builder tool's arguments are checked against its schema before the tool runs, and a
    /// schema the checker can't read would leave them unchecked.
    #[test]
    fn the_argument_check_reads_every_builder_schema() {
        let shared = sylvia_app::builder_tools::builder_tool_definitions()
            .iter()
            .chain(sylvia_app::builder_tools::interview_tool_definitions())
            .chain([
                sylvia_app::builder_tools::public_web_tool_definition(),
                sylvia_app::builder_tools::campaign_source_tool_definition(),
                sylvia_app::builder_tools::create_campaign_plan_draft_tool_definition(),
                sylvia_app::builder_tools::campaign_plan_tool_definition(),
            ]);
        for definition in specs().values().chain(shared) {
            let schema = definition["function"]["parameters"].as_object().expect("parameters");
            let properties = schema.get("properties").and_then(Json::as_object).cloned().unwrap_or_default();
            for value in [Json::Null, Json::from("a"), serde_json::json!([null])] {
                let arguments: JsonMap =
                    properties.keys().map(|name| (name.clone(), value.clone())).collect();
                assert!(
                    crate::tool_args::readable(&arguments, &definition["function"]["parameters"]),
                    "the checker can't read {}'s schema",
                    definition["function"]["name"]
                );
            }
        }
    }

    #[test]
    fn the_tools_without_arguments_agree_with_their_schemas() {
        for name in ["check_campaign_plan_draft", "check_ruleset_draft", "test_ruleset_draft"] {
            crate::tool_args::assert_agrees::<crate::tool_args::NoArguments>(definition(name));
        }
    }
}
