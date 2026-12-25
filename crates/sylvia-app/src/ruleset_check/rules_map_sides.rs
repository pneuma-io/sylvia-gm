//! The rule about the sides a map shows (`sides`): the rule it names exists and needs no input.
//! The map falls back to what is saved when that rule can't run, so nothing else would tell the
//! author.

use super::finding::finding;
use super::PACKAGE_RECORD_PATH;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;

const INVALID: &str = "map_sides_invalid";
const SIDES: &str = "sides";

/// The rule that works out a map's sides, as its source declares it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSides {
    /// A tool of the runtime that needs no input.
    pub rule: String,
    /// The value it sets that lists the player characters' side.
    pub ally: String,
    /// The value it sets that lists those against them.
    pub hostile: String,
}

/// What a map's source declares under `sides`, when it declares any.
pub fn declared_sides(source: &Json) -> Option<&Json> {
    let field = source.get("fields")?.get(SIDES)?;
    (field["kind"] == "literal").then(|| &field["value"])
}

/// The findings about every map that names a rule for its sides.
pub(super) fn map_sides(
    id: &str,
    manifest: &PackageManifest,
    runtime_tools: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let Some(declared) = declared_sides(&source) else { continue };
        let what = match serde_json::from_value::<MapSides>(declared.clone()) {
            Err(error) => format!("can't be read: {error}"),
            Ok(sides) => match cannot_run(runtime_tools, &sides.rule, None) {
                None => continue,
                Some(why) => format!("name the rule '{}', which {why}", sides.rule),
            },
        };
        found.push(finding(
            INVALID,
            id,
            PACKAGE_RECORD_PATH,
            Some(format!("$.ui_surfaces[{index}].source.fields.{SIDES}.value")),
            format!("panel '{}': its sides {what}", surface.identity),
            "Give rule (a tool of the runtime that needs no input), and ally and hostile (the values it sets that \
             list the creatures of each side).",
        ));
    }
    found
}

/// Why the owner can't run `rule` with no input but `given`: the runtime doesn't have it, it lacks
/// that input, or it needs another.
pub(super) fn cannot_run(runtime_tools: &[(&str, &Data)], rule: &str, given: Option<&str>) -> Option<String> {
    let Some((_, tool)) = runtime_tools.iter().find(|(name, _)| *name == rule) else {
        return Some("the runtime doesn't have".into());
    };
    let named = |parameter: &Data| match parameter.get_str("name") {
        Some(Data::Str(name)) => Some(name.clone()),
        _ => None,
    };
    let parameters = match tool.get_str("parameters") {
        Some(Data::List(parameters)) => parameters.as_slice(),
        _ => &[],
    };
    if let Some(given) = given {
        if !parameters.iter().any(|parameter| named(parameter).as_deref() == Some(given)) {
            return Some(format!("has no input '{given}'"));
        }
    }
    let needed = parameters.iter().find_map(|parameter| {
        let optional = matches!(parameter.get_str("required"), Some(Data::Bool(false)))
            || parameter.get_str("default").is_some();
        named(parameter).filter(|name| !optional && Some(name.as_str()) != given)
    });
    needed.map(|input| format!("needs the input '{input}'"))
}
