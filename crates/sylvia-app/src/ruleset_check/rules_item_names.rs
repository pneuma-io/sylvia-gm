//! The rule about the names a panel gives carried items (`item_names`): the panel fills one
//! `{count}` with how many are carried and shows everything else as it is written, so any other
//! brace would reach the player.

use super::finding::finding;
use super::PACKAGE_RECORD_PATH;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;

const PLACEHOLDER: &str = "item_name_placeholder";
/// The field of a panel's data that holds its item names, by item id.
const ITEM_NAMES: &str = "item_names";
/// The place in an item's name the panel fills.
pub(super) const COUNT: &str = "{count}";

/// The findings about every item name the package's panels declare.
pub(super) fn placeholders(id: &str, manifest: &PackageManifest) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let Some(source) = &surface.source else { continue };
        let mut names = Vec::new();
        declared(&Json::from(source.clone()), &format!("$.ui_surfaces[{index}].source"), &mut names);
        for (path, item, name) in names {
            // One count is filled; a brace left after that is another placeholder or a broken one.
            if name.replacen(COUNT, "", 1).contains(['{', '}']) {
                found.push(finding(
                    PLACEHOLDER,
                    id,
                    PACKAGE_RECORD_PATH,
                    Some(path),
                    format!(
                        "the name of item '{item}', '{name}', has a placeholder the panel doesn't fill, so the \
                         player would read it as written"
                    ),
                    "Write {count} once, where the number carried goes, or leave it out to have the number \
                     shown after the name. An item's name has no other placeholder.",
                ));
            }
        }
    }
    found
}

/// Every item name written in a panel's source, with its path and item id: in a literal's value,
/// or as the literal an object source gives for the field.
pub(super) fn declared(source: &Json, at: &str, names: &mut Vec<(String, String, String)>) {
    match source["kind"].as_str() {
        Some("literal") => collect(&source["value"][ITEM_NAMES], &format!("{at}.value.{ITEM_NAMES}"), names),
        Some("object") => {
            for (field, inner) in source["fields"].as_object().into_iter().flatten() {
                let at = format!("{at}.fields.{field}");
                if field == ITEM_NAMES && inner["kind"] == "literal" {
                    collect(&inner["value"], &format!("{at}.value"), names);
                } else {
                    declared(inner, &at, names);
                }
            }
        }
        _ => {}
    }
}

fn collect(items: &Json, at: &str, names: &mut Vec<(String, String, String)>) {
    for (item, name) in items.as_object().into_iter().flatten() {
        if let Some(name) = name.as_str() {
            names.push((format!("{at}.{item}"), item.clone(), name.to_owned()));
        }
    }
}
