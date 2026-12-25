//! `cast_self_mark_missing`, against a runtime and a panel made up for these tests: a map whose one
//! control works a charm on one creature.

use super::rules_cast_marks::unmarked;
use serde_json::json;
use sylvia_base::yaml::safe_load;

/// Where the runtime `text` aims a charm without saying whether it can go to its user.
fn missing(text: &str) -> Vec<String> {
    let bindings = json!({"user": "actor", "at": "target", "charm": "spell", "cost": "slot"});
    let crowd = json!({"user": "actor", "at": "targets", "charm": "spell", "cost": "slot"});
    let record = json!({"ui_surfaces": [{"id": "hall", "actions": [
        {"id": "charm", "bindings": bindings}, {"id": "charm-many", "bindings": crowd}, {"id": "wait"}]}]});
    let found = unmarked("example.charms", &record, &safe_load(text).unwrap());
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
