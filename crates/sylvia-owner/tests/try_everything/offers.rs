//! What the player is offered: the one seam. The controls are the panel projection the page
//! draws, with each control's selection built the way the page builds it, from the data file's
//! `selection.*` entries; whether each is offered is the owner's options projection
//! (`player_options`) for the character. A control the projection doesn't list for the character
//! (its `granted_when` is false) is dark.

use crate::common::{at, fill, repository, values, ALLY, CAMPAIGN, ENEMY, HERO};
use crate::roles::Roles;
use crate::situations::Fixture;
use serde_json::{json, Value as J};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::options::{player_options, PlayerOptions};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::JsonMap;
use sylvia_store::StoreHandle;

/// One offered control with one selection.
#[derive(Debug, Clone)]
pub struct Offer {
    /// `surface/action`, and the spell for a cast template.
    pub label: String,
    pub surface: String,
    pub action: String,
    /// The tool the control runs.
    pub intent: Option<String>,
    /// Which parameter takes which selection source.
    pub bindings: JsonMap,
    /// The control's fixed parameters.
    pub params: JsonMap,
    pub selection: J,
    /// Whether the owner's options projection offers it to the character (the control is lit).
    pub lit: bool,
}

/// Where a queue step or an availability request comes from: a control on a panel.
pub fn panel_source(surface: &J, action: &J) -> J {
    json!({"kind": "panel", "surface_id": surface, "action_id": action})
}

impl Offer {
    /// The queue step for this offer.
    pub fn step(&self, id: &str) -> J {
        json!({"step_id": id, "source": panel_source(&json!(self.surface), &json!(self.action)), "selection": self.selection})
    }

    /// The owner's availability request for this offer.
    pub fn request(&self) -> J {
        json!({"source": panel_source(&json!(self.surface), &json!(self.action)), "selection": self.selection})
    }

    /// What a Game Master call of the control's tool would take, from its bindings.
    pub fn parameters(&self) -> J {
        let selection = self.selection.as_object().cloned().unwrap_or_default();
        let mut parameters = self.params.clone();
        for (parameter, source) in &self.bindings {
            if let Some(value) = source.as_str().and_then(|source| selection.get(source)) {
                parameters.insert(parameter.clone(), value.clone());
            }
        }
        J::Object(parameters)
    }
}

/// Everything the projection shows the player at one moment.
#[derive(Debug, Clone, Default)]
pub struct Offered {
    pub offers: Vec<Offer>,
    /// Controls whose selection the check can't build, with the named reason.
    pub not_built: Vec<String>,
    /// Controls that only put words in the message box (they run nothing).
    pub message_tiles: usize,
    /// Text the player reads on the controls: (where, text).
    pub texts: Vec<(String, String)>,
    /// The raw projection, for the way out.
    pub surfaces: Vec<J>,
    /// Whether the decision is the player's now (the Ruleset's decision scope), or the Game
    /// Master's (another creature's turn).
    pub player_decides: bool,
}

/// The harness's value of each template name for one situation.
fn names(fixture: &Fixture, ally_parameter: bool) -> JsonMap {
    let target = if ally_parameter {
        if fixture.ally {
            ALLY
        } else {
            HERO
        }
    } else if fixture.enemy {
        ENEMY
    } else {
        HERO
    };
    let here = fixture.positions.get(HERO).cloned().unwrap_or(json!([0, 0, 0]));
    let there = fixture.positions.get(target).cloned().unwrap_or_else(|| here.clone());
    let axis = |value: &J, index: usize| value.get(index).and_then(J::as_f64).unwrap_or(0.0);
    let (dx, dy) = (axis(&there, 0) - axis(&here, 0), axis(&there, 1) - axis(&here, 1));
    let length = (dx * dx + dy * dy).sqrt();
    let direction = if length > 0.0 { json!([dx / length, dy / length]) } else { json!([1.0, 0.0]) };
    values([
        ("actor", json!(HERO)),
        ("target", json!(target)),
        ("away", fixture.away.clone().unwrap_or(here.clone())),
        ("target_position", there),
        ("direction", direction),
    ])
}

/// Player-facing text on a control: every string with a space in it, which ids never have.
fn texts_of(place: &str, value: &J, out: &mut Vec<(String, String)>) {
    match value {
        J::String(text) if text.contains(' ') => out.push((place.to_owned(), text.clone())),
        J::Object(map) => {
            for (key, item) in map {
                if key != "bindings" && key != "params" {
                    texts_of(place, item, out);
                }
            }
        }
        J::Array(items) => items.iter().for_each(|item| texts_of(place, item, out)),
        _ => {}
    }
}

