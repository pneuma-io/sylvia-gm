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
//! - the list of beasts a Wild Shape form is chosen from names every beast in `beast_forms`.

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use sylvia_base::yaml::safe_load;
use sylvia_base::Json;

fn definitions() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite/runtime/ruleset.yaml");
    let text = std::fs::read_to_string(path).unwrap();
    safe_load(&text).unwrap().to_json().unwrap()["definitions"].clone()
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

#[test]
fn the_list_of_beast_forms_names_every_beast() {
    let definitions = definitions();
    let beasts: BTreeSet<String> = definitions["beast_forms"].as_object().unwrap().keys().cloned().collect();
    let listed = definitions["srd_beast_form_ids"].as_array().unwrap();
    assert_eq!(strings(&definitions["srd_beast_form_ids"]), beasts);
    assert_eq!(listed.len(), beasts.len(), "each beast once");
}
