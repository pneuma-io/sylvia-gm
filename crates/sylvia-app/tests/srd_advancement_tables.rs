//! The SRD Lite advancement tables behind the level-up card agree with the definitions
//! `level_up_srd_character` and spellcasting already check against, so the card can't offer what
//! the engine refuses or hide what it accepts:
//!
//! - one row per class level, 1 to 20, with the subclass at class level 3 and the feat levels of
//!   SRD 5.2.1 (4, 8, 12, 16 and 19, plus Fighter 6 and 14 and Rogue 10): a two-point Ability
//!   Score Improvement budget, at level 19 too (Epic Boon gives an Epic Boon "or another feat of
//!   your choice", so the Ability Score Improvement feat), and Barbarian 20's Primal Champion
//!   (Strength and Constitution, 4 each) and Monk 20's Body and Mind (Dexterity and Wisdom, 4 each);
//! - each row's attacks per action go up where a feature that gives more attacks is granted;
//! - the Fighting Style levels match `srd_fighting_style_grants`;
//! - every class has a hit die and a multiclass requirement;
//! - each class spell list holds exactly that class's spells from `spell_casting`, at their levels;
//! - the two lists that repeat `spell_grants` (the rules can't walk a table by its keys) match it:
//!   the spells each source always gives, and the lineages of each species;
//! - the list of beasts a Wild Shape form is chosen from names every beast in `beast_forms`;
//! - the class and subclass features are the ones the SRD's class chapter prints, at their levels.

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use sylvia_base::yaml::safe_load;
use sylvia_base::Json;

fn runtime() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite/runtime/ruleset.yaml");
    let text = std::fs::read_to_string(path).unwrap();
    safe_load(&text).unwrap().to_json().unwrap()
}

fn definitions() -> Json {
    runtime()["definitions"].clone()
}

/// Every result card's own words for a value: its `labels`, wherever they are declared.
fn card_labels<'a>(value: &'a Json, found: &mut Vec<(&'a str, &'a str)>) {
    match value {
        Json::Object(fields) => {
            for (key, inner) in fields {
                match inner.as_object().filter(|_| key == "labels") {
                    Some(labels) => {
                        found.extend(
                            labels.iter().filter_map(|(id, name)| Some((id.as_str(), name.as_str()?))),
                        );
                    }
                    None => card_labels(inner, found),
                }
            }
        }
        Json::Array(items) => items.iter().for_each(|item| card_labels(item, found)),
        _ => {}
    }
}

#[test]
fn a_skill_or_tool_has_one_name_on_every_card() {
    let runtime = runtime();
    let definitions = &runtime["definitions"];
    let options = definitions["srd_advancement_option_sets"]["skills_and_tools"].as_array().unwrap();
    let names: BTreeMap<&str, &str> = options
        .iter()
        .map(|option| (option["id"].as_str().unwrap(), option["name"].as_str().unwrap()))
        .collect();
    let mut shown = Vec::new();
    card_labels(&runtime["tools"], &mut shown);
    let changed = definitions["srd_level_change_labels"]["names"].as_object().unwrap();
    shown.extend(changed.iter().map(|(id, name)| (id.as_str(), name.as_str().unwrap())));
    let tools: Vec<_> = shown.into_iter().filter(|(id, _)| names.contains_key(id)).collect();
    assert!(tools.len() > names.len(), "the cards name the tools");
    for (id, name) in tools {
        assert_eq!(name, names[id], "{id}");
        assert!(!name.contains('_'), "{name}");
    }
}

