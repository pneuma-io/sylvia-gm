//! The runtime's tools, as the rules look them up.

use sylvia_base::yaml::Data;

/// The runtime's tools, by name, each parameter ID replaced by its pooled descriptor.
pub(super) fn runtime_tools(resolved: &Data) -> Vec<(String, &Data)> {
    match resolved.get_str("tools") {
        Some(Data::Dict(tools)) => tools
            .iter()
            .filter_map(|(name, tool)| match name {
                Data::Str(name) => Some((name.clone(), tool)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The tool of the runtime named `name`.
pub(super) fn runtime_tool<'a>(runtime: &[(String, &'a Data)], name: &str) -> Option<&'a Data> {
    runtime.iter().find(|(known, _)| known == name).map(|(_, tool)| *tool)
}
