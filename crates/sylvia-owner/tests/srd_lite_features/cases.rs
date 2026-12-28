//! The book's own numbers, played. `tests/book_numbers` says, case by case, what each class
//! feature must come to; `plays/<class>.json` says how a case is played: the hero, what is done,
//! and where in the saved campaign or on the card the answer is. The numbers are read from the
//! book's file, so a play can't state its own.
//!
//! A case nobody wrote a play for is listed as not played, and so is one whose play doesn't look
//! at everything the book expects. The campaign is closed and opened again between the steps of
//! every play, except while a question waits for its answer: the game asks for that first.
//!
//! A play:
//!
//! ```json
//! "ranger.tireless/cost": {
//!   "hero": {"level": 10, "abilities": {"wisdom": 16}},
//!   "fight": true,
//!   "rolls": [[8, 4]],
//!   "steps": [{"do": [{"use": "tireless"}],
//!              "shows": [{"at": "hero.action", "equals": 0, "book": "action_used"},
//!                        {"at": "hero.feature_uses.tireless", "from": 3, "book": "uses_left"}]}]
//! }
//! ```
//!
//! `book` names what the book expects there. With `equals` it is what that looks like in the
//! game (an action that is used is a count of 0); with `from` the game's value is that number
//! less the book's (3 uses, 2 left: 1 spent), with `above` that number and the book's (82 Hit
//! Points, 8 healed); with none of them it is the book's value itself. `counts` is for what the
//! book counts: as many places must say it as the book says. A hero at 0 Hit Points makes their Death
//! Saving Throw as their turn begins, without being asked, so a play of one only looks at them.
//!
//! A step may be `{"answer": "use", "shows": [...]}`, the player's answer to the question the
//! step before ended on (`"asks": true`; the action runs again from its start with the answer, so
//! `rolls` lists the dice before the question twice), or `{"press": "tireless", "shows": [...]}`, the player's
//! own button on the character panel. A feature that asks for picks is given them:
//! `{"use": {"font_of_magic": {"slot_level": 3}}}`, or `"picks": {"slot_level": 3}` beside `press`.
//! With `"only_looks": true` nothing is done: `answered.label` is what the button's step is called.
//!
//! `{"not_offered": {"use_srd_action_surge": {"actor": "hero"}}}` is an action the game doesn't offer
//! then. `"feet": true` beside a place is for a distance measured on the map, which is kept with its
//! fraction.
//!
//! A hero holds what the class's starter does, unless `"holds": {"main_hand": "rapier", "off_hand": null}`
//! says otherwise (`"set": "ranged"` beside a bow), and wears what it does, unless `wears` names other armor.
//! `data` replaces what the starter chose: their feats and the spells those give, say.
//! `"also": {"class": "rogue", "level": 5}` is a second class of theirs, with its own `knows`.
//!
//! A feature used on somebody is given them as `"target_state": "wolf-1"`, or, beside `press`,
//! `"on": "wolf-1"`: the player chooses them on the map. `"on": [10, 0, 3]` is a point they choose there, and
//! `"on": "party"` a button that takes the whole party. `"after_moves": 1` beside either says that one creature
//! has moved on the map since the fight began, for the map the player clicks is the one after that.
//! `{"on_the_map": "cast-spell", "with": {"spell": "fire_bolt", "slot": "cantrip", "target": "wolf-1"}}` is any
//! other button of the map, with what the player picks for it.
//! `{"chooses": {"metamagic": ["quickened_spell"]}}` is the card on which a player picks what their level
//! already gave them. With `"refused": true` beside what the player presses, the game turns it down, and
//! `answered.refused` is what it says. `answered.code` is `choices_missing` where a press opens the card.
//! A play's fight is with a wolf, `at` so many
//! feet, whose stat block `wolf` changes; `others` are more creatures, each with its `creature_id` and
//! where it stands (`"at": [0, 20]`), and with `"others_fight": true` they have turns too, in the order
//! `initiative` rolls. `"ally": {"class": "fighter", "level": 1, ...}`, said as the
//! hero is, is a second character, `ally`, who then stands where the wolf would.
//! `elsewhere`, said the same way, is a character of the party who isn't in the fight.
//! What is done `before_the_fight` is written as a step's `do` is.
//!
//! The game asks for a creature's or a companion's action as long as its turn is open, so a step that
//! ends on one ends as when the player stops the session. What its turn's start showed is read from the
//! saved campaign: `saved.begin_combat_turn.1.card.details.0.value` is on the card of the second turn begun.
//!
//! What every caster's class has alike is in `plays/every_class.json`: a play for each case by the
//! last part of its id, for the classes it names, with what differs (`"$cast"`) filled in from the
//! class's own facts, and the hero's level and abilities from the book. A class's own file goes
//! first. In `every_class.json`, `"part": 1` is the second of the numbers the book gives; `"knows"`
//! are spells the hero has for sure, by their source; `{"prepares": {"spells": 2}}` replaces two
//! spells after a rest; and `"spells_counted"` counts the hero's spells of level 1 and higher,
//! chosen and always prepared, and `"cantrips_counted"` their cantrips.
//!
//! `plays/beside_the_book.json` holds plays of what the book has no number for, each with its
//! `class` and `situation`. `"field"` there is the map: its size, `min` to `max`, its `walls`, its
//! still `water` and the `hard` ground a spell leaves, each a box of the same two corners. `"lit": true`
//! is daylight over all of it, for a spell that looks at the light of an empty space, and `"dark": true`
//! is darkness where each creature stands. With
//! `"not_on_the_map": true` the player's map doesn't show the other creature, nor one of the `others` that
//! says so; then nothing a feature's own call keeps or sends the page may tell its name or its id.
//! `{"fights_again": true}` starts the play's fight once more, with its `rolls` for Initiative.

use super::*;

const ABILITIES: [(&str, &str); 6] = [
    ("str", "strength"),
    ("dex", "dexterity"),
    ("con", "constitution"),
    ("int", "intelligence"),
    ("wis", "wisdom"),
    ("cha", "charisma"),
];

/// Which count a case belongs to: the class features the 0.5 table lists, what a class says of
/// casting, and a feature that only comes again.
fn group(feature: &J) -> &'static str {
    if matches!(feature["ruleset_id"].as_str(), Some("spellcasting" | "pact_magic")) {
        "casting"
    } else if feature["repeated"].is_null() {
        "features"
    } else {
        "repeated"
    }
}

fn plays_of(class: &str) -> JsonMap {
    let path = repository().join(format!("crates/sylvia-owner/tests/srd_lite_features/plays/{class}.json"));
    let mut plays: JsonMap = match std::fs::read(path) {
        Ok(plays) => serde_json::from_slice(&plays).unwrap(),
        Err(_) => JsonMap::new(),
    };
    let shared = read_json("crates/sylvia-owner/tests/srd_lite_features/plays/every_class.json");
    let Some(facts) = shared["classes"][class].as_object() else { return plays };
    let book = read_json(&format!("crates/sylvia-owner/tests/book_numbers/{class}.json"));
    let casting = book["features"].as_array().unwrap().iter().filter(|feature| group(feature) == "casting");
    for case in casting.flat_map(|feature| feature["cases"].as_array().unwrap()) {
        let id = case["id"].as_str().unwrap();
        let one = &shared["plays"][id.rsplit('/').next().unwrap()];
        if plays.contains_key(id) || !one["classes"].as_array().is_some_and(|of| of.contains(&json!(class))) {
            continue;
        }
        let mut facts = facts.clone();
        facts.insert("level".into(), case["inputs"][format!("{class}_level")].clone());
        let abilities = ABILITIES.iter().filter_map(|(short, ability)| {
            case["inputs"].get(short).map(|score| ((*ability).to_owned(), score.clone()))
        });
        facts.insert("abilities".into(), J::Object(abilities.collect()));
        plays.insert(id.into(), filled(&one["play"], &facts));
    }
    plays
}