fn strings(value: &Json) -> BTreeSet<String> {
    value.as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_advancement_tables_agree_with_the_level_up_rules() {
    let definitions = definitions();
    let classes = strings(&definitions["srd_advancement_classes"]);
    assert_eq!(classes.len(), 12);
    let hit_dice: BTreeSet<String> =
        definitions["srd_advancement_hit_dice"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(classes, hit_dice, "every class has a hit die");
    for class in &classes {
        assert!(definitions["srd_advancement_class_names"][class].is_string(), "{class} has a name");
        assert!(definitions["srd_advancement_multiclass_requirements"][class].is_string(), "{class} gate");
        let rows = definitions["srd_advancement_class_levels"][class].as_array().unwrap();
        assert_eq!(rows.len(), 20, "{class} has 20 levels");
        let mut feat_levels = vec![4, 8, 12, 16, 19];
        match class.as_str() {
            "fighter" => feat_levels.extend([6, 14]),
            "rogue" => feat_levels.push(10),
            _ => {}
        }
        for (index, row) in rows.iter().enumerate() {
            let level = i64::try_from(index).unwrap() + 1;
            assert_eq!(row["level"], level, "{class} row {index}");
            assert_eq!(row["subclass"], level == 3, "{class} {level} subclass");
            let feat = feat_levels.contains(&level);
            let slot = if feat { format!("{class}_feat_{level}") } else { String::new() };
            assert_eq!(row["feat_slot"], slot.as_str(), "{class} {level} feat slot");
            let budget = match (class.as_str(), level) {
                ("barbarian" | "monk", 20) => 8,
                _ if feat => 2,
                _ => 0,
            };
            assert_eq!(row["ability_budget"], budget, "{class} {level} ability budget");
        }
    }
    let style_levels = definitions["srd_advancement_fighting_style_feature"].as_object().unwrap();
    for (class, level) in style_levels {
        let grant = &definitions["srd_fighting_style_grants"][class];
        assert_eq!(grant["level"], *level, "{class}'s Fighting Style level");
        let index = usize::try_from(level.as_i64().unwrap() - 1).unwrap();
        assert_eq!(
            definitions["srd_advancement_class_levels"][class][index]["fighting_style"],
            class.as_str(),
            "{class}'s row marks its Fighting Style"
        );
    }
}

/// Every row says how many attacks one Attack action gives. The count starts at 1 and goes up by one
/// on a row that grants a feature giving more attacks, and on no other row.
#[test]
fn attacks_per_action_rise_with_the_features_that_give_them() {
    const MORE_ATTACKS: [&str; 3] = ["extra_attack", "two_extra_attacks", "three_extra_attacks"];
    let definitions = definitions();
    for (class, rows) in definitions["srd_advancement_class_levels"].as_object().unwrap() {
        let mut attacks = 1;
        for row in rows.as_array().unwrap() {
            let features = strings(&row["feature_ids"]);
            if MORE_ATTACKS.iter().any(|feature| features.contains(*feature)) {
                attacks += 1;
            }
            assert_eq!(row["attacks_per_action"], attacks, "{class} {}", row["level"]);
        }
    }
}

#[test]
fn each_class_spell_list_holds_exactly_its_spells() {
    let definitions = definitions();
    let casting = definitions["spell_casting"].as_object().unwrap();
    let lists = definitions["srd_advancement_spell_lists"].as_object().unwrap();
    assert!(!lists.is_empty());
    for (list, by_level) in lists {
        let by_level = by_level.as_array().unwrap();
        assert_eq!(by_level.len(), 10, "{list}: cantrips and levels 1 to 9");
        let mut listed = BTreeSet::new();
        for (level, spells) in by_level.iter().enumerate() {
            for spell in spells.as_array().unwrap() {
                let spell = spell.as_str().unwrap();
                let entry = &casting.get(spell).unwrap_or_else(|| panic!("{list}: no spell {spell}"));
                assert_eq!(entry["level"], level, "{list}: {spell}'s level");
                assert!(strings(&entry["classes"]).contains(list), "{list}: {spell} isn't on the list");
                assert!(listed.insert(spell.to_owned()), "{list}: {spell} twice");
            }
        }
        let expected: BTreeSet<String> = casting
            .iter()
            .filter(|(_, entry)| strings(&entry["classes"]).contains(list))
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(listed, expected, "{list} holds every spell of its class");
    }
}

/// What `lists` holds for each key, against what `spell_grants` says it should: one line per key
/// that differs.
fn list_differences(table: &str, lists: &Json, expected: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    let mut listed = BTreeMap::new();
    let mut differences = Vec::new();
    for (key, items) in lists.as_object().unwrap() {
        let names = strings(items);
        if names.len() != items.as_array().unwrap().len() {
            differences.push(format!("{table}.{key} lists something twice"));
        }
        listed.insert(key.clone(), names);
    }
    let none = BTreeSet::new();
    let keys: BTreeSet<&String> = listed.keys().chain(expected.keys()).collect();
    for key in keys {
        let (has, wants) = (listed.get(key).unwrap_or(&none), expected.get(key).unwrap_or(&none));
        if has != wants {
            let missing: Vec<_> = wants.difference(has).collect();
            let extra: Vec<_> = has.difference(wants).collect();
            differences.push(format!("{table}.{key}: spell_grants also has {missing:?}, and not {extra:?}"));
        }
    }
    differences
}

fn spell_grant_differences(definitions: &Json) -> Vec<String> {
    let mut fixed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut lineages: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (source, grant) in definitions["spell_grants"].as_object().unwrap() {
        if let Some(spells) = grant["fixed"].as_object().filter(|spells| !spells.is_empty()) {
            fixed.insert(source.clone(), spells.keys().cloned().collect());
        }
        if let Some(species) = grant["species"].as_str().filter(|species| !species.is_empty()) {
            lineages.entry(species.to_owned()).or_default().insert(source.clone());
        }
    }
    let spells = "srd_advancement_fixed_spells";
    let species = "srd_species_lineages";
    let mut differences = list_differences(spells, &definitions[spells], &fixed);
    differences.extend(list_differences(species, &definitions[species], &lineages));
    differences
}

#[test]
fn the_lists_that_repeat_the_spell_grants_match_them() {
    let definitions = definitions();
    assert_eq!(spell_grant_differences(&definitions), Vec::<String>::new());
    // A spell or a lineage changed on one side only is named, with its source.
    let mut changed = definitions.clone();
    changed["spell_grants"]["druidic"]["fixed"]["light"] = json!(1);
    changed["srd_species_lineages"]["gnome"].as_array_mut().unwrap().remove(0);
    assert_eq!(
        spell_grant_differences(&changed),
        [
            r#"srd_advancement_fixed_spells.druidic: spell_grants also has ["light"], and not []"#,
            r#"srd_species_lineages.gnome: spell_grants also has ["gnome_forest"], and not []"#,
        ]
    );
}

/// A level's choice that takes its options from a set can also list them itself, as the rules did
/// before: an update never drops a list a campaign's rules have. The two hold the same options.
#[test]
fn a_choice_with_its_own_list_and_a_set_holds_the_same_options() {
    fn choices<'a>(value: &'a Json, found: &mut Vec<&'a Json>) {
        match value {
            Json::Object(map) if map.contains_key("option_set") && map.contains_key("options") => {
                found.push(value);
            }
            Json::Object(map) => map.values().for_each(|value| choices(value, found)),
            Json::Array(items) => items.iter().for_each(|value| choices(value, found)),
            _ => {}
        }
    }
    let definitions = definitions();
    let mut found = Vec::new();
    choices(&definitions, &mut found);
    let sets = &definitions["srd_advancement_option_sets"];
    let both: Vec<&Json> = found
        .into_iter()
        .filter(|choice| {
            choice["option_set"] != "" && choice["options"].as_array().is_some_and(|own| !own.is_empty())
        })
        .collect();
    assert!(!both.is_empty());
    for choice in both {
        assert_eq!(choice["options"], sets[choice["option_set"].as_str().unwrap()], "{}", choice["id"]);
    }
}

#[test]
fn the_list_of_beast_forms_names_every_beast() {
    let definitions = definitions();
    let beasts: BTreeSet<String> = definitions["beast_forms"].as_object().unwrap().keys().cloned().collect();
    let listed = definitions["srd_beast_form_ids"].as_array().unwrap();
    assert_eq!(strings(&definitions["srd_beast_form_ids"]), beasts);
    assert_eq!(listed.len(), beasts.len(), "each beast once");
}

#[test]
fn the_class_and_subclass_features_are_the_printed_ones() {
    let definitions = definitions();
    let path = "../../rulesets/srd-lite/content/corpus/classes.json";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    let chapter: Json = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let pages = chapter["page_records"].as_array().unwrap().iter();
    let text: Vec<&str> = pages.map(|page| page["text"].as_str().unwrap()).collect();
    let printed: BTreeSet<(i64, String)> = text
        .join("\n")
        .lines()
        .filter_map(|line| line.strip_prefix("Level ")?.split_once(": "))
        .filter_map(|(level, name)| Some((level.parse().ok()?, name.trim().replace('’', "'"))))
        .collect();
    let features = |rows: &Json| -> BTreeSet<(i64, String)> {
        let rows = rows.as_array().unwrap().iter();
        rows.flat_map(|row| {
            let level = row["level"].as_i64().unwrap();
            strings(&row["features"]).into_iter().map(move |name| (level, name))
        })
        .collect()
    };
    let mut listed = BTreeSet::new();
    let mut described = BTreeSet::new();
    for class in strings(&definitions["srd_advancement_classes"]) {
        let of_class = features(&definitions["srd_advancement_class_levels"][&class]);
        let named =
            format!("{} Subclass", definitions["srd_advancement_class_names"][&class].as_str().unwrap());
        let is_subclass = |name: &str| name == "Subclass feature" || name == named;
        let levels: BTreeSet<i64> =
            of_class.iter().filter(|(_, name)| is_subclass(name)).map(|(level, _)| *level).collect();
        for subclass in definitions["srd_advancement_subclasses"][&class].as_array().unwrap() {
            let id = subclass["id"].as_str().unwrap();
            let of_subclass = features(&definitions["srd_advancement_subclass_features"][id]);
            let given: BTreeSet<i64> = of_subclass.iter().map(|(level, _)| *level).collect();
            assert_eq!(given, levels, "{id} has features at {class}'s subclass levels");
            let unprinted: Vec<_> = of_subclass.difference(&printed).collect();
            assert!(unprinted.is_empty(), "{id}: not printed: {unprinted:?}");
            described.insert(id.to_owned());
            listed.extend(of_subclass);
        }
        // The class tables add how often or which ("Action Surge (one use)").
        listed.extend(
            of_class
                .into_iter()
                .map(|(level, name)| (level, name.split(" (").next().unwrap_or_default().to_owned())),
        );
    }
    // A feature a player can't have yet isn't named to them: this one casts a spell no class here learns.
    let unnamed = BTreeSet::from([(2, "Wild Companion".to_owned())]);
    let left_out: BTreeSet<_> = printed.difference(&listed).cloned().collect();
    assert_eq!(left_out, unnamed, "printed features no level names");
    let named: BTreeSet<String> =
        definitions["srd_advancement_subclass_features"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(named, described, "every subclass on offer has its features");
}
