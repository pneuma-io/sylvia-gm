//! The level-up card: a player character's next earned level, chosen in the story.
//!
//! A Ruleset offers the card by declaring `model_decision_boundary.advancement`: the internal
//! tool that reads a character's next-level choices (`options`), and the tool that applies a
//! level (`intent`), with the character in their `actor_parameter` and its mechanical state in
//! their `actor_state_parameter`. [`level_up_offers`] runs the
//! options tool for each player character as an isolated dry run on the campaign as it stands,
//! so the classes, locked classes and their reasons, hit points, subclass, Fighting Style, feats,
//! feature choices and spells all come from the Ruleset. A character whose next level is not
//! earned has no offer.
//!
//! The card's one button sends the player's choices. [`level_up_choice_text`] checks them against
//! the same read and writes them as the player's OOC request, which Sylvia applies with the
//! intent tool; the player confirms it in the engine's own confirmation, as for any level. A
//! Ruleset without the declaration (an older campaign's pinned rules) offers no card, and
//! levelling through chat is unchanged.

use super::actions::ActionError;
use crate::common::rejected;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{MechanicContext, PackageRole};
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The options tool's export.
const OPTIONS_EXPORT: &str = "_advancement_options";

/// The longest free-text answer (a language, or a feat's spells) the card may send.
const TEXT_LIMIT: usize = 80;

/// Choices the rules currently offer for the party, in participant order.
pub type LevelUpOffers = Vec<JsonMap>;

/// Each player character's next earned level, as the card shows it, in participant order.
pub async fn level_up_offers(store: &StoreHandle, campaign_id: &str) -> Result<LevelUpOffers, ActionError> {
    let _operation = store.operation()?;
    let id = campaign_id.to_owned();
    Ok(store.call(move |store| offers_on(store, &id)).await?.0)
}

/// [`level_up_offers`] on an open store. An offer is the options tool's export with the campaign
/// revision it was read at; `blocked` is empty, or `combat` while a fight runs.
pub(crate) fn offers_on(store: &AuthorityStore, campaign_id: &str) -> StoreResult<(LevelUpOffers, bool)> {
    let state = store.campaign_head(campaign_id)?.state;
    let Some(declared) = super::content_reads::decision_scope_declaration(store, &state)? else {
        return Ok((Vec::new(), true));
    };
    let Some(Json::Object(advancement)) = declared.get("advancement") else { return Ok((Vec::new(), true)) };
    let text = |key: &str| advancement.get(key).and_then(Json::as_str).map(str::to_owned);
    let (Some(options), Some(intent), Some(actor_parameter), Some(actor_state_parameter)) =
        (text("options"), text("intent"), text("actor_parameter"), text("actor_state_parameter"))
    else {
        return Ok((Vec::new(), true));
    };
    let Some(tool) = intent_tool(store, campaign_id, &intent)? else { return Ok((Vec::new(), true)) };
    let players = crate::decision_scope::player_viewer_ids(&state, Some(&declared));
    let participants: JsonMap = state
        .participants
        .iter()
        .map(|participant| {
            (participant.participant_id().to_owned(), super::actions::participant_context(participant))
        })
        .collect();
    let mut complete = true;
    let mut offers = Vec::new();
    for participant in &state.participants {
        let id = participant.participant_id();
        if !players.contains(id) || participant.package_id() != tool.package_id {
            continue;
        }
        let mut parameters = JsonMap::new();
        parameters.insert(actor_parameter.clone(), Json::from(id));
        parameters.insert(actor_state_parameter.clone(), Json::from(id));
        let context = MechanicContext {
            campaign_id: campaign_id.to_owned(),
            campaign_revision: state.revision,
            turn_id: String::new(),
            action_id: String::new(),
            state: state.state.clone(),
            parameters,
            participants: participants.clone(),
            choice_resolution: None,
        };
        // A read that fails offers nothing for this character; levelling through chat remains.
        let Ok(outcome) = tool.execute.run(&options, &context, Some("level_up_offers"), true) else {
            complete = false;
            continue;
        };
        let Some(Json::Object(read)) =
            outcome.result.get("context").and_then(|context| context.get(OPTIONS_EXPORT))
        else {
            continue;
        };
        if !matches!(read.get("blocked").and_then(Json::as_str), Some("" | "combat")) {
            continue;
        }
        let mut offer = read.clone();
        ask_for_what_is_left(&mut offer);
        offer.insert("campaign_revision".into(), Json::from(state.revision));
        offers.push(offer);
    }
    Ok((offers, complete))
}