/// A play of every class with one class's facts in the places that ask for them.
fn filled(play: &J, facts: &JsonMap) -> J {
    match play {
        J::String(text) => match text.strip_prefix('$') {
            Some(fact) => facts.get(fact).unwrap_or_else(|| panic!("no {text} in every_class.json")).clone(),
            None => play.clone(),
        },
        J::Array(items) => items.iter().map(|item| filled(item, facts)).collect(),
        J::Object(fields) => {
            J::Object(fields.iter().map(|(name, value)| (name.clone(), filled(value, facts))).collect())
        }
        _ => play.clone(),
    }
}

/// The second character of a play that has one.
const ALLY: &str = "ally";

/// The hero of a play, or their ally: the class's starter at a level, with what the play says of them.
fn cast(id: &str, class: &str, hero: &J) -> Result<(J, J), String> {
    let record = read_json("rulesets/srd-lite/package-record.json");
    let mut classes = vec![(class, hero)];
    classes.extend(hero.get("also").map(|also| (also["class"].as_str().expect("the other class"), also)));
    let level_in = |of: &J| of["level"].as_i64().expect("the hero's level");
    let pools = || hero["pools"].as_object().into_iter().flatten();
    // The Ruleset works these out for a new character, and takes no other number for them.
    let worked_out = record["participant_artifacts"][0]["initial_state_calculations"].as_array().unwrap();
    let worked_out: Vec<&str> = worked_out
        .iter()
        .filter_map(|one| one["set"]["field"].as_str().and_then(|field| field.strip_prefix("resources.")))
        .collect();
    let (character, mut state) = try_starter_with(class, id, |data, state| {
        data.insert("level".into(), json!(classes.iter().map(|(_, of)| level_in(of)).sum::<i64>()));
        let levels = classes.iter().map(|(class, of)| json!({"id": class, "level": level_in(of)}));
        data.insert("classes".into(), levels.collect());
        let known = &record["participant_artifacts"][0]["schema"]["properties"]["subclasses"]["properties"];
        let chosen = classes.iter().filter(|(_, of)| level_in(of) >= 3);
        let chosen: JsonMap =
            chosen.map(|(class, _)| ((*class).to_owned(), known[class]["enum"][0].clone())).collect();
        if !chosen.is_empty() {
            data.insert("subclasses".into(), J::Object(chosen));
        }
        for (class, of) in &classes {
            train(class, level_in(of), data, &record);
        }
        for (ability, score) in hero["abilities"].as_object().into_iter().flatten() {
            data["abilities"][ability] = score.clone();
        }
        for (class, of) in &classes {
            learn(class, of, data, &record);
        }
        for (field, value) in hero["data"].as_object().into_iter().flatten() {
            data.insert(field.clone(), value.clone());
        }
        let grants = data.get("spellcasting_grants").and_then(J::as_array).into_iter().flatten();
        let mut prepared: Vec<J> =
            grants.flat_map(|grant| grant["spells"].as_array().unwrap()).cloned().collect();
        let mut seen = std::collections::BTreeSet::new();
        prepared.retain(|spell| seen.insert(spell.to_string()));
        state.insert("prepared_spells".into(), J::Array(prepared));
        for (pool, amounts) in pools().filter(|(pool, _)| !worked_out.contains(&pool.as_str())) {
            state["resources"][pool] = amounts[0].clone();
            state["resource_maxima"][pool] = amounts[1].clone();
        }
        if let Some(most) = hero.get("max_hp") {
            state.insert("max_hp".into(), most.clone());
        }
        if let Some(held) = hero.get("holds") {
            holds(held, state);
        }
        if let Some(armor) = hero.get("wears") {
            owns(&armor["inventory_item"], state);
            state.insert("worn_armor".into(), armor.clone());
        }
    })?;
    for (pool, amounts) in pools() {
        state["resources"][pool] = amounts[0].clone();
        state["resource_maxima"][pool] = amounts[1].clone();
    }
    for (field, value) in hero["state"].as_object().into_iter().flatten() {
        state[field] = value.clone();
    }
    Ok((character, state))
}

/// Puts something among what a hero carries, unless it's there.
fn owns(item: &J, state: &mut JsonMap) {
    let carried = state["inventory"].as_array_mut().unwrap();
    if !carried.contains(item) {
        carried.push(item.clone());
        state["inventory_quantities"][item.as_str().unwrap()] = json!(1);
    }
}

/// What a hero has in each hand, in place of what the starter holds: a weapon, `"shield"` or nothing.
fn holds(held: &J, state: &mut JsonMap) {
    let mut held = held.clone();
    let set = held.as_object_mut().unwrap().remove("set").unwrap_or_else(|| json!("melee"));
    for item in held.as_object().unwrap().values().filter(|item| !item.is_null()) {
        owns(item, state);
    }
    state["weapon_sets"][set.as_str().unwrap()] = held.clone();
    state["weapon_sets"]["active_set"] = if held["main_hand"].is_null() { J::Null } else { set };
    if held["off_hand"] == "shield" {
        let shield = json!({"armor_type": "shield", "inventory_item": "shield", "magic_bonus": 0});
        state.insert("worn_shield".into(), shield);
    } else {
        // The starter's own shield would be worn with nothing holding it, or held and not worn.
        state.insert("worn_shield".into(), J::Null);
        if state["weapon_sets"]["melee"]["off_hand"] == "shield" {
            state["weapon_sets"]["melee"]["off_hand"] = J::Null;
        }
    }
}

/// Gives a hero each Fighting Style the class and subclass grant by this level that the starter
/// hasn't: fighting with two weapons, which no play does.
fn train(class: &str, level: i64, data: &mut JsonMap, record: &J) {
    let tables = &record["participant_artifacts"][0]["initial_state_validation"]["definitions"];
    let subclass = data.get("subclasses").map_or(J::Null, |subclasses| subclasses[class].clone());
    let mut styles = data.get("fighting_styles").and_then(J::as_array).cloned().unwrap_or_default();
    for (source, grant) in tables["srd_fighting_style_grants"].as_object().unwrap() {
        let ours = grant["class_id"] == class && (grant["subclass"] == "" || grant["subclass"] == subclass);
        let due = ours && grant["feat"] == false && grant["level"].as_i64().unwrap() <= level;
        if due && !styles.iter().any(|style| style["source"] == *source) {
            styles.push(json!({"source": source, "style": "two_weapon_fighting"}));
        }
    }
    if !styles.is_empty() {
        data.insert("fighting_styles".into(), J::Array(styles));
    }
}

