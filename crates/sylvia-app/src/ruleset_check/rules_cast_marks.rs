//! The rule about what a ruleset says of casting a spell on its caster (`targeting.self`).
//!
//! A map's spell card reads it: when any of a character's spells says it, the page takes a spell
//! that doesn't as one that can't go to its caster, and tells the player so. A ruleset that says
//! nothing of it at all is left to its rules; one that says it of some spells must say it of every
//! spell that takes one target.
//!
//! The list is written while the game runs, so the rule reads the aims as the runtime writes them:
//! every mapping with the `action` of a control that casts a spell at one target.

use super::finding::finding;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::BTreeSet;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;

pub(super) const UNMARKED: &str = "cast_self_mark_missing";

/// The fields a spell's `targeting` may have.
const AIM_FIELDS: [&str; 5] = ["action", "shape", "size", "limits", "self"];
/// The fields every entry of a character's castable spells has.
const CHOICE_FIELDS: [&str; 3] = ["spell", "label", "slots"];

/// The findings about every aim at one target, in `runtime`, that doesn't say whether the spell can go
/// to its caster while another one does. `record` declares the controls.
pub(super) fn unmarked(id: &str, record: &Json, runtime: &Data) -> Vec<RulesetDiagnostic> {
    let casts = one_target_casts(record);
    if casts.is_empty() {
        return Vec::new();
    }
    let mut aims = Aims { casts, marked: false, unmarked: Vec::new() };
    aims.read(runtime, "$");
    if !aims.marked {
        return Vec::new();
    }
    let finding = |at: String| {
        finding(
            UNMARKED,
            id,
            PACKAGE_RUNTIME_PATH,
            Some(at),
            "this spell takes one target and doesn't say whether it can go to its caster, while other spells do, \
             so the map would tell the player it can't"
                .into(),
            "Give its targeting `self: true` or `self: false`, as for every spell that takes one target, or leave \
             `self` out of all of them.",
        )
    };
    aims.unmarked.into_iter().map(finding).collect()
}

/// The ids of the controls that cast the spell the player picks at the one target they pick.
fn one_target_casts(record: &Json) -> BTreeSet<&str> {
    let surfaces = record["ui_surfaces"].as_array().into_iter().flatten();
    let actions = surfaces.flat_map(|surface| surface["actions"].as_array().into_iter().flatten());
    actions
        .filter(|action| {
            let takes = |what: &str| {
                action["bindings"].as_object().is_some_and(|inputs| inputs.values().any(|from| from == what))
            };
            takes("spell") && takes("target")
        })
        .filter_map(|action| action["id"].as_str())
        .collect()
}

/// The aims at one target a runtime writes.
struct Aims<'a> {
    casts: BTreeSet<&'a str>,
    marked: bool,
    /// Where each one is that doesn't say whether it can go to its caster.
    unmarked: Vec<String>,
}

impl Aims<'_> {
    fn read(&mut self, value: &Data, at: &str) {
        match value {
            Data::Dict(pairs) => {
                if self.is_aim(pairs) {
                    if get(pairs, "self").is_some() {
                        self.marked = true;
                    } else {
                        self.unmarked.push(at.to_owned());
                    }
                }
                for (key, inner) in pairs {
                    if let Some(key) = key.as_str() {
                        self.read(inner, &format!("{at}.{key}"));
                    }
                }
            }
            Data::List(items) => {
                for (index, inner) in items.iter().enumerate() {
                    self.read(inner, &format!("{at}[{index}]"));
                }
            }
            _ => {}
        }
    }

    /// Whether this mapping aims a spell at one target: a `targeting` with such a control's id, written as it is or
    /// as a quoted text in an expression, or an entry of the castable spells without one, which every cast takes.
    fn is_aim(&self, pairs: &[(Data, Data)]) -> bool {
        if CHOICE_FIELDS.iter().all(|field| get(pairs, field).is_some()) {
            return get(pairs, "targeting").is_none();
        }
        let only_aim = pairs.iter().all(|(key, _)| key.as_str().is_some_and(|key| AIM_FIELDS.contains(&key)));
        let action = get(pairs, "action").and_then(Data::as_str);
        only_aim && action.is_some_and(|action| self.casts.contains(action.trim_matches(['\'', '"'])))
    }
}

fn get<'a>(pairs: &'a [(Data, Data)], field: &str) -> Option<&'a Data> {
    pairs.iter().find(|(key, _)| key.as_str() == Some(field)).map(|(_, value)| value)
}