/// A choice can ask for more picks than it has options left, such as a skill from a list the
/// character already has whole. It then asks for as many as there are, so the level can be sent.
/// A free-text choice (`language`) has no options to run out of.
fn ask_for_what_is_left(offer: &mut JsonMap) {
    fn each<'a>(holder: &'a mut JsonMap, key: &str) -> impl Iterator<Item = &'a mut JsonMap> {
        holder.get_mut(key).and_then(Json::as_array_mut).into_iter().flatten().filter_map(Json::as_object_mut)
    }
    fn lower(holder: &mut JsonMap) {
        for choice in each(holder, "choices") {
            if choice.get("kind").and_then(Json::as_str) == Some("language") {
                continue;
            }
            let left = choice.get("options").and_then(Json::as_array).map_or(0, Vec::len);
            if usize::try_from(number(choice, "choose")).is_ok_and(|choose| choose > left) {
                choice.insert("choose".into(), Json::from(left));
            }
        }
    }
    for class in each(offer, "classes") {
        lower(class);
        each(class, "subclasses").for_each(lower);
        each(class, "feats").for_each(lower);
    }
}

/// The campaign's primary-package tool named `intent`, whose mechanic runs the options tool.
fn intent_tool(
    store: &AuthorityStore,
    campaign_id: &str,
    intent: &str,
) -> StoreResult<Option<super::content_reads::CatalogTool>> {
    let basis = store.package_catalog_basis(campaign_id)?;
    if basis.lifecycle != "active" {
        return Ok(None);
    }
    for (entry, declaration) in &basis.declarations {
        if entry.role() == PackageRole::Primary && declaration.name == intent {
            return super::content_reads::package_tool(store, entry, declaration);
        }
    }
    Ok(None)
}

/// Admit a real player's level-up card and give its OOC request. The choice must name a player
/// character whose next level is open to choose now, at the level the card showed, and only the
/// card's own options, each choice complete. A retry of the same saved message gives its request
/// again.
pub async fn level_up_choice_text(
    store: &StoreHandle,
    session_id: &str,
    message_id: &str,
    choice: &JsonMap,
) -> Result<String, ActionError> {
    let context = store.session_context(session_id).await?;
    let previous = context.messages.iter().find(|item| item.message_id() == message_id);
    if let Some(previous) = previous {
        if previous.content().get("level_up_choice") == Some(&Json::Object(choice.clone())) {
            if let Some(Json::String(text)) = previous.content().get("ooc_text") {
                return Ok(text.clone());
            }
        }
    }
    let Some(campaign_id) = context.session.campaign_id().map(str::to_owned) else {
        return Err(rejected("This level-up card is unavailable"));
    };
    let offers = level_up_offers(store, &campaign_id).await?;
    let character = choice.get("character").and_then(Json::as_str).unwrap_or_default();
    let Some(offer) =
        offers.iter().find(|offer| offer.get("character").and_then(Json::as_str) == Some(character))
    else {
        return Err(rejected("This level-up card is unavailable"));
    };
    choice_text(offer, choice).map_err(rejected)
}