/// Gives a hero the spells the class and subclass have at this level: each source's own, then the
/// first of its lists that fit, until it holds as many as the Ruleset asks for.
fn learn(class: &str, hero: &J, data: &mut JsonMap, record: &J) {
    let level = hero["level"].as_i64().unwrap();
    let tables = &record["participant_artifacts"][0]["initial_state_validation"]["definitions"];
    let sources = &tables["spell_grants"];
    let now = |table: &J| table[usize::try_from(level).unwrap() - 1].as_u64().unwrap();
    if sources[class]["book"] == json!(true) {
        // Every spell of the class they could have written down.
        let could = |header: &J| {
            let tier = header["level"].as_u64().unwrap();
            tier > 0
                && tier <= now(&sources[class]["max_level"])
                && header["classes"].as_array().unwrap().contains(&json!(class))
        };
        let spells = tables["spell_casting"].as_object().unwrap().iter();
        let spells = spells.filter(|(spell, _)| hero["not_in_book"] != spell.as_str());
        let book: Vec<&String> = spells.filter(|(_, header)| could(header)).map(|(spell, _)| spell).collect();
        data.insert("wizard_spellbook".into(), json!(book));
    }
    let subclass = data.get("subclasses").map_or(J::Null, |chosen| chosen[class].clone());
    let automatic = sources[class]["automatic_sources"].as_array().cloned().unwrap_or_default();
    // One of the subclass's lists, where it asks for a choice among them: a Circle's land.
    let of_ours = |policy: &J| policy["class_id"] == class && policy["subclass"] == subclass;
    // The play may name it: `"source": "land_polar"`.
    let named = |id: &str| hero["source"].as_str().is_none_or(|source| source == id);
    let picked = sources.as_object().unwrap().iter().find(|(id, policy)| {
        subclass.is_string() && of_ours(policy) && !automatic.contains(&json!(id)) && named(id)
    });
    let picked = picked.map(|(id, _)| json!(id));
    let has_one = automatic.iter().any(|source| of_ours(&sources[source.as_str().unwrap()]));
    // The spells that come with what they chose for their class: `"data": {"cleric_order": "thaumaturge"}`.
    let chosen = hero["data"].as_object().into_iter().flat_map(JsonMap::values);
    let chosen: Vec<J> = chosen
        .filter(|one| {
            one.as_str().is_some_and(|one| sources.get(one).is_some_and(|of| of["class_id"] == class))
        })
        .cloned()
        .collect();
    for source in automatic.iter().chain(picked.iter().filter(|_| !has_one)).chain(&chosen) {
        let policy = &sources[source.as_str().unwrap()];
        let ours = policy["subclass"] == "" || policy["subclass"] == subclass;
        if policy["minimum"].as_i64().unwrap() > level || !ours {
            continue;
        }
        let grants = data["spellcasting_grants"].as_array_mut().expect("a caster's spell sources");
        let at = grants.iter().position(|grant| grant["source"] == *source).unwrap_or_else(|| {
            grants.push(json!({"source": source, "ability": policy["ability"], "spells": []}));
            grants.len() - 1
        });
        let known = grants[at]["spells"].as_array_mut().unwrap();
        for (spell, from) in policy["fixed"].as_object().unwrap() {
            if from.as_i64().unwrap() <= level && !known.contains(&json!(spell)) {
                known.push(json!(spell));
            }
        }
        let is_cantrip = |spell: &J| tables["spell_casting"][spell.as_str().unwrap()]["level"] == 0;
        let wants =
            |cantrip: bool| now(&policy[if cantrip { "complete_cantrips" } else { "complete_spells" }]);
        // What the play needs them to know takes the place of what the starter chose.
        for spell in hero["knows"][source.as_str().unwrap()].as_array().into_iter().flatten() {
            if known.contains(spell) {
                continue;
            }
            let cantrip = is_cantrip(spell);
            let alike = |one: &J| is_cantrip(one) == cantrip;
            if known.iter().filter(|one| alike(one)).count() as u64 >= wants(cantrip) {
                let asked = hero["knows"][source.as_str().unwrap()].as_array().unwrap();
                let spare = known.iter().position(|one| alike(one) && !asked.contains(one));
                known.remove(spare.expect("a spell to give up"));
            }
            known.push(spell.clone());
        }
        for (spell, header) in tables["spell_casting"].as_object().unwrap() {
            let of = |cantrip: bool| known.iter().filter(|spell| is_cantrip(spell) == cantrip).count() as u64;
            let (tier, cantrip) = (header["level"].as_u64().unwrap(), header["level"] == 0);
            let wanted = wants(cantrip);
            let listed = policy["lists"].as_array().unwrap().iter();
            let fits =
                tier >= policy["min_spell_level"].as_u64().unwrap() && tier <= now(&policy["max_level"]);
            let taught = listed.clone().any(|list| header["classes"].as_array().unwrap().contains(list));
            // Magical Discoveries is two spells whatever they are.
            let full = source == "magical_discoveries" && known.len() == 2;
            if fits && taught && !full && of(cantrip) < wanted && !known.contains(&json!(spell)) {
                known.push(json!(spell));
            }
        }
    }
}

/// The feature a `use` names, with what is picked for it: `"tireless"`,
/// or `{"font_of_magic": {"slot_level": 3}}`.
fn used(with: &J) -> (&str, JsonMap) {
    match with.as_object().and_then(|with| with.iter().next()) {
        Some((feature, picks)) => (feature, picks.as_object().unwrap().clone()),
        None => (with.as_str().expect("a feature"), JsonMap::new()),
    }
}

/// The hero's new list after a rest: as many of the class's spells as the play says give way to
/// others of its list the hero hasn't, of the levels they can prepare unless the play says which.
fn prepares(hero: &J, with: &J) -> Result<J, String> {
    let data = &hero["data"];
    let (class, level) = (&data["classes"][0]["id"], data["classes"][0]["level"].as_u64().unwrap());
    let record = read_json("rulesets/srd-lite/package-record.json");
    let tables = &record["participant_artifacts"][0]["initial_state_validation"]["definitions"];
    let policy = &tables["spell_grants"][class.as_str().unwrap()];
    let highest = policy["max_level"][usize::try_from(level).unwrap() - 1].as_u64().unwrap();
    let cantrips = with["cantrips"].is_u64();
    let many = with[if cantrips { "cantrips" } else { "spells" }].as_u64().expect("how many are replaced");
    let tiers = match with["of_level"].as_u64() {
        _ if cantrips => 0..=0,
        Some(tier) => tier..=tier,
        None => 1..=highest,
    };
    let grants = data["spellcasting_grants"].as_array().unwrap();
    let known =
        |spell: &str| grants.iter().any(|grant| grant["spells"].as_array().unwrap().contains(&json!(spell)));
    let headers = tables["spell_casting"].as_object().unwrap();
    let mut new = headers.iter().filter(|(spell, header)| {
        tiers.contains(&header["level"].as_u64().unwrap())
            && header["classes"].as_array().unwrap().contains(class)
            && !known(spell)
            && with["in"].as_str().is_none_or(|named| named == *spell)
    });
    let mut spells = grants.iter().find(|grant| grant["source"] == *class).unwrap()["spells"].clone();
    let old = spells.as_array_mut().unwrap().iter_mut();
    let alike = old.filter(|spell| (headers[spell.as_str().unwrap()]["level"] == 0) == cantrips);
    let mut replaced = 0;
    for spell in alike.take(usize::try_from(many).unwrap()) {
        *spell = json!(new.next().ok_or("SRD Lite has no other spell for them to prepare")?.0);
        replaced += 1;
    }
    assert_eq!(replaced, many, "the hero has too few spells to replace");
    let mut inputs = json!({"caster": HERO, "caster_state": HERO, "source": class, "spells": spells});
    if policy["book"] == json!(true) {
        inputs["spellbook_available"] = json!(true);
    }
    Ok(tool("prepare_srd_spells", inputs))
}

