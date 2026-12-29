//! What a shipped character may carry, against a small ruleset whose Inventory panel names a rope
//! and counts beads.

use super::*;
use crate::package_materialization::materialize_package_archive;
use crate::ruleset_source::compile_ruleset_source;
use serde_json::json;
use sylvia_base::Json;
use sylvia_domain::package_archive::admit_package_archive;

const SOURCE: &str = "format: 1
id: example.bead-rules
version: 1.0.0
label: Bead Rules
publisher: Example author
mechanic_families:
  trade:
    parameters: []
    pre_conditions: []
    effects:
    - log:
        message: A trade is made.
    narrative: {}
public_actions:
- name: trade_beads
  family: trade
  description: Trade beads.
  configure: {}
  capability: example.bead-rules.trade
  state_predicates: []
  turn_statuses:
  - open
  writers:
  - dm
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts: []
ui_surfaces:
- id: pack
  capability: example.bead-rules.trade
  renderer: inventory
  source:
    kind: literal
    value:
      item_names:
        rope: Hemp Rope
        bead: '{count} glass beads'
        9_beads: 9 glass beads
        some_beads: some glass beads
  actions: []
operating_guide: null
";

/// The bead ruleset, its panel drawn by this renderer.
fn ruleset(renderer: &str) -> AdmittedPackageArchive {
    let source = SOURCE.replacen("renderer: inventory", &format!("renderer: {renderer}"), 1);
    let draft = compile_ruleset_source(source.as_bytes()).expect("the bead ruleset compiles").draft;
    let archive = materialize_package_archive(&[draft]).expect("the bead ruleset archives");
    admit_package_archive(&archive.archive).expect("the archive admits")
}

/// Each finding's code and path about this pack.
fn found(renderer: &str, state: &Json) -> Vec<(String, String)> {
    let admitted = ruleset(renderer);
    check_shipped_pack(&admitted.manifests[0], "crew.json", "$[2].entity_state", state)
        .into_iter()
        .map(|finding| {
            assert_eq!(finding.file.as_deref(), Some("crew.json"));
            assert!(RULES.iter().any(|rule| rule.code == finding.code), "{}", finding.code);
            (finding.code, finding.path.unwrap())
        })
        .collect()
}

fn at(code: &str, index: usize) -> (String, String) {
    (code.to_owned(), format!("$[2].entity_state.inventory[{index}]"))
}

#[test]
fn a_counted_pack_of_named_items_has_no_finding() {
    let pack = json!({"inventory": ["rope", "bead", "some_beads"],
                      "inventory_quantities": {"rope": 1, "bead": 9, "some_beads": 1}});
    assert_eq!(found("inventory", &pack), []);
    assert_eq!(found("inventory", &json!({})), []);
}

#[test]
fn an_unnamed_item_an_uncounted_one_and_an_amount_are_each_found() {
    let pack = json!({"inventory": ["rope", "anchor", "9_beads"],
                      "inventory_quantities": {"anchor": 1, "9_beads": 1}});
    let expected =
        [at("shipped_item_uncounted", 0), at("shipped_item_unnamed", 1), at("shipped_item_amount", 2)];
    assert_eq!(found("inventory", &pack), expected);
}

#[test]
fn a_pack_lists_the_ammunition_a_character_can_shoot() {
    let pack = |listed: bool, counted: i64, shots: i64| {
        json!({"inventory": if listed { vec!["rope", "bead"] } else { vec!["rope"] },
               "inventory_quantities": {"rope": 1, "bead": counted}, "ammunition": {"bead": shots}})
    };
    assert_eq!(found("inventory", &pack(true, 20, 20)), []);
    assert_eq!(found("inventory", &pack(false, 0, 0)), []);
    let unlisted = ("shipped_shots_unlisted".to_owned(), "$[2].entity_state.ammunition.bead".to_owned());
    for (listed, counted, shots) in [(false, 20, 20), (true, 19, 20), (true, 20, 0)] {
        assert_eq!(
            found("inventory", &pack(listed, counted, shots)),
            std::slice::from_ref(&unlisted),
            "{listed} {counted}"
        );
    }
}

#[test]
fn a_ruleset_without_an_inventory_panel_holds_a_pack_to_nothing() {
    assert_eq!(found("key_value", &json!({"inventory": ["anchor"]})), []);
}