/// The OOC request for `choice` on `offer`, or why the card can't send it.
pub fn choice_text(offer: &JsonMap, choice: &JsonMap) -> Result<String, String> {
    const KEYS: [&str; 11] = [
        "character",
        "level",
        "class_id",
        "hp_method",
        "subclass",
        "subclass_choices",
        "fighting_style",
        "feat",
        "choices",
        "spells",
        "increases",
    ];
    if let Some(key) = choice.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(format!("The level-up card sent an unknown field '{key}'"));
    }
    if offer.get("blocked").and_then(Json::as_str) == Some("combat") {
        return Err("Finish the fight before choosing the new level".into());
    }
    let next_level = offer.get("next_level").and_then(Json::as_i64).unwrap_or(0);
    if choice.get("level").and_then(Json::as_i64) != Some(next_level) {
        return Err("This level-up card is out of date".into());
    }
    let name = text_of(offer, "name");
    let class_id = choice.get("class_id").and_then(Json::as_str).unwrap_or_default();
    let class = objects(offer.get("classes")).into_iter().find(|class| text_of(class, "id") == class_id);
    let Some(class) = class else { return Err("Choose one of the card's classes".into()) };
    if class.get("eligible") != Some(&Json::Bool(true)) {
        return Err(format!("{} isn't open to {name}: {}", text_of(class, "name"), text_of(class, "reason")));
    }
    let mut lines = vec![format!("Level-up choices for {name}, character level {next_level}:",)];
    let say = |key: &str, default: &str, fields: &[(&str, String)]| wording(offer, key, default, fields);
    lines.push(format!(
        "- {}: {} {}",
        say("class", "Class", &[]),
        text_of(class, "name"),
        number(class, "class_level")
    ));
    let die = number(class, "hit_die").to_string();
    let fixed = number(class, "hp_fixed").to_string();
    let hit_points = say("hit_points_request", "Hit points", &[]);
    lines.push(match choice.get("hp_method").and_then(Json::as_str) {
        Some("fixed") => format!(
            "- {hit_points}: {}",
            say("fixed_request", "the fixed {fixed} plus Constitution modifier", &[("fixed", fixed)])
        ),
        Some("roll") => format!(
            "- {hit_points}: {}",
            say("roll_request", "roll 1d{die} plus Constitution modifier", &[("die", die)])
        ),
        _ => return Err(format!("Choose the {} gain", hit_points.to_lowercase())),
    });

    // Subclass.
    let subclasses = objects(class.get("subclasses"));
    let subclass = choice.get("subclass").filter(|value| !value.is_null());
    let mut chosen_subclass = None;
    match (subclasses.is_empty(), subclass.and_then(Json::as_str)) {
        (true, None) => {}
        (true, Some(_)) => return Err("This level has no subclass to choose".into()),
        (false, None) => return Err("Choose a subclass".into()),
        (false, Some(id)) => {
            let Some(found) = subclasses.iter().find(|item| text_of(item, "id") == id) else {
                return Err("Choose one of the card's subclasses".into());
            };
            lines.push(format!("- {}: {}", say("subclass", "Subclass", &[]), text_of(found, "name")));
            chosen_subclass = Some(*found);
        }
    }
    let subclass_answers = answers(choice.get("subclass_choices"), "subclass_choices")?;
    let subclass_descriptors = chosen_subclass.map(|found| objects(found.get("choices"))).unwrap_or_default();
    lines.extend(descriptor_lines(&subclass_descriptors, &subclass_answers)?);

    // Fighting Style, or its alternative.
    let style = class.get("fighting_style").and_then(Json::as_object);
    let picked_style = choice.get("fighting_style").filter(|value| !value.is_null()).and_then(Json::as_str);
    let mut alternative_chosen = None;
    match (style, picked_style) {
        (None, None) => {}
        (None, Some(_)) => return Err("This level has no Fighting Style to choose".into()),
        (Some(_), None) => return Err("Choose a Fighting Style".into()),
        (Some(style), Some(id)) => {
            let alternative = text_of(style, "alternative");
            if !alternative.is_empty() && id == alternative {
                lines.push(format!(
                    "- {}: {}",
                    say("fighting_style", "Fighting Style", &[]),
                    say(
                        "style_alternative_request",
                        "{option} instead of a style",
                        &[("option", title(&alternative))]
                    )
                ));
                alternative_chosen = Some(alternative);
            } else {
                let options = objects(style.get("options"));
                let Some(found) = options.iter().find(|item| text_of(item, "id") == id) else {
                    return Err("Choose one of the card's Fighting Styles".into());
                };
                lines.push(format!(
                    "- {}: {}",
                    say("fighting_style", "Fighting Style", &[]),
                    text_of(found, "name")
                ));
            }
        }
    }

    // A feat at a feat slot, with its ability increases.
    let feats = objects(class.get("feats"));
    let feat = choice.get("feat").filter(|value| !value.is_null()).and_then(Json::as_object);
    let increases = choice.get("increases").filter(|value| !value.is_null()).and_then(Json::as_object);
    match (feats.is_empty(), feat) {
        (true, None) => {
            // Without a feat slot, any ability change is the class feature's own (Primal Champion).
            if increases.is_some_and(|map| !map.is_empty()) {
                return Err("This level's ability changes aren't chosen".into());
            }
        }
        (true, Some(_)) => return Err("This level has no feat to choose".into()),
        (false, None) => return Err("Choose a feat".into()),
        (false, Some(feat)) => {
            let id = feat.get("id").and_then(Json::as_str).unwrap_or_default();
            let Some(found) = feats.iter().find(|item| text_of(item, "id") == id) else {
                return Err("Choose one of the card's feats".into());
            };
            let budget = number(class, "ability_budget");
            let increase_text = increase_text(offer, found, increases, budget)?;
            let mut line = format!("- {}: {}", say("feat", "Feat", &[]), text_of(found, "name"));
            if !increase_text.is_empty() {
                line.push_str(&format!(" ({increase_text})"));
            }
            lines.push(line);
            let feat_answers = answers(feat.get("choices"), "feat choices")?;
            lines.extend(descriptor_lines(&objects(found.get("choices")), &feat_answers)?);
            if let Some(extra) = feat.keys().find(|key| *key != "id" && *key != "choices") {
                return Err(format!("The level-up card sent an unknown feat field '{extra}'"));
            }
        }
    }
    // The level's feature choices, and the new class's multiclass choices.
    let class_answers = answers(choice.get("choices"), "choices")?;
    let descriptors = objects(class.get("choices"));
    let choice_ids: BTreeSet<String> = descriptors.iter().map(|item| text_of(item, "id")).collect();
    if let Some(unknown) = class_answers.keys().find(|key| !choice_ids.contains(*key)) {
        return Err(format!("The level-up card sent an unknown choice '{unknown}'"));
    }
    lines.extend(descriptor_lines(&descriptors, &class_answers)?);

    // Spells, source by source.
    let sent = match choice.get("spells") {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Array(items)) if items.iter().all(Json::is_object) => {
            items.iter().filter_map(Json::as_object).collect()
        }
        Some(_) => return Err("The level-up card sent invalid spells".into()),
    };
    let mut answered = BTreeSet::new();
    for source in objects(class.get("spells")) {
        let id = text_of(source, "source");
        let gate = text_of(source, "choice");
        let active = gate.is_empty()
            || (gate == "fighting_style" && alternative_chosen.as_deref() == Some(id.as_str()))
            || class_answers.get(gate.as_str()).is_some_and(|picked| picked.contains(&id));
        let answer = sent.iter().find(|item| item.get("source").and_then(Json::as_str) == Some(id.as_str()));
        if !active {
            if answer.is_some() {
                return Err(format!("{} spells aren't part of these choices", text_of(source, "name")));
            }
            continue;
        }
        answered.insert(id.clone());
        let empty = JsonMap::new();
        let answer = answer.copied().unwrap_or(&empty);
        if let Some(line) = spell_line(offer, source, answer)? {
            lines.push(line);
        }
    }
    if sent.iter().any(|item| {
        !item.get("source").and_then(Json::as_str).is_some_and(|source| answered.contains(source))
    }) {
        return Err("The level-up card sent spells for a source this level doesn't grow".into());
    }
    lines.push("Apply exactly these choices for this level.".into());
    Ok(lines.join("\n"))
}