/// The cantrips a hero has of their class, whatever gives them.
fn cantrips_counted(class: &str, hero: &J) -> JsonMap {
    let record = read_json("rulesets/srd-lite/package-record.json");
    let tables = &record["participant_artifacts"][0]["initial_state_validation"]["definitions"];
    let grants = hero["data"]["spellcasting_grants"].as_array().unwrap().iter();
    let of_class =
        grants.filter(|grant| tables["spell_grants"][grant["source"].as_str().unwrap()]["class_id"] == class);
    let spells = of_class.flat_map(|grant| grant["spells"].as_array().unwrap());
    let cantrips = spells.filter(|spell| tables["spell_casting"][spell.as_str().unwrap()]["level"] == 0);
    json!({"cantrips": cantrips.count()}).as_object().unwrap().clone()
}

/// The spells of level 1 and higher a hero has of their class: chosen, always prepared, and both.
fn spells_counted(class: &str, hero: &J) -> JsonMap {
    let record = read_json("rulesets/srd-lite/package-record.json");
    let tables = &record["participant_artifacts"][0]["initial_state_validation"]["definitions"];
    let (mut chosen, mut always) = (0, 0);
    for grant in hero["data"]["spellcasting_grants"].as_array().unwrap() {
        let source = grant["source"].as_str().unwrap();
        let spells = grant["spells"].as_array().unwrap().iter();
        let count =
            spells.filter(|spell| tables["spell_casting"][spell.as_str().unwrap()]["level"] != 0).count();
        if source == class {
            chosen += count;
        } else if tables["spell_grants"][source]["class_id"] == class {
            always += count;
        }
    }
    let counted = json!({"chosen": chosen, "always_prepared": always, "total": chosen + always});
    counted.as_object().unwrap().clone()
}

/// Writes null where the play looks for nothing and the hero's saved state has no such place, because
/// a scenario never takes a missing place for an empty one. What is there stays as it is, so a check
/// that something is empty still fails when it isn't.
fn empty_places(play: &J, state: &mut J) {
    let steps = play["steps"].as_array().into_iter().flatten();
    for shown in steps.flat_map(|step| step["shows"].as_array().into_iter().flatten()) {
        let Some(at) = shown["at"].as_str().and_then(|at| at.strip_prefix("hero.")) else { continue };
        if shown.get("equals") != Some(&J::Null) {
            continue;
        }
        let (inside, name) = at.rsplit_once('.').unwrap_or(("", at));
        let inside = inside
            .split('.')
            .filter(|part| !part.is_empty())
            .try_fold(&mut *state, |of, part| of.get_mut(part));
        if let Some(fields) = inside.and_then(J::as_object_mut) {
            fields.entry(name).or_insert(J::Null);
        }
    }
}