/// A control without the formulas its panel declares it with: who has it (`granted_when`) and what its
/// picks are worked out from. The page is given the answers to those ([`pick_texts`]) and draws none of
/// them. Only these fields are left out, whatever they hold: a formula anywhere else is read as words.
fn without_formulas(action: &J) -> J {
    let mut action = action.clone();
    let forget = |declared: &mut J, fields: &[&str]| {
        for field in fields {
            if let Some(formula) = declared.get_mut(*field).filter(|formula| formula.is_string()) {
                *formula = J::Null;
            }
        }
    };
    forget(&mut action, &["granted_when"]);
    for choice in
        action.get_mut("choices").and_then(J::as_object_mut).into_iter().flat_map(|all| all.values_mut())
    {
        forget(choice, &["from", "label", "where"]);
        for (bounds, fields) in [("range", &["min", "max"][..]), ("text", &["max"][..])] {
            if let Some(bounds) = choice.get_mut(bounds) {
                forget(bounds, fields);
            }
        }
    }
    action
}

/// What the player reads on one pick of a control, from the owner's answer: each value's label, and why
/// it can't be picked or what it costs. A pick that depends on another has its values for each of that one's.
fn pick_texts(place: &str, pick: &J, out: &mut Vec<(String, String)>) {
    for value in pick["values"].as_array().into_iter().flatten() {
        let shown =
            json!({"label": value["label"], "reason": value["reason"], "cost": value["cost"]["text"]});
        texts_of(place, &shown, out);
    }
    for pick in pick["per"]["values"].as_object().into_iter().flat_map(|each| each.values()) {
        pick_texts(place, pick, out);
    }
}

/// The selections the page would build for one action: one per castable spell for a cast
/// template, one per piece for a table of pieces, otherwise one. `Err` names what's missing.
fn selections(
    roles: &Roles,
    fixture: &Fixture,
    surfaces: &[J],
    surface: &J,
    action: &J,
) -> Result<Vec<(String, J)>, String> {
    let panel = surface["id"].as_str().unwrap_or("?");
    let control = action["id"].as_str().unwrap_or("?");
    let label = format!("{panel}/{control}");
    let bindings = action["bindings"].as_object().cloned().unwrap_or_default();
    if bindings.is_empty() {
        return Ok(vec![(label, json!({}))]);
    }
    // A party or character panel sends only the chosen member, whatever the bindings; the owner
    // fills a party binding with the visible party itself. An equipment panel sends the member
    // and, for a loadout control, the loadout the player drafted on the panel.
    let renderer = surface["renderer"].as_str().unwrap_or_default();
    if matches!(renderer, "party" | "unit_list" | "inventory") {
        if bindings.values().any(|source| source == "declared_action") {
            return Err(format!(
                "{label}: not built: the control takes a loadout the player drafts on the panel"
            ));
        }
        return Ok(vec![(label, json!({"actor": HERO}))]);
    }
    // A table of pieces sends the piece the player picked: one selection per piece shown face up
    // for this control, as the page's piece table builds it (`SylviaPieceTable.selection`).
    if renderer == "piece_table" {
        let sources: Vec<&J> = bindings.values().collect();
        if sources.len() != 1 || sources[0] != "piece" {
            return Err(format!("{label}: not built: a table control that takes more than one piece"));
        }
        let mut pieces = Vec::new();
        for area in surface["data"]["areas"].as_array().into_iter().flatten() {
            for group in area["groups"].as_array().into_iter().flatten() {
                if group["concealed"] == true {
                    continue;
                }
                for piece in group["pieces"].as_array().into_iter().flatten() {
                    if piece["action_id"] == action["id"] {
                        if let Some(id) = piece["id"].as_str().filter(|id| !id.is_empty()) {
                            pieces.push((format!("{label}:{id}"), json!({"piece": id})));
                        }
                    }
                }
            }
        }
        return Ok(pieces);
    }
    let spell = roles.selection("spell");
    let spell_sources: Vec<&str> = spell
        .and_then(|spell| spell["sources"].as_array())
        .map(|list| list.iter().filter_map(J::as_str).collect())
        .unwrap_or_default();
    let mut selection = JsonMap::new();
    if let Some(revision) = roles.selection("map_revision") {
        if revision["surface"] == surface["id"] {
            let path = revision["field"].as_array().cloned().unwrap_or_default();
            selection.insert("map_revision".into(), at(surface, &path).cloned().unwrap_or(J::Null));
        }
    }
    let ally_word = roles.selection("target").and_then(|entry| entry["ally_parameter_word"].as_str());
    let ally_parameter = bindings.iter().any(|(parameter, source)| {
        source == "target" && ally_word.is_some_and(|word| parameter.contains(word))
    });
    let with = names(fixture, ally_parameter);
    let mut wants_spell = false;
    for source in bindings.values().filter_map(J::as_str) {
        if spell_sources.contains(&source) {
            wants_spell = true;
            continue;
        }
        let Some(entry) = roles.selection(source) else {
            return Err(format!(
                "{label}: not built: no selection.{source} role (declared or in {})",
                crate::roles::DATA_FILE
            ));
        };
        let value = match entry.get("move_intents") {
            Some(moves) => {
                let moving = moves
                    .as_array()
                    .is_some_and(|moves| moves.iter().any(|intent| intent == &action["intent"]));
                fill(if moving { &entry["move"] } else { &entry["other"] }, &with)
            }
            None => fill(&entry["value"], &with),
        };
        selection.insert(source.to_owned(), value);
    }
    if !wants_spell {
        return Ok(vec![(label, J::Object(selection))]);
    }
    let spell = spell.expect("a spell source came from the spell entry");
    let entities = surfaces
        .iter()
        .find(|known| known["id"] == spell["surface"])
        .and_then(|known| at(known, spell["entities"].as_array().map(Vec::as_slice).unwrap_or_default()))
        .and_then(J::as_array)
        .cloned()
        .unwrap_or_default();
    let field = spell["entity_field"].as_str().unwrap_or_default();
    let choices = entities
        .iter()
        .find(|entity| entity["id"] == HERO || entity["actor_ref"] == HERO)
        .and_then(|entity| entity[field].as_array().cloned())
        .unwrap_or_default();
    let targeting: Vec<J> = spell["targeting_action"].as_array().cloned().unwrap_or_default();
    let (spell_key, slots_key) =
        (spell["spell"].as_str().unwrap_or("spell"), spell["slots"].as_str().unwrap_or("slots"));
    Ok(choices
        .iter()
        .filter(|choice| at(choice, &targeting).is_none_or(|aimed| aimed.is_null() || aimed == &action["id"]))
        .map(|choice| {
            let mut selection = selection.clone();
            selection.insert("spell".into(), choice[spell_key].clone());
            if let Some(slot) = choice[slots_key].as_array().and_then(|slots| slots.first()) {
                selection.insert("slot".into(), slot.clone());
            }
            (format!("{label}:{}", choice[spell_key].as_str().unwrap_or("?")), J::Object(selection))
        })
        .collect())
}