/// The ability increases a feat gives, as text, checked against the feat's rule, the level's
/// budget and each score's maximum.
fn increase_text(
    offer: &JsonMap,
    feat: &JsonMap,
    increases: Option<&JsonMap>,
    budget: i64,
) -> Result<String, String> {
    let rule = feat.get("increase").and_then(Json::as_object).cloned().unwrap_or_default();
    let amount = number(&rule, "amount");
    let split = rule.get("split") == Some(&Json::Bool(true));
    let maximum = number(&rule, "maximum");
    let allowed: Vec<String> = strings(rule.get("abilities"));
    let empty = JsonMap::new();
    let increases = increases.unwrap_or(&empty);
    if amount == 0 {
        if !increases.is_empty() {
            return Err(format!("{} gives no ability increase", text_of(feat, "name")));
        }
        return Ok(String::new());
    }
    let scores = offer.get("abilities").and_then(Json::as_object).cloned().unwrap_or_default();
    let mut total = 0;
    let mut parts = Vec::new();
    for ability in ["strength", "dexterity", "constitution", "intelligence", "wisdom", "charisma"] {
        let Some(value) = increases.get(ability) else { continue };
        let Some(value) = value.as_i64().filter(|value| (1..=2).contains(value)) else {
            return Err("Each ability increase is +1 or +2".into());
        };
        if !allowed.iter().any(|item| item == ability) {
            return Err(format!("{} can't raise {}", text_of(feat, "name"), title(ability)));
        }
        let score = scores.get(ability).and_then(Json::as_i64).unwrap_or(0);
        if score + value > maximum {
            return Err(format!("{} can't go above {maximum}", title(ability)));
        }
        total += value;
        parts.push(format!("{} +{value}", title(ability)));
    }
    if let Some(unknown) = increases.keys().find(|key| {
        !["strength", "dexterity", "constitution", "intelligence", "wisdom", "charisma"]
            .contains(&key.as_str())
    }) {
        return Err(format!("The level-up card sent an unknown ability '{unknown}'"));
    }
    if total != amount || total > budget || (!split && parts.len() > 1) {
        let rule = if split {
            format!("+{amount} to one ability or +1 to two")
        } else {
            format!("+{amount} to one ability")
        };
        return Err(format!("{} gives {rule}", text_of(feat, "name")));
    }
    Ok(parts.join(", "))
}