/// The tool calls one thing done takes, by the hero as the campaign began.
fn calls(done: &J, hero: &J) -> Result<Vec<J>, String> {
    let (what, with) = done.as_object().expect("a thing done").iter().next().expect("what is done");
    Ok(match what.as_str() {
        "use" => {
            let (feature, picks) = used(with);
            let mut inputs = json!({"actor": HERO, "feature": feature});
            inputs.as_object_mut().unwrap().extend(picks);
            vec![tool("use_srd_feature", inputs)]
        }
        "rest" => rest(HERO, with.as_str().unwrap()),
        "prepares" => vec![prepares(hero, with)?],
        "minutes" => {
            vec![tool("advance_srd_lasting_time", json!({"elapsed_rounds": with.as_i64().unwrap() * 10}))]
        }
        "rounds" => vec![tool("advance_srd_lasting_time", json!({"elapsed_rounds": with}))],
        "checks" => vec![skill_check(HERO, with[0].as_str().unwrap(), with[1].as_str().unwrap())],
        "attacks" => vec![tool(
            "resolve_combat_attack",
            json!({"actor": HERO, "target": "wolf-1", "weapon": with["weapon"], "attack_sequence": "primary",
                   "use_graze_on_miss": false, "attack_mode": with["mode"], "attack_ability": with["ability"],
                   "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                   "target_is_charmer": false, "fear_source_in_sight": false, "wielding_two_handed": true}),
        )],
        "ends_the_turn" => vec![ends_the_turn()],
        "ends_the_fight" => vec![ends_the_fight()],
        "not_offered" => {
            let (name, inputs) = with.as_object().unwrap().iter().next().expect("what isn't offered");
            let mut call = tool(name, inputs.clone());
            call["not_offered"] = json!(true);
            vec![call]
        }
        name => vec![tool(name, with.clone())],
    })
}

/// `hero.hp`, `wolf.conditions` or another creature's by its id, `combat.turn_active`, `map.entities`,
/// or `did.0.card.details.1.value` for what came of the step's first thing done.
fn place(at: &str, ends: &[usize]) -> (J, Vec<J>) {
    let mut parts = at.split('.').map(|part| part.parse::<u64>().map_or_else(|_| json!(part), J::from));
    let root = parts.next().unwrap();
    let state = |of: &str| ("state".into(), vec![json!(ENTITIES), json!(of)]);
    let (subject, mut path) = match root.as_str().unwrap() {
        "hero" => state(HERO),
        "ally" => state(ALLY),
        "wolf" => state("wolf-1"),
        "combat" => ("state".into(), vec![json!(COMBAT)]),
        "state" => ("state".into(), vec![json!(LASTING)]),
        "map" => ("state".into(), vec![json!(LASTING), json!("spatial_scene")]),
        "did" => {
            let of = usize::try_from(parts.next().unwrap().as_u64().unwrap()).unwrap();
            ("tool_results".into(), vec![json!(ends[of]), json!("result")])
        }
        "answered" => ("receipt".into(), vec![]),
        other => state(other),
    };
    let mut parts = parts.peekable();
    if parts.next_if(|part| part == "card").is_some() {
        path.extend([json!("result"), json!("result_card")]);
    } else if parts.peek().is_some_and(|part| part == "context") {
        path.push(json!("result"));
    }
    path.extend(parts);
    (subject, path)
}

/// One case played: what went against the book, and what of the book the play doesn't look at.
fn played(class: &str, case: &J, play_of_it: &J) -> Result<Option<String>, String> {
    let id = case["id"].as_str().unwrap();
    let hero = &play_of_it["hero"];
    // The play is of the book's hero, not of one who makes the numbers come out.
    if let Some(level) = case["inputs"].get(format!("{class}_level")) {
        assert_eq!(&hero["level"], level, "{id}: the hero's level");
    }
    // A play beside the book has no book's hero to be held to.
    let in_the_book = case["inputs"].as_object().is_some_and(|inputs| !inputs.is_empty());
    if let Some(also) = hero.get("also").filter(|_| in_the_book) {
        // Where the book names no other class, the play says why its hero has one.
        match case["inputs"].get(format!("{}_level", also["class"].as_str().unwrap())) {
            Some(level) => assert_eq!(&also["level"], level, "{id}: the hero's level in the other class"),
            None => assert!(also["why"].is_string(), "{id}: why the hero has a level in another class"),
        }
    }
    for (short, ability) in ABILITIES {
        if let Some(score) = case["inputs"].get(short) {
            assert_eq!(&hero["abilities"][ability], score, "{id}: the hero's {ability}");
        }
    }
    let expected = match (case.get("srd_lite"), play_of_it["holds_to"].as_str()) {
        (None, None) | (Some(_), Some("book")) => &case["expected"],
        (Some(own), Some("srd_lite")) => own,
        (Some(_), _) => panic!("{id}: say whether SRD Lite is held to the book or to its own ruling"),
        (None, Some(_)) => panic!("{id}: the book has one answer"),
    };
    let mut unseen: Vec<&String> = expected.as_object().unwrap().keys().collect();
    let (character, mut state) = match cast(HERO, class, hero) {
        Ok(hero) => hero,
        Err(refused) => return Ok(Some(format!("{id}: the hero can't be made: {refused}"))),
    };
    empty_places(play_of_it, &mut state);
    if play_of_it["spells_counted"] == json!(true) || play_of_it["cantrips_counted"] == json!(true) {
        let cantrips = play_of_it["cantrips_counted"] == json!(true);
        let counted =
            if cantrips { cantrips_counted(class, &character) } else { spells_counted(class, &character) };
        let against = expected.as_object().unwrap() != &counted;
        return Ok(against.then(|| format!("{id}: {}\n{counted:?}, not {expected}", case["situation"])));
    }
    let (mut participants, mut entities) = (vec![character.clone()], json!({HERO: state}));
    let ally = play_of_it.get("ally");
    if let Some(ally) = ally {
        let (character, state) = cast(ALLY, ally["class"].as_str().expect("the ally's class"), ally)
            .unwrap_or_else(|refused| panic!("{id}: the ally can't be made: {refused}"));
        participants.push(character);
        entities[ALLY] = state;
    }
    if let Some(absent) = play_of_it.get("elsewhere") {
        let class = absent["class"].as_str().expect("the class of the one elsewhere");
        let (character, state) = cast("elsewhere", class, absent)
            .unwrap_or_else(|refused| panic!("{id}: the one elsewhere can't be made: {refused}"));
        participants.push(character);
        entities["elsewhere"] = state;
    }
    let mut rolls = Vec::new();
    let mut before = Vec::new();
    let mut starts_the_fight = J::Null;
    let creature = |block: &J| {
        let mut creature = sturdy_wolf();
        let of_the_map = |field: &str| matches!(field, "at" | "not_on_the_map");
        for (field, value) in block.as_object().into_iter().flatten().filter(|(field, _)| !of_the_map(field))
        {
            creature["arguments"][field] = value.clone();
        }
        creature
    };
    let others = || play_of_it["others"].as_array().into_iter().flatten();
    if play_of_it["fight"] != json!(true) {
        before.extend(others().map(creature));
    } else {
        rolls = [rolled(20, &[19]), rolled(20, &[1])].concat();
        let (other, kind) = if ally.is_some() { (ALLY, "humanoid") } else { ("wolf-1", "beast") };
        let there = [play_of_it["at"].as_f64().unwrap_or(5.0), 0.0, 0.0];
        let mut bodies = vec![body(HERO, [0.0, 0.0, 0.0], "humanoid"), body(other, there, kind)];
        if play_of_it["not_on_the_map"] == json!(true) {
            bodies[1]["metadata"]["player"] = J::Null;
        }
        if ally.is_none() {
            before.push(creature(&play_of_it["wolf"]));
        }
        for one in others() {
            before.push(creature(one));
            let stands = [one["at"][0].as_f64().unwrap(), one["at"][1].as_f64().unwrap(), 0.0];
            let mut stands_there = body(one["creature_id"].as_str().unwrap(), stands, "beast");
            if one["not_on_the_map"] == json!(true) {
                stands_there["metadata"]["player"] = J::Null;
            }
            bodies.push(stands_there);
        }
        let dark = &play_of_it["field"]["dark"];
        if !dark.is_null() {
            for each in &mut bodies {
                each["metadata"]["lighting"] = json!(dark.as_str().unwrap_or("darkness"));
            }
        }
        let mut scene = field(bodies);
        // Wide enough for what is just out of a feature's reach.
        scene["map"]["bounds"] = json!({"min": [-100, -100, 0], "max": [100, 100, 20]});
        scene["map"]["grid"]["origin"] = json!([-100, -100]);
        let ground = &play_of_it["field"];
        if ground["min"].is_array() {
            scene["map"]["bounds"] = json!({"min": ground["min"], "max": ground["max"]});
            scene["map"]["grid"]["origin"] = json!([ground["min"][0], ground["min"][1]]);
        }
        let boxes = |of: &str| ground[of].as_array().cloned().unwrap_or_default();
        let shape = |at: &J| json!({"kind": "box", "min": at["min"], "max": at["max"]});
        let hard = boxes("hard").into_iter().enumerate().map(|(index, at)| {
            json!({"id": format!("hard-{index}"), "map_id": "field", "shape": shape(&at),
                   "metadata": {"difficult": true, "plane": "material"}})
        });
        let light = (ground["lit"] == json!(true)).then(|| {
            json!({"id": "daylight", "map_id": "field", "shape": shape(&scene["map"]["bounds"]),
                   "metadata": {"lighting": "bright", "plane": "material"}})
        });
        scene["zones"] = hard.chain(light).collect();
        let walls = boxes("walls").into_iter().enumerate().map(|(index, at)| {
            json!({"id": format!("wall-{index}"), "map_id": "field", "volume": shape(&at), "active": true,
                   "movement": "blocking", "visibility": "opaque", "metadata": {"plane": "material"},
                   "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}})
        });
        let water = boxes("water").into_iter().enumerate().map(|(index, at)| {
            json!({"id": format!("water-{index}"), "map_id": "field", "volume": shape(&at), "active": true,
                   "movement": "passable", "occupies_cells": false, "visibility": "clear",
                   "metadata": {"plane": "material", "srd_water": {
                       "kind": "water_body", "flow": "standing", "body_category": "bounded",
                       "terrain_flow_direction": [0, 0, 0]}},
                   "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}})
        });
        scene["geometry"] = walls.chain(water).collect();
        for done in play_of_it["before_the_fight"].as_array().into_iter().flatten() {
            before.extend(calls(done, &character)?);
        }
        starts_the_fight = if play_of_it["others_fight"] == json!(true) {
            let others = others().map(|one| one["creature_id"].clone());
            let combatants: Vec<J> = [json!(HERO), json!(other)].into_iter().chain(others).collect();
            tool("start_group_combat_encounter", json!({"combatants": combatants, "combat_scenes": [scene]}))
        } else {
            tool(
                "start_combat_encounter_entities",
                json!({"first_actor": HERO, "second_actor": other, "first_surprised": false,
                       "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
            )
        };
        before.push(starts_the_fight.clone());
        if play_of_it["initiative"].is_array() {
            rolls =
                rolled(20, &serde_json::from_value::<Vec<i64>>(play_of_it["initiative"].clone()).unwrap());
        }
    }
    for roll in play_of_it["rolls"].as_array().into_iter().flatten() {
        rolls.extend(rolled(roll[0].as_i64().unwrap(), &[roll[1].as_i64().unwrap()]));
    }
    // Whose turn it is: the hero's, then the others' as `initiative` rolls them, high to low.
    let fighters = 2 + if play_of_it["others_fight"] == json!(true) { others().count() } else { 0 };
    let (mut fighting, mut turn) = (play_of_it["fight"] == json!(true), 0);
    let mut saved = Vec::new();
    let mut steps = Vec::new();
    let mut counted = std::collections::BTreeMap::<&str, i64>::new();
    let of_the_play = play_of_it["steps"].as_array().unwrap();
    for (index, one) in of_the_play.iter().enumerate() {
        // A session isn't stopped while a question waits for its answer.
        if index > 0 && of_the_play[index - 1]["asks"] != json!(true) {
            steps.push(json!({"kind": "resume", "expect": []}));
        }
        let mut replies = std::mem::take(&mut before);
        // What sets the play up has to work, or a refusal later in it would prove nothing.
        // Where the fight's start itself asks, that call is still waiting for the answer.
        let start_asks = one["asks"] == json!(true) && one["do"].as_array().is_none_or(Vec::is_empty);
        let mut opening: Vec<J> = (0..replies.len().saturating_sub(usize::from(start_asks)))
            .map(|nth| {
                json!({"subject": "tool_results", "path": [nth, "result", "status"], "equals": "action_committed"})
            })
            .collect();
        let pressed = one["press"].is_string() || one["on_the_map"].is_string() || one["chooses"].is_object();
        if pressed && !replies.is_empty() {
            steps.push(step(
                "I'm ready.",
                std::mem::take(&mut replies),
                J::Array(std::mem::take(&mut opening)),
            ));
        }
        let mut ends = Vec::new();
        for done in one["do"].as_array().into_iter().flatten() {
            if done["fights_again"] == json!(true) {
                replies.push(starts_the_fight.clone());
                (fighting, turn) = (true, 0);
            } else {
                replies.extend(calls(done, &character)?);
            }
            ends.push(replies.len() - 1);
            fighting &= done.get("ends_the_fight").is_none();
            turn = (turn + usize::from(done.get("ends_the_turn").is_some())) % fighters;
        }
        let expect = one["shows"].as_array().into_iter().flatten().filter_map(|shown| {
            if let Some(key) = shown["counts"].as_str() {
                *counted.entry(key).or_default() += 1;
            }
            let of_the_book = shown["book"].as_str().map(|key| {
                unseen.retain(|unseen| *unseen != key);
                let book = expected.get(key).unwrap_or_else(|| panic!("{id}: the book expects no {key}"));
                shown["part"].as_u64().map_or(book, |part| &book[usize::try_from(part).unwrap()])
            });
            let number = |of: &str| shown[of].as_i64();
            let value = match (shown.get("equals"), number("from"), number("above"), of_the_book) {
                (Some(equals), None, None, _) => equals.clone(),
                (None, Some(from), None, Some(book)) => json!(from - book.as_i64().unwrap()),
                (None, None, Some(above), Some(book)) => json!(above + book.as_i64().unwrap()),
                (None, None, None, Some(book)) => book.clone(),
                _ => panic!("{id}: {shown} says no value"),
            };
            let value = if shown["feet"] == json!(true) { json!(value.as_f64().unwrap()) } else { value };
            let at = shown["at"].as_str().unwrap();
            if let Some(at) = at.strip_prefix("saved.") {
                saved.push((at, value));
                return None;
            }
            let (subject, path) = place(at, &ends);
            Some(json!({"subject": subject, "path": path, "equals": value}))
        });
        let expect: Vec<J> = opening.into_iter().chain(expect).collect();
        if let Some(feature) = one["press"].as_str() {
            let mut selection = json!({"actor": HERO});
            if one["picks"].is_object() {
                selection["choices"] = one["picks"].clone();
            }
            let (surface, control) = match &one["on"] {
                J::Null => ("dnd-character", "feature"),
                J::String(on) if on == "party" => ("dnd-character", "feature-party"),
                on => {
                    let (chosen, control) =
                        if on.is_array() { ("aim_point", "feature-at") } else { ("target", "feature-on") };
                    selection[chosen] = on.clone();
                    selection["map_revision"] = json!(1 + one["after_moves"].as_u64().unwrap_or(0));
                    ("srd-coordinate-map", control)
                }
            };
            let looks = one["only_looks"] == json!(true);
            let mut pressed = json!({"kind": "player_action", "confirm": !looks, "preview_only": looks,
                "source": {"kind": "panel", "surface_id": surface, "action_id": format!("{control}.{feature}")},
                "selection": selection, "expect": expect});
            if one["refused"] == json!(true) {
                pressed["refused"] = json!(true);
            }
            steps.push(pressed);
            continue;
        }
        if let Some(control) = one["on_the_map"].as_str() {
            let mut selection = json!({"map_revision": 1, "actor": HERO});
            selection.as_object_mut().unwrap().extend(one["with"].as_object().unwrap().clone());
            let mut pressed = json!({"kind": "player_action", "confirm": true, "expect": expect,
                "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": control},
                "selection": selection});
            if one["refused"] == json!(true) {
                pressed["refused"] = json!(true);
            }
            steps.push(pressed);
            continue;
        }
        if one["chooses"].is_object() {
            let selection = json!({"character": HERO, "picks": {"class_options": one["chooses"]},
                                   "between_levels": true});
            let mut chooses = json!({"kind": "player_action", "source": {"kind": "level_up"},
                                     "selection": selection, "expect": expect});
            if one["refused"] == json!(true) {
                chooses["refused"] = json!(true);
            }
            steps.push(chooses);
            continue;
        }
        steps.push(match one["answer"].as_str() {
            Some(option) => json!({"kind": "resolve_choice", "option": option, "expect": expect}),
            // Nothing is told after a question: the turn waits for the answer.
            None if one["asks"] == json!(true) => {
                json!({"kind": "gm_turn", "message": "I do it.", "replies": replies, "expect": expect})
            }
            None if fighting && gms_turn(turn, hero, ally) => {
                json!({"kind": "gm_turn", "message": "I do it.", "replies": replies, "expect": expect,
                       "stopped": true})
            }
            None => step("I do it.", replies, J::Array(expect)),
        });
    }
    for (key, count) in counted {
        unseen.retain(|unseen| *unseen != key);
        assert_eq!(expected.get(key), Some(&json!(count)), "{id}: how often the play shows {key}");
    }
    if !unseen.is_empty() {
        return Err(format!("{id}: not looked at: {unseen:?}"));
    }
    let mut initial = vec![json!({"key": "entities", "value": entities})];
    if play_of_it["field"]["water"].is_array() {
        initial.push(json!({"key": "state", "value": {"has_srd_water_body": true}}));
    }
    let mut hidden: Vec<&str> =
        others().filter(|one| one["not_on_the_map"] == json!(true)).flat_map(called).collect();
    if play_of_it["not_on_the_map"] == json!(true) {
        hidden.extend(["wolf-1"].into_iter().chain(play_of_it["wolf"]["name"].as_str()));
    }
    let mut against = Vec::new();
    let result = play_then(
        json!({
            "id": id.replace(['.', '/', '_'], "-"), "description": case["situation"], "covers": [],
            "initial_state": initial,
            "participants": participants, "rolls": rolls, "steps": steps
        }),
        |directory| {
            passes_startup_check(directory);
            let found = saved.iter().map(|(at, value)| (at, value, in_the_campaign(directory, at)));
            against.extend(
                found
                    .filter(|(_, value, found)| found != *value)
                    .map(|(at, value, found)| format!("saved.{at}: {found}, not {value}")),
            );
            if !hidden.is_empty() {
                against.extend(told_of(directory, &hidden));
            }
        },
    );
    Ok((!passed(&result) || !against.is_empty()).then(|| {
        let played = serde_json::to_string_pretty(&result).unwrap();
        format!("{id}: {}\n{}\n{played}", case["situation"], against.join("\n"))
    }))
}

/// Whether the turn is of somebody the Game Master plays: not the hero's nor their ally's, unless they
/// are a companion.
fn gms_turn(turn: usize, hero: &J, ally: Option<&J>) -> bool {
    let of = match turn {
        0 => Some(hero),
        1 => ally,
        _ => None,
    };
    of.is_none_or(|of| of["data"]["party_role"] == "companion")
}

/// What a creature of a play is called: its id and its name.
fn called(creature: &J) -> impl Iterator<Item = &str> {
    ["creature_id", "name"].into_iter().filter_map(move |field| creature[field].as_str())
}

/// Where the calls that use a feature tell of a creature the player can't see: in the result the campaign
/// keeps, or in what the page is sent of it.
fn told_of(directory: &Path, hidden: &[&str]) -> Vec<String> {
    const USES: &str = "use_srd_feature";
    let kept: Vec<String> = saved_results(directory, &[USES]).iter().map(ToString::to_string).collect();
    let sent = the_page_is_sent(directory, USES);
    let mut told = Vec::new();
    for (place, texts) in [("the saved result", &kept), ("what the page is sent", &sent)] {
        if texts.is_empty() {
            told.push(format!("no feature was used, by {place}"));
        }
        for name in hidden {
            let times = texts.iter().map(|text| text.matches(name).count()).sum::<usize>();
            if times > 0 {
                told.push(format!("{place} tells of {name} {times} times"));
            }
        }
    }
    told
}

/// `begin_combat_turn.1.card.details.0.value`: a place in what the second such action came to, as the
/// campaign keeps it.
fn in_the_campaign(directory: &Path, at: &str) -> J {
    let mut parts = at.split('.');
    let (rule, nth) = (parts.next().unwrap(), parts.next().unwrap().parse::<i64>().unwrap());
    let campaign = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let kept = campaign.query_row(
        "SELECT result_json FROM actions WHERE tool_name = ?1 AND status = 'committed'
         ORDER BY resulting_revision LIMIT 1 OFFSET ?2",
        rusqlite::params![rule, nth],
        |row| row.get::<_, String>(0),
    );
    let Ok(kept) = kept else { return J::Null };
    let kept: J = serde_json::from_str(&kept).unwrap();
    parts.fold(kept, |inside, part| match part.parse::<usize>() {
        Ok(index) => inside[index].clone(),
        Err(_) => inside[if part == "card" { "result_card" } else { part }].clone(),
    })
}

/// A case about something SRD Lite doesn't have, such as a potion.
fn never_happens(case: &J) -> bool {
    case["srd_lite"]["kind"] == "can't happen in SRD Lite"
}

/// The features all of whose cases have a play, by the last part of the book's name for them, and
/// the ones a play uses or says it is of (`"feature": "thaumaturge"`).
pub(super) fn features_played() -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    for class in CLASSES {
        let plays = plays_of(class);
        found.extend(plays.values().filter_map(|play| play["feature"].as_str().map(str::to_owned)));
        for step in plays.values().flat_map(|play| play["steps"].as_array().into_iter().flatten()) {
            let done = step["do"].as_array().into_iter().flatten();
            found.extend(done.filter_map(|done| done.get("use").map(|with| used(with).0.to_owned())));
            found.extend(step["press"].as_str().map(str::to_owned));
        }
        let book = read_json(&format!("crates/sylvia-owner/tests/book_numbers/{class}.json"));
        for feature in book["features"].as_array().unwrap() {
            let cases = feature["cases"].as_array().unwrap();
            let seen = |case: &J| never_happens(case) || plays.contains_key(case["id"].as_str().unwrap());
            if !cases.is_empty() && cases.iter().all(seen) {
                found.insert(feature["key"].as_str().unwrap().rsplit('.').next().unwrap().to_owned());
            }
        }
    }
    let beside = read_json("crates/sylvia-owner/tests/srd_lite_features/plays/beside_the_book.json");
    let of = |play: &J| play["feature"].as_str().map(str::to_owned);
    found.extend(beside.as_object().unwrap().values().filter_map(of));
    found
}

/// Every play is of a case the book has.
#[test]
fn every_play_is_of_a_case_in_the_book() {
    for class in CLASSES.iter().chain([&GENERAL]) {
        let book = read_json(&format!("crates/sylvia-owner/tests/book_numbers/{class}.json"));
        let ids: Vec<&str> = book["features"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|feature| feature["cases"].as_array().unwrap())
            .map(|case| case["id"].as_str().unwrap())
            .collect();
        for id in plays_of(class).keys() {
            assert!(ids.contains(&id.as_str()), "{class}: the book has no case {id}");
        }
    }
}

/// The three counts the ready list goes by.
fn tally([right, of, wrong]: [usize; 3]) -> String {
    format!("{right} right, {wrong} wrong, {} can't be played yet, of {of} cases", of - right - wrong)
}

/// Every case of a class with a play comes out as the book says. The cases without one are listed,
/// with the three counts, by `--nocapture`.
fn comes_out_as_the_book_says(class: &str) {
    let (mut wrong, mut not_played) = (Vec::new(), Vec::new());
    // Which came out as the book says, of how many, and how many went against it.
    let mut counts = std::collections::BTreeMap::<&str, [usize; 3]>::new();
    let plays = plays_of(class);
    let book = read_json(&format!("crates/sylvia-owner/tests/book_numbers/{class}.json"));
    for feature in book["features"].as_array().unwrap() {
        let count = counts.entry(group(feature)).or_default();
        for case in feature["cases"].as_array().unwrap() {
            let id = case["id"].as_str().unwrap();
            count[1] += 1;
            let Some(one) = plays.get(id) else {
                let never = if never_happens(case) { " (it can't happen in SRD Lite)" } else { "" };
                not_played.push(format!("{id}{never}"));
                continue;
            };
            // No rule reads what the case is about, or it needs one that isn't there yet.
            if let Some(why) = one["told"].as_str().or(one["waits"].as_str()) {
                not_played.push(format!("{id} (not played: {why})"));
                continue;
            }
            // A general rule is no class's own, so its play says whose hero plays it.
            match played(one["class"].as_str().unwrap_or(class), case, one) {
                Ok(None) => count[0] += 1,
                Ok(Some(against)) => {
                    count[2] += 1;
                    wrong.push(against);
                }
                Err(missing) => not_played.push(missing),
            }
        }
    }
    println!("{class}, not played yet:\n{}", not_played.join("\n"));
    let mut all = [0; 3];
    for (group, count) in counts {
        println!("{class} {group}: {}", tally(count));
        all = [all[0] + count[0], all[1] + count[1], all[2] + count[2]];
    }
    println!("{class} in all: {}", tally(all));
    assert!(wrong.is_empty(), "{} cases went against the book:\n{}", wrong.len(), wrong.join("\n"));
}

/// What the book says without a number for it, and what the game does around it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_plays_beside_the_book_come_out() {
    let plays = read_json("crates/sylvia-owner/tests/srd_lite_features/plays/beside_the_book.json");
    let mut wrong = Vec::new();
    for (id, one) in plays.as_object().unwrap() {
        let case = json!({"id": id, "situation": one["situation"], "inputs": {}, "expected": {}});
        wrong.extend(played(one["class"].as_str().unwrap(), &case, one).unwrap());
    }
    assert!(wrong.is_empty(), "{} plays went wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Whether a step of a play uses `feature` and looks that it was used.
fn uses(play: &J, feature: &str) -> bool {
    play["steps"].as_array().into_iter().flatten().any(|step| {
        let shows = |at: &str, status: &str| {
            step["shows"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|shown| shown["at"] == at && shown["equals"] == status)
        };
        if let Some(pressed) = step["press"].as_str() {
            return pressed == feature && shows("answered.status", "committed");
        }
        step["do"].as_array().into_iter().flatten().enumerate().any(|(index, done)| {
            done.get("use").is_some_and(|with| used(with).0 == feature)
                && shows(&format!("did.{index}.status"), "action_committed")
        })
    })
}

/// No use of a feature tells the name or the id of a creature the player can't see. A feature that reaches
/// others has its own play of that beside the book; every other is played once more with an unseen enemy
/// near, and comes out as before. A new feature is played here without a line of code.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn no_feature_tells_of_a_creature_the_player_cannot_see() {
    let beside = read_json("crates/sylvia-owner/tests/srd_lite_features/plays/beside_the_book.json");
    let mut plays: Vec<(&str, String, J)> = Vec::new();
    for class in CLASSES {
        plays.extend(plays_of(class).into_iter().map(|(id, play)| (*class, id, play)));
    }
    let unseen = |play: &J| {
        let others = play["others"].as_array().into_iter().flatten();
        play["not_on_the_map"] == json!(true)
            || others.clone().any(|one| one["not_on_the_map"] == json!(true))
    };
    let of_its_own =
        |feature: &str| beside.as_object().unwrap().values().any(|play| unseen(play) && uses(play, feature));
    let mut wrong = Vec::new();
    for (feature, row) in rows() {
        if row.get("use").is_none() || of_its_own(&feature) {
            continue;
        }
        let playable = |play: &J| play["told"].is_null() && play["waits"].is_null() && uses(play, &feature);
        let mut found: Vec<_> = plays.iter().filter(|(_, _, play)| playable(play)).collect();
        // Beside a fight, where there is one.
        found.sort_by_key(|(_, _, play)| play["fight"] != json!(true));
        let Some((class, id, play)) = found.first() else {
            wrong.push(format!("{feature}: no play uses it and looks that it was used"));
            continue;
        };
        let mut play = play.clone();
        let mut others = play["others"].as_array().cloned().unwrap_or_default();
        others.push(json!({"creature_id": "lurker-1", "name": "Lurking Ghoul", "creature_type": "undead",
                           "at": [0, 15], "not_on_the_map": true}));
        play["others"] = J::Array(others);
        let book = read_json(&format!("crates/sylvia-owner/tests/book_numbers/{class}.json"));
        let cases = book["features"].as_array().unwrap().iter();
        let mut case = cases
            .flat_map(|feature| feature["cases"].as_array().unwrap())
            .find(|case| case["id"] == id.as_str())
            .expect("the book has the case")
            .clone();
        // Which of the scenarios of a sharded run this is.
        case["id"] = json!(format!("{id}-beside-one-unseen"));
        wrong.extend(played(class, &case, &play).unwrap().map(|against| format!("{feature}: {against}")));
    }
    assert!(wrong.is_empty(), "{} features went wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The book's rules that change what many features do.
const GENERAL: &str = "general-rules";

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_general_rules_come_out_as_the_book_says() {
    comes_out_as_the_book_says(GENERAL);
}

/// Every case file is one of a class or the general rules, so none is left unread.
#[test]
fn every_file_of_the_book_is_read() {
    let files = std::fs::read_dir(repository().join("crates/sylvia-owner/tests/book_numbers")).unwrap();
    for file in
        files.map(|file| file.unwrap().path()).filter(|file| file.extension().is_some_and(|it| it == "json"))
    {
        let name = file.file_stem().unwrap().to_str().unwrap();
        assert!(name == GENERAL || CLASSES.contains(&name), "nothing plays {name}.json");
    }
}

/// One test for each class, so they run side by side.
macro_rules! classes_play_the_book {
    ($($class:ident)*) => {
        const CLASSES: &[&str] = &[$(stringify!($class)),*];
        mod plays_the_book {
            $(
                #[test]
                #[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
                fn $class() {
                    super::comes_out_as_the_book_says(stringify!($class));
                }
            )*
        }
    };
}

classes_play_the_book! {
    barbarian bard cleric druid fighter monk paladin ranger rogue sorcerer warlock wizard
}

/// A campaign saved by `shipped` takes the rules update, and a character made before it uses a feature
/// from their own sheet, which the older rules had no button for: the button isn't grey for them.
fn a_saved_character_uses_a_feature_after_the_update(shipped: &str) {
    let hero = json!({"level": 2, "pools": {"spell_slot_1": [0, 2]}});
    let (character, state) = cast(HERO, "warlock", &hero).unwrap();
    let [update, resume] = takes_the_update();
    let slots = |left: i64| json!({"subject": "state", "path": [ENTITIES, HERO, "resources", "spell_slot_1"], "equals": left});
    let scenario = json!({
        "id": format!("feature-after-{shipped}"), "covers": [],
        "description": "A character of an older campaign uses a feature after the rules update.",
        "initial_state": [{"key": "entities", "value": {HERO: state}},
                          {"key": "state", "value": rift_state(shipped)}],
        "participants": [character], "rolls": [],
        "steps": [
            update,
            resume,
            {"kind": "player_action", "confirm": true,
             "source": {"kind": "panel", "surface_id": "dnd-character", "action_id": "feature.magical_cunning"},
             "selection": {"actor": HERO},
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}, slots(1)]},
            {"kind": "resume", "expect": [slots(1)]}
        ]
    });
    let live = |_: &Path| BundledSources::from_repository_root(&repository());
    let result = play_updating(shipped, scenario, live, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_saved_by_0_4_1_uses_a_feature_after_the_update() {
    a_saved_character_uses_a_feature_after_the_update("shipped-0.4.1");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_saved_by_0_4_2_uses_a_feature_after_the_update() {
    a_saved_character_uses_a_feature_after_the_update("shipped-0.4.2");
}
