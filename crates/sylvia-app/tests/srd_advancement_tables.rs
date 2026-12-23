//! The SRD Lite advancement tables behind the level-up card agree with the definitions
//! `level_up_srd_character` and spellcasting already check against, so the card can't offer what
//! the engine refuses or hide what it accepts:
//!
//! - one row per class level, 1 to 20, with the subclass at class level 3 and the feat levels of
//!   SRD 5.2.1 (4, 8, 12, 16 and 19, plus Fighter 6 and 14 and Rogue 10): a two-point Ability
//!   Score Improvement budget, at level 19 too (Epic Boon gives an Epic Boon "or another feat of
//!   your choice", so the Ability Score Improvement feat), and Barbarian 20's Primal Champion
//!   (Strength and Constitution, 4 each);
//! - each row's attacks per action go up where a feature that gives more attacks is granted;
//! - the Fighting Style levels match `srd_fighting_style_grants`;
//! - every class has a hit die and a multiclass requirement;
//! - each class spell list holds exactly that class's spells from `spell_casting`, at their levels.

use std::collections::BTreeSet;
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
                ("barbarian", 20) => 8,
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