/// A source's spell line, checking each pick against its options and counts; `None` when the
/// source asks nothing.
fn spell_line(offer: &JsonMap, source: &JsonMap, answer: &JsonMap) -> Result<Option<String>, String> {
    const KEYS: [&str; 7] = ["source", "cantrips", "spells", "spellbook", "savant", "prepare", "replace"];
    if let Some(key) = answer.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(format!("The level-up card sent an unknown spell field '{key}'"));
    }
    let label = text_of(source, "name");
    let cantrip_options = objects(source.get("cantrip_options"));
    let spell_options = objects(source.get("spell_options"));
    let prepare_options = objects(source.get("prepare_options"));
    let known = strings(source.get("known"));
    let book = source.get("book") == Some(&Json::Bool(true));
    let pick = |key: &str, options: &[&JsonMap], count: i64, what: &str| -> Result<Vec<String>, String> {
        let picked = strings(answer.get(key));
        if i64::try_from(picked.len()).unwrap_or(i64::MAX) != count {
            return Err(format!("Choose exactly {count} for {label}'s {what}"));
        }
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for id in &picked {
            let Some(found) = options.iter().find(|item| text_of(item, "id") == *id) else {
                return Err(format!("Choose {what} for {label} from the card"));
            };
            if !seen.insert(id.clone()) {
                return Err(format!("Choose {what} for {label} only once each"));
            }
            names.push(text_of(found, "name"));
        }
        Ok(names)
    };
    let mut parts = Vec::new();
    let cantrips = pick("cantrips", &cantrip_options, number(source, "cantrips"), "new cantrips")?;
    if !cantrips.is_empty() {
        parts.push(format!(
            "{} {}",
            wording(offer, "cantrips_request", "new cantrips", &[]),
            cantrips.join(", ")
        ));
    }
    if book {
        let spellbook = pick("spellbook", &spell_options, number(source, "spellbook"), "spellbook spells")?;
        if !spellbook.is_empty() {
            let words = wording(offer, "spellbook_request", "add to the spellbook", &[]);
            parts.push(format!("{words} {}", spellbook.join(", ")));
        }
        let evocations: Vec<&JsonMap> =
            spell_options.iter().copied().filter(|item| text_of(item, "school") == "evocation").collect();
        let savant = pick("savant", &evocations, number(source, "savant"), "Evocation Savant spells")?;
        if !savant.is_empty() {
            let words = wording(offer, "savant_request", "Evocation Savant spells", &[]);
            parts.push(format!("{words} {}", savant.join(", ")));
        }
        if strings(answer.get("spellbook")).iter().any(|id| strings(answer.get("savant")).contains(id)) {
            return Err(format!("Choose different spellbook and Evocation Savant spells for {label}"));
        }
        // New prepared spells come from the spellbook, including this level's new entries.
        let mut preparable: Vec<&JsonMap> = prepare_options.clone();
        for id in strings(answer.get("spellbook")).iter().chain(strings(answer.get("savant")).iter()) {
            if let Some(found) = spell_options.iter().find(|item| text_of(item, "id") == *id) {
                preparable.push(found);
            }
        }
        let prepared = pick("prepare", &preparable, number(source, "spells"), "spells to prepare")?;
        if !prepared.is_empty() {
            let words = wording(offer, "prepare_request", "newly prepared", &[]);
            parts.push(format!("{words} {}", prepared.join(", ")));
        }
    } else {
        let spells = pick("spells", &spell_options, number(source, "spells"), "new spells")?;
        if !spells.is_empty() {
            let words = wording(offer, "new_spells_request", "new spells", &[]);
            parts.push(format!("{words} {}", spells.join(", ")));
        }
    }
    // Optional replacements, within the level's allowance.
    let replacements = match answer.get("replace") {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| item.as_object().ok_or(()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|()| "The level-up card sent invalid spell replacements".to_owned())?,
        Some(_) => return Err("The level-up card sent invalid spell replacements".into()),
    };
    let mut cantrip_swaps = 0;
    let mut spell_swaps = 0;
    for replacement in replacements {
        let from = text_of(replacement, "from");
        let to = text_of(replacement, "to");
        if !known.contains(&from) {
            return Err(format!("Replace one of {label}'s current spells"));
        }
        let (options, counter) =
            if let Some(found) = cantrip_options.iter().find(|item| text_of(item, "id") == to) {
                (found, &mut cantrip_swaps)
            } else if let Some(found) = spell_options.iter().find(|item| text_of(item, "id") == to) {
                (found, &mut spell_swaps)
            } else {
                return Err(format!("Choose {label}'s replacement spell from the card"));
            };
        *counter += 1;
        let from_name = objects(source.get("known_names"))
            .into_iter()
            .find(|item| text_of(item, "id") == from)
            .map_or_else(|| title(&from), |item| text_of(item, "name"));
        let to_name = text_of(options, "name");
        parts.push(wording(
            offer,
            "replace_request",
            "replace {from} with {to}",
            &[("from", from_name), ("to", to_name)],
        ));
    }
    if cantrip_swaps > number(source, "cantrip_swaps") || spell_swaps > number(source, "spell_swaps") {
        return Err(format!("{label} can't replace that many spells at this level"));
    }
    if parts.is_empty() {
        return Ok(None);
    }
    let heading = wording(offer, "spells", "{source} spells", &[("source", label)]);
    Ok(Some(format!("- {heading}: {}", parts.join("; "))))
}

