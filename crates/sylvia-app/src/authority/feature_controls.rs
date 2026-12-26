//! A control for each feature a character can use, from the one a panel declares for them all.
//!
//! A Ruleset's features (`character_features`) are used through one tool, and a panel offers them
//! with one control, `per_feature: true`. Here that control becomes one for each feature with a
//! `use`, in the author's order: `<control>.<feature>`, with the feature's own label and text, its
//! id filled in and its picks as the control's choices. A control that binds what the player chose on
//! the panel, such as a creature on a map, stands for the features that take exactly that, and one that
//! binds only the character for those that take nothing. A feature added to the Ruleset has its button
//! without a line about it on a panel. One whose `use` says what it `replaces` says so on its control, on
//! a panel that has that older one. Who has each one is the feature's `held_by`, asked where every
//! control's `granted_when` is ([`super::options`]).

use super::failure::Failure;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_store::AuthorityStore;

/// The key of a declared control that stands for every feature.
const PER_FEATURE: &str = "per_feature";
/// What a binding names for the character a control is pressed for.
const ACTOR: &str = "actor";
/// The key of a control that names the older one it stands in for.
const REPLACES: &str = "replaces";
/// The key of a control made here: the feature it uses.
pub(super) const FEATURE: &str = "feature";

/// The inputs a control fills with something other than the character it is pressed for.
fn chosen_on_panel(action: &Json) -> BTreeSet<String> {
    let bindings = action.get("bindings").and_then(Json::as_object).into_iter().flatten();
    bindings.filter(|(_, from)| from.as_str() != Some(ACTOR)).map(|(input, _)| input.clone()).collect()
}

/// The surfaces with each such control replaced by its features' own. A surface without one is
/// given back as it was, and one whose Ruleset has no feature to use loses it.
pub(super) fn expanded(
    store: &AuthorityStore,
    campaign_id: &str,
    mut surfaces: Vec<JsonMap>,
) -> Result<Vec<JsonMap>, Failure> {
    let stands_for_all = |action: &Json| action.get(PER_FEATURE) == Some(&Json::Bool(true));
    let mut tools = None;
    for surface in &mut surfaces {
        let Some(Json::Array(actions)) = surface.get_mut("actions") else { continue };
        if !actions.iter().any(stands_for_all) {
            continue;
        }
        let tools = match &tools {
            Some(tools) => tools,
            None => tools.insert(super::content_reads::catalog_on(store, campaign_id, false, true)?),
        };
        let others = actions.iter().filter(|action| !stands_for_all(action));
        let ids: Vec<Json> = others.filter_map(|action| action.get("id").cloned()).collect();
        let mut shown = Vec::new();
        for action in std::mem::take(actions) {
            if !stands_for_all(&action) {
                shown.push(action);
                continue;
            }
            let uses = tools
                .iter()
                .find(|tool| action.get("intent").and_then(Json::as_str) == Some(&tool.name))
                .and_then(|tool| tool.check_player_action.as_ref()?.used_features());
            let Some(uses) = uses else { continue };
            let given = chosen_on_panel(&action);
            shown.extend(uses.features.iter().filter(|feature| feature.chosen == given).filter_map(
                |feature| {
                    let mut own = action.as_object()?.clone();
                    own.shift_remove(PER_FEATURE);
                    let id = format!("{}.{}", own.get("id")?.as_str()?, feature.id);
                    own.insert("id".into(), id.into());
                    own.insert("label".into(), feature.label.clone().into());
                    own.get_mut("params")?
                        .as_object_mut()?
                        .insert(uses.feature_input.clone(), feature.id.clone().into());
                    own.insert(FEATURE.into(), feature.id.clone().into());
                    if let Some(picks) = feature.choices.as_object() {
                        let choices = own.entry("choices").or_insert_with(|| Json::Object(JsonMap::new()));
                        choices.as_object_mut()?.extend(picks.clone());
                    }
                    let older = feature.replaces.clone().map(Json::from);
                    if let Some(older) = older.filter(|older| ids.contains(older)) {
                        own.insert(REPLACES.into(), older);
                    }
                    if let Some(text) = &feature.text {
                        own.insert("text".into(), text.clone().into());
                    }
                    Some(Json::Object(own))
                },
            ));
        }
        *actions = shown;
    }
    Ok(surfaces)
}