/// What one read of the options cost (`TRY_EVERYTHING_TIMING=1`), with the campaign's length.
fn print_cost(options: &PlayerOptions, took: std::time::Duration) {
    if std::env::var("TRY_EVERYTHING_TIMING").is_err() {
        return;
    }
    let own: usize = options.characters.iter().map(|character| character.options.len()).sum();
    println!(
        "  options at revision {}: {} options in {:.1} ms",
        options.revision,
        own + options.shared.len(),
        took.as_secs_f64() * 1000.0
    );
}

/// The app's own Rulesets, read once for the whole run as the owner reads them.
fn shipped() -> Arc<BundledPackages> {
    static SHIPPED: OnceLock<Arc<BundledPackages>> = OnceLock::new();
    let read = || Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository())));
    Arc::clone(SHIPPED.get_or_init(read))
}

/// What the player is offered now. The one place offers come from.
pub async fn offers(store: &StoreHandle, roles: &Roles, fixture: &Fixture) -> Offered {
    let mut offered = Offered::default();
    let panels = match campaign_panels(store, CAMPAIGN, None).await {
        Ok(panels) => panels,
        Err(error) => {
            offered.not_built.push(format!("the panels couldn't be read: {error:?}"));
            return offered;
        }
    };
    offered.surfaces = panels["surfaces"].as_array().cloned().unwrap_or_default();
    offered.player_decides =
        panels["player_control"].is_null() || panels["player_control"]["available"] == true;
    let clock = std::time::Instant::now();
    let options = match player_options(store, &shipped(), CAMPAIGN, &json!([])).await {
        Ok(options) => {
            print_cost(&options, clock.elapsed());
            json!(options)
        }
        Err(error) => {
            offered.not_built.push(format!("the options couldn't be read: {error:?}"));
            return offered;
        }
    };
    // Each control the projection lists for the character, or for no one, and whether it is
    // offered now; its reason and cost are text the player reads, and so are its picks.
    let mut decided: BTreeMap<(String, String), bool> = BTreeMap::new();
    let mine = options["characters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|character| character["id"] == HERO)
        .flat_map(|character| character["options"].as_array().cloned().unwrap_or_default());
    for option in mine.chain(options["shared"].as_array().cloned().unwrap_or_default()) {
        let key = (
            option["surface"].as_str().unwrap_or_default().to_owned(),
            option["action"].as_str().unwrap_or_default().to_owned(),
        );
        let place = format!("option {}/{}", key.0, key.1);
        texts_of(
            &place,
            &json!({"reason": option["reason"], "cost": option["cost"]["text"]}),
            &mut offered.texts,
        );
        for (input, pick) in option["choices"].as_object().into_iter().flatten() {
            pick_texts(&format!("{place} {input}"), pick, &mut offered.texts);
        }
        decided.insert(key, option["available"] == true);
    }
    for surface in &offered.surfaces {
        let panel = surface["id"].as_str().unwrap_or_default();
        texts_of(
            &format!("surface {panel}"),
            &json!({"title": surface["title"], "label": surface["label"]}),
            &mut offered.texts,
        );
        for action in surface["actions"].as_array().into_iter().flatten() {
            let place = format!("{panel}/{}", action["id"].as_str().unwrap_or("?"));
            texts_of(&place, &without_formulas(action), &mut offered.texts);
            if action.get("intent").is_none_or(J::is_null) {
                offered.message_tiles += 1;
                continue;
            }
            match selections(roles, fixture, &offered.surfaces, surface, action) {
                Err(reason) => offered.not_built.push(reason),
                Ok(list) => {
                    for (label, selection) in list {
                        offered.offers.push(Offer {
                            label,
                            surface: panel.to_owned(),
                            action: action["id"].as_str().unwrap_or_default().to_owned(),
                            intent: action["intent"].as_str().map(str::to_owned),
                            bindings: action["bindings"].as_object().cloned().unwrap_or_default(),
                            params: action["params"].as_object().cloned().unwrap_or_default(),
                            selection,
                            lit: decided
                                .get(&(
                                    panel.to_owned(),
                                    action["id"].as_str().unwrap_or_default().to_owned(),
                                ))
                                .copied()
                                .unwrap_or(false),
                        });
                    }
                }
            }
        }
    }
    offered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::engine_words;

    const FORMULA: &str = "value_or(actor_state.resources.spell_slot_1, 0) > 0";

    /// A control that declares a formula everywhere one is declared.
    fn control() -> J {
        json!({"id": "font", "label": "Font of Inspiration", "text": "Regain a use.", "granted_when": FORMULA,
               "choices": {
                   "slot": {"from": FORMULA, "label": FORMULA, "where": FORMULA},
                   "uses": {"range": {"min": FORMULA, "max": FORMULA}, "label": FORMULA},
                   "words": {"text": {"max": FORMULA}}}})
    }

    fn engine_words_read(control: &J) -> usize {
        let mut texts = Vec::new();
        texts_of("map/font", &without_formulas(control), &mut texts);
        texts.iter().filter(|(_, text)| engine_words(text)).count()
    }

    #[test]
    fn a_formula_is_words_everywhere_but_where_it_is_declared() {
        assert_eq!(engine_words_read(&control()), 0);
        let planted: [fn(&mut J) -> &mut J; 8] = [
            |control| &mut control["label"],
            |control| &mut control["text"],
            |control| &mut control["reason"],
            |control| &mut control["where"],
            |control| &mut control["choices"]["slot"]["hint"],
            |control| &mut control["choices"]["slot"]["per"],
            |control| &mut control["choices"]["uses"]["range"]["label"],
            |control| &mut control["choices"]["words"]["text"]["label"],
        ];
        for (index, place) in planted.iter().enumerate() {
            let mut control = control();
            *place(&mut control) = json!(FORMULA);
            assert_eq!(engine_words_read(&control), 1, "planted place {index}");
        }
    }

    #[test]
    fn what_a_pick_offers_is_read() {
        let values = json!([
            {"value": 1, "label": "Level 1 slot", "available": true, "reason": null, "cost": {"text": "Costs 2 points"}},
            {"value": 2, "label": "Level 2 slot", "available": false, "reason": "No slot of that level left.", "cost": null}
        ]);
        let expected = ["Level 1 slot", "Costs 2 points", "Level 2 slot", "No slot of that level left."];
        for pick in [
            json!({"values": values}),
            json!({"per": {"input": "spell", "values": {"sleep": {"values": values}}}}),
        ] {
            let mut texts = Vec::new();
            pick_texts("option map/font slot", &pick, &mut texts);
            let mut read: Vec<&str> = texts.iter().map(|(_, text)| text.as_str()).collect();
            read.sort_unstable();
            let mut expected = expected;
            expected.sort_unstable();
            assert_eq!(read, expected);
        }
    }
}