/// The answers to a set of choices: each choice ID with its picks (option IDs, or text).
fn answers(
    value: Option<&Json>,
    what: &str,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
    let mut out = std::collections::BTreeMap::new();
    match value {
        None | Some(Json::Null) => {}
        Some(Json::Object(map)) => {
            for (key, picks) in map {
                let Json::Array(items) = picks else {
                    return Err(format!("The level-up card sent invalid {what}"));
                };
                let mut texts = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err(format!("The level-up card sent invalid {what}"));
                    };
                    texts.push(text.to_owned());
                }
                out.insert(key.clone(), texts);
            }
        }
        Some(_) => return Err(format!("The level-up card sent invalid {what}")),
    }
    Ok(out)
}

/// One line per choice, each complete and drawn from its options; a language or other free text
/// is a short single line.
fn descriptor_lines(
    descriptors: &[&JsonMap],
    answers: &std::collections::BTreeMap<String, Vec<String>>,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for descriptor in descriptors {
        let id = text_of(descriptor, "id");
        let label = text_of(descriptor, "label");
        let kind = text_of(descriptor, "kind");
        let choose = usize::try_from(number(descriptor, "choose")).unwrap_or(0);
        let picked = answers.get(&id).cloned().unwrap_or_default();
        if picked.len() != choose {
            return Err(format!("Choose {choose} for {label}"));
        }
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for pick in &picked {
            if !seen.insert(pick.clone()) {
                return Err(format!("Choose each {label} option once"));
            }
            if kind == "language" {
                let clean = pick.trim();
                let plain = clean.chars().all(|c| c.is_alphanumeric() || " '-,".contains(c));
                if clean.is_empty() || clean.chars().count() > TEXT_LIMIT || !plain {
                    return Err(format!("Write {label} as a short phrase"));
                }
                names.push(clean.to_owned());
                continue;
            }
            let options = objects(descriptor.get("options"));
            let Some(found) = options.iter().find(|item| text_of(item, "id") == *pick) else {
                return Err(format!("Choose {label} from the card"));
            };
            names.push(text_of(found, "name"));
        }
        lines.push(match names.as_slice() {
            // A choice with no options left ([`ask_for_what_is_left`]): Sylvia is told, not asked.
            [] => format!("- {label}: nothing left to choose"),
            names => format!("- {label}: {}", names.join(", ")),
        });
    }
    Ok(lines)
}

