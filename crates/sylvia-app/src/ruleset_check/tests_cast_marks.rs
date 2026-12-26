//! `cast_self_mark_missing`, against a runtime and a panel made up for these tests: a map whose one
//! control works a charm on one creature.

use super::rules_cast_marks::unmarked;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use sylvia_base::yaml::{safe_load, Data};
use sylvia_base::Json;

/// Where the runtime `text` aims a charm without saying whether it can go to its user.
fn missing(text: &str) -> Vec<String> {
    let bindings = json!({"user": "actor", "at": "target", "charm": "spell", "cost": "slot"});
    let crowd = json!({"user": "actor", "at": "targets", "charm": "spell", "cost": "slot"});
    let record = json!({"ui_surfaces": [{"id": "hall", "actions": [
        {"id": "charm", "bindings": bindings}, {"id": "charm-many", "bindings": crowd}, {"id": "wait"}]}]});
    let found = unmarked("example.charms", &record, &data(text));
    assert!(found.iter().all(|finding| finding.code == "cast_self_mark_missing"));
    found.into_iter().map(|finding| finding.path.unwrap()).collect()
}

#[test]
fn once_one_charm_is_marked_every_charm_at_one_target_must_be() {
    let marked = "
definitions:
  aims:
    glow: {action: charm, self: true}
    sting: {action: charm}
    hush: {action: charm, self: false}
    chorus: {action: charm-many, limits: {first: 2}}
tools:
  list_charms:
    effects:
    - set: {field: _aim, value: {action: \"'charm'\"}}
    - set: {field: _aim, value: {action: \"'charm'\", self: charm in definitions.on_oneself}}
    - list_push: {list: _charms, value: {spell: _charm, label: _label, slots: _slots}}
    - list_push: {list: _charms, value: {spell: _charm, label: _label, slots: _slots, targeting: _aim}}
    # A step that names the control and more isn't an aim.
    - log: {action: charm, message: A charm is worked.}
";
    assert_eq!(
        missing(marked),
        [
            "$.definitions.aims.sting",
            "$.tools.list_charms.effects[0].set.value",
            "$.tools.list_charms.effects[2].list_push.value",
        ]
    );
}

#[test]
fn a_ruleset_that_marks_no_charm_is_left_to_its_rules() {
    assert!(missing("definitions: {aims: {glow: {action: charm}, sting: {action: charm}}}").is_empty());
}

/// Every spell the shipped rules aim at one target is aimed in words this rule reads. One aimed by a formula
/// would be left out of the findings; it is named here instead.
#[test]
fn no_shipped_spell_is_aimed_where_the_rule_cant_see() {
    let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite");
    let read = |file: &str| std::fs::read_to_string(rules.join(file)).unwrap();
    let record: Json = serde_json::from_str(&read("package-record.json")).unwrap();
    let runtime = data(&read("runtime/ruleset.yaml"));
    assert_eq!(unseen(&record, &runtime), Vec::<String>::new());
}

#[test]
fn a_charm_aimed_by_a_formula_is_named() {
    let record = json!({"ui_surfaces": [{"id": "hall", "actions": [{"id": "charm"}, {"id": "wait"}]}]});
    let list = |aim: &str, entry: &str| {
        let text = format!(
            "
definitions:
  aims: {{glow: {{action: charm}}, sting: {{action: \"if(late, 'wait', 'charm')\"}}}}
  others: {{hush: {{action: charm}}}}
tools:
  list_charms:
    effects:
    - set: {{field: _aim, value: {aim}}}
    - list_push: {{list: _charms, value: {{spell: _charm, label: _label, slots: _slots, targeting: {entry}}}}}
"
        );
        unseen(&record, &data(&text))
    };
    assert_eq!(list("'definitions.others[_charm]'", "_aim"), Vec::<String>::new());
    assert_eq!(list("{action: \"'charm'\"}", "_aim"), Vec::<String>::new());
    assert_eq!(list("'definitions.aims[_charm]'", "_aim"), ["sting"]);
    assert_eq!(list("aim_for(_charm)", "_aim"), ["aim_for(_charm)"]);
    assert_eq!(list("{action: _how}", "_aim"), ["_how"]);
    assert_eq!(list("'definitions.others[_charm]'", "aim_for(_charm)"), ["aim_for(_charm)"]);
}

fn data(text: &str) -> Data {
    safe_load(text).unwrap().to_data().unwrap().unwrap()
}

/// The aims given to a castable spell that `unmarked` can't read: by the spell's id in a table of aims, else
/// by the formula.
fn unseen(record: &Json, runtime: &Data) -> Vec<String> {
    let surfaces = record["ui_surfaces"].as_array().into_iter().flatten();
    let actions = surfaces.flat_map(|surface| surface["actions"].as_array().into_iter().flatten());
    let controls: BTreeSet<&str> = actions.filter_map(|action| action["id"].as_str()).collect();
    let mut written = Written::default();
    written.read(runtime);
    let mut found = Vec::new();
    for aim in written.given {
        // A spell is given an aim as it is, or one a step put by before.
        let values = aim.as_str().and_then(|name| written.set.get(name));
        for value in values.map_or(vec![aim], Clone::clone) {
            let table = value.as_str().and_then(|text| text.strip_prefix("definitions.")?.split_once('['));
            let named = table.and_then(|(name, _)| runtime.get_str("definitions")?.get_str(name));
            let aims = match named {
                Some(Data::Dict(aims)) => aims.iter().map(|(spell, aim)| (spell.as_str(), aim)).collect(),
                _ => vec![(None, value)],
            };
            for (spell, aim) in aims {
                let action = aim.get_str("action").and_then(Data::as_str);
                if !action.is_some_and(|action| controls.contains(action.trim_matches(['\'', '"']))) {
                    let formula = action.or(aim.as_str()).unwrap_or("not an aim");
                    found.push(spell.unwrap_or(formula).to_owned());
                }
            }
        }
    }
    found
}

/// What a runtime writes: the aim of every castable spell, and every value a step puts by, by its name.
#[derive(Default)]
struct Written<'a> {
    given: Vec<&'a Data>,
    set: BTreeMap<&'a str, Vec<&'a Data>>,
}

impl<'a> Written<'a> {
    fn read(&mut self, value: &'a Data) {
        match value {
            Data::Dict(pairs) => {
                if ["spell", "label", "slots"].iter().all(|field| value.get_str(field).is_some()) {
                    self.given.extend(value.get_str("targeting"));
                }
                if let (Some(field), Some(put)) =
                    (value.get_str("field").and_then(Data::as_str), value.get_str("value"))
                {
                    self.set.entry(field).or_default().push(put);
                }
                for (_, inner) in pairs {
                    self.read(inner);
                }
            }
            Data::List(items) => items.iter().for_each(|item| self.read(item)),
            _ => {}
        }
    }
}