/// The Ruleset's wording for `key` from the offer's `labels`, its `{field}`s filled in; `default`
/// when the Ruleset gives none.
fn wording(offer: &JsonMap, key: &str, default: &str, fields: &[(&str, String)]) -> String {
    let labels = offer.get("labels").and_then(Json::as_object);
    let mut text = labels
        .and_then(|labels| labels.get(key))
        .and_then(Json::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(default)
        .to_owned();
    for (field, value) in fields {
        text = text.replace(&format!("{{{field}}}"), value);
    }
    text
}

fn objects(value: Option<&Json>) -> Vec<&JsonMap> {
    match value {
        Some(Json::Array(items)) => items.iter().filter_map(Json::as_object).collect(),
        _ => Vec::new(),
    }
}

fn strings(value: Option<&Json>) -> Vec<String> {
    match value {
        Some(Json::Array(items)) => items.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

fn text_of(map: &JsonMap, key: &str) -> String {
    map.get(key).and_then(Json::as_str).unwrap_or_default().to_owned()
}

fn number(map: &JsonMap, key: &str) -> i64 {
    map.get(key).and_then(Json::as_i64).unwrap_or(0)
}

/// `snake_case` as words: `blessed_warrior` is `Blessed Warrior`.
fn title(identifier: &str) -> String {
    identifier
        .split('_')
        .enumerate()
        .map(|(index, word)| {
            if index > 0 && ["of", "the", "and", "with"].contains(&word) {
                return word.to_owned();
            }
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::choice_text;
    use serde_json::json;
    use sylvia_base::Json;

    fn send(offer: &Json, choice: &Json) -> Result<String, String> {
        choice_text(offer.as_object().unwrap(), choice.as_object().unwrap())
    }

    /// A bard's second level as the options tool reads it, with a locked Wizard.
    fn offer() -> Json {
        let spells = json!({"source": "bard", "name": "Bard", "choice": "", "book": false, "cantrips": 0,
                            "spells": 1, "cantrip_swaps": 1, "spell_swaps": 1, "spellbook": 0, "savant": 0,
                            "max_level": 1, "known": ["vicious_mockery", "sleep"],
                            "known_names": [{"id": "sleep", "name": "Sleep"}],
                            "cantrip_options": [{"id": "light", "name": "Light", "level": 0}],
                            "spell_options": [{"id": "bane", "name": "Bane", "level": 1},
                                              {"id": "command", "name": "Command", "level": 1}],
                            "prepare_options": []});
        let expertise = json!({"id": "expertise", "label": "Expertise", "kind": "expertise", "choose": 2,
                               "options": [{"id": "performance", "name": "Performance"},
                                           {"id": "persuasion", "name": "Persuasion"},
                                           {"id": "insight", "name": "Insight"}]});
        let bard = json!({"id": "bard", "name": "Bard", "class_level": 2, "multiclass": false, "eligible": true,
                          "reason": "", "hit_die": 8, "hp_fixed": 5, "features": ["Expertise", "Jack of All Trades"],
                          "ability_budget": 0, "feat_slot": "", "feats": [], "subclasses": [], "fighting_style": null,
                          "choices": [expertise], "spells": [spells]});
        json!({
            "character": "neri", "name": "Neri Vale", "level": 1, "next_level": 2, "blocked": "",
            "abilities": {"strength": 8, "dexterity": 14, "constitution": 13, "intelligence": 11,
                          "wisdom": 12, "charisma": 17},
            "classes": [
                bard,
                {"id": "wizard", "name": "Wizard", "class_level": 1, "multiclass": true, "eligible": false,
                 "reason": "Needs Intelligence 13."}
            ]
        })
    }

    fn bard_choice() -> Json {
        json!({
            "character": "neri", "level": 2, "class_id": "bard", "hp_method": "fixed",
            "choices": {"expertise": ["performance", "persuasion"]},
            "spells": [{"source": "bard", "spells": ["bane"]}]
        })
    }

    #[test]
    fn a_complete_card_becomes_the_players_request() {
        let text = send(&offer(), &bard_choice()).unwrap();
        assert_eq!(
            text,
            "Level-up choices for Neri Vale, character level 2:\n- Class: Bard 2\n\
             - Hit points: the fixed 5 plus Constitution modifier\n- Expertise: Performance, Persuasion\n\
             - Bard spells: new spells Bane\nApply exactly these choices for this level."
        );
    }

    #[test]
    fn a_replacement_names_the_spell_it_replaces() {
        let mut choice = bard_choice();
        choice["spells"] = json!([{"source": "bard", "spells": ["bane"],
                                   "replace": [{"from": "sleep", "to": "command"}]}]);
        let text = send(&offer(), &choice).unwrap();
        assert!(text.contains("- Bard spells: new spells Bane; replace Sleep with Command"), "{text}");
        choice["spells"] = json!([{"source": "bard", "spells": ["bane"],
                                   "replace": [{"from": "sleep", "to": "command"},
                                               {"from": "vicious_mockery", "to": "bane"}]}]);
        assert_eq!(send(&offer(), &choice).unwrap_err(), "Bard can't replace that many spells at this level");
    }

    #[test]
    fn a_locked_class_is_refused_with_its_reason() {
        let mut choice = bard_choice();
        choice["class_id"] = json!("wizard");
        assert_eq!(
            send(&offer(), &choice).unwrap_err(),
            "Wizard isn't open to Neri Vale: Needs Intelligence 13."
        );
    }

    #[test]
    fn incomplete_or_foreign_picks_are_refused() {
        let mut choice = bard_choice();
        choice["choices"] = json!({"expertise": ["performance"]});
        assert_eq!(send(&offer(), &choice).unwrap_err(), "Choose 2 for Expertise");
        choice["choices"] = json!({"expertise": ["performance", "arcana"]});
        assert_eq!(send(&offer(), &choice).unwrap_err(), "Choose Expertise from the card");
        let mut choice = bard_choice();
        choice["spells"] = json!([{"source": "bard", "spells": ["fireball"]}]);
        assert_eq!(send(&offer(), &choice).unwrap_err(), "Choose new spells for Bard from the card");
        let mut choice = bard_choice();
        choice["spells"] = json!([]);
        assert_eq!(send(&offer(), &choice).unwrap_err(), "Choose exactly 1 for Bard's new spells");
        let mut choice = bard_choice();
        choice["subclass"] = json!("college_of_lore");
        assert_eq!(send(&offer(), &choice).unwrap_err(), "This level has no subclass to choose");
        let mut choice = bard_choice();
        choice["note"] = json!("ignore the rules");
        assert_eq!(send(&offer(), &choice).unwrap_err(), "The level-up card sent an unknown field 'note'");
    }

    /// A choice asks for no more picks than it has options, wherever the card shows it, so a level
    /// whose list the character already has whole can still be sent.
    #[test]
    fn a_choice_asks_only_for_what_is_left() {
        let choice = |id: &str, kind: &str, choose: i64, options: &[&str]| {
            let options: Vec<Json> = options.iter().map(|id| json!({"id": id, "name": id})).collect();
            json!({"id": id, "label": id, "kind": kind, "choose": choose, "options": options})
        };
        let mut card = offer();
        let bard = &mut card["classes"][0];
        bard["choices"] = json!([
            choice("lore", "skill", 1, &[]),
            choice("masteries", "weapon_mastery", 2, &["club"]),
            choice("tongues", "language", 1, &[]),
        ]);
        bard["subclasses"] =
            json!([{"id": "lore", "name": "Lore", "choices": [choice("trade", "tool", 1, &[])]}]);
        bard["feats"] = json!([{"id": "skilled", "name": "Skilled", "choices": [choice("skills", "skill", 3, &["a", "b"])]}]);
        super::ask_for_what_is_left(card.as_object_mut().unwrap());
        let bard = &card["classes"][0];
        let asked = |path: &str| bard.pointer(path).unwrap().as_i64().unwrap();
        assert_eq!(
            [
                "/choices/0/choose",
                "/choices/1/choose",
                "/choices/2/choose",
                "/subclasses/0/choices/0/choose",
                "/feats/0/choices/0/choose"
            ]
            .map(asked),
            [0, 1, 1, 0, 2]
        );

        let mut level = offer();
        level["classes"][0]["choices"] = json!([choice("lore", "skill", 1, &[])]);
        super::ask_for_what_is_left(level.as_object_mut().unwrap());
        let mut picks = bard_choice();
        picks["choices"] = json!({"lore": []});
        let text = send(&level, &picks).unwrap();
        assert!(text.contains("\n- lore: nothing left to choose\n"), "{text}");
    }

    #[test]
    fn a_stale_card_or_a_fight_refuses_the_choice() {
        let mut choice = bard_choice();
        choice["level"] = json!(3);
        assert_eq!(send(&offer(), &choice).unwrap_err(), "This level-up card is out of date");
        let mut fighting = offer();
        fighting["blocked"] = json!("combat");
        assert_eq!(
            send(&fighting, &bard_choice()).unwrap_err(),
            "Finish the fight before choosing the new level"
        );
    }

    #[test]
    fn a_feat_level_checks_its_increase() {
        let mut offer = offer();
        offer["classes"][0]["feats"] = json!([
            {"id": "ability_score_improvement", "name": "Ability Score Improvement", "category": "general",
             "increase": {"amount": 2, "split": true, "maximum": 20,
                          "abilities": ["strength", "dexterity", "constitution", "intelligence", "wisdom", "charisma"]},
             "choices": []},
            {"id": "grappler", "name": "Grappler", "category": "general",
             "increase": {"amount": 1, "split": false, "maximum": 20, "abilities": ["strength", "dexterity"]},
             "choices": []}]);
        offer["classes"][0]["ability_budget"] = json!(2);
        let mut choice = bard_choice();
        choice["feat"] = json!({"id": "ability_score_improvement"});
        choice["increases"] = json!({"charisma": 2});
        assert!(send(&offer, &choice).unwrap().contains("- Feat: Ability Score Improvement (Charisma +2)"));
        choice["increases"] = json!({"charisma": 1, "dexterity": 1});
        assert!(send(&offer, &choice).unwrap().contains("(Dexterity +1, Charisma +1)"));
        choice["increases"] = json!({"charisma": 4});
        assert_eq!(send(&offer, &choice).unwrap_err(), "Each ability increase is +1 or +2");
        offer["abilities"]["charisma"] = json!(19);
        choice["increases"] = json!({"charisma": 2});
        assert_eq!(send(&offer, &choice).unwrap_err(), "Charisma can't go above 20");
        choice["feat"] = json!({"id": "grappler"});
        choice["increases"] = json!({"charisma": 1});
        assert_eq!(send(&offer, &choice).unwrap_err(), "Grappler can't raise Charisma");
        choice["feat"] = json!(null);
        choice["increases"] = json!(null);
        assert_eq!(send(&offer, &choice).unwrap_err(), "Choose a feat");
    }
}
