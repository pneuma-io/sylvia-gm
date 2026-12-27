//! What a saved call keeps after an update drops one of its tool's optional inputs. A Ruleset
//! finishes a saved call by naming a tool and each input it passes, so a leftover saved input goes
//! nowhere; and an input a call passes that its tool doesn't declare is ignored, not refused. A
//! field inside an object is different: a saved object is passed on whole, with a field its input
//! doesn't take. The rules update (`campaign_rules_update`) relies on all three.

use serde_json::{json, Value as Json};
use sylvia_app::package_mechanic::materialize_package_mechanic;
use sylvia_base::JsonMap;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.tidewatch";

/// `finish` completes the saved throw through `call`. The saved throw still holds `keep_line`,
/// which `throw_rope` doesn't declare, and a cargo with a `seal` that `stow` doesn't take.
fn runtime(call: &str) -> String {
    format!(
        r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.tidewatch
tools:
  finish:
    parameters: []
    effects:
      - set: {{field: _saved, value: state.saved_throw}}
{call}
  throw_rope:
    parameters:
      - {{name: distance, type: integer}}
    effects:
      - set: {{field: state.thrown, value: distance}}
  stow:
    parameters:
      - name: cargo
        type: array
        items: {{type: object, properties: {{hold: {{type: string}}}}, additionalProperties: false}}
    effects:
      - set: {{field: state.thrown, value: 'cargo[0]'}}
  signal:
    parameters:
      - {{name: flag, type: enum, enum_values: [red, green]}}
    effects:
      - set: {{field: state.thrown, value: flag}}
"
    )
}

/// What the call left in the state, or `None` when the rules can't run the call.
fn thrown(call: &str) -> Option<Json> {
    let declaration = ToolDeclaration {
        name: "finish".into(),
        capability: NAMESPACE.into(),
        input_schema: json!({"type": "object", "properties": {}, "required": [],
                             "additionalProperties": false})
        .as_object()
        .unwrap()
        .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &declaration,
        runtime(call).as_bytes(),
        &[],
    )
    .ok()?;
    let mut roots = JsonMap::new();
    roots.insert(
        format!("{NAMESPACE}.state"),
        json!({"saved_throw": {"tool": "throw_rope", "inputs": {"distance": 7, "keep_line": true},
                               "cargo": [{"hold": "aft", "seal": true}],
                               "listed": "green", "unlisted": "blue"}}),
    );
    roots.insert(format!("{NAMESPACE}.entities"), json!({}));
    roots.insert(format!("{NAMESPACE}.combat"), json!({}));
    let outcome = mechanic
        .execute(&MechanicContext {
            campaign_id: "campaign".into(),
            campaign_revision: 1,
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: roots,
            parameters: JsonMap::new(),
            participants: JsonMap::new(),
            choice_resolution: None,
            by_player: false,
        })
        .ok()?;
    let state = outcome.mutations.iter().find(|mutation| mutation.key == "state")?;
    Some(state.value["thrown"].clone())
}

/// The saved throw finishes: the call names the inputs it takes, and the leftover one stays behind.
#[test]
fn a_saved_call_finishes_with_an_input_its_tool_dropped() {
    let named = "      - call: throw_rope
        params: {distance: '{_saved.inputs.distance}'}";
    assert_eq!(thrown(named), Some(json!(7)));
}

/// A call that still passes the dropped input runs as well.
#[test]
fn a_call_may_pass_an_input_its_tool_does_not_declare() {
    let passed = "      - call: throw_rope
        params: {distance: '{_saved.inputs.distance}', keep_line: '{_saved.inputs.keep_line}'}";
    assert_eq!(thrown(passed), Some(json!(7)));
}

/// The rules have no way to pass on saved inputs whole, or to call a tool the save names. If one is
/// added, the rules update has to stop again for a dropped input a saved call may hold.
#[test]
fn a_saved_call_is_never_passed_on_whole() {
    let whole = "      - call: throw_rope
        params: '{_saved.inputs}'";
    assert_eq!(thrown(whole), None);
    let picked = "      - call: '{_saved.tool}'
        params: {distance: '{_saved.inputs.distance}'}";
    assert_eq!(thrown(picked), None);
}

/// A saved object goes on whole, and the engine doesn't look inside it: a field its input dropped
/// reaches the tool, which may write it anywhere. So a field dropped inside an input isn't left
/// behind, as a dropped input is, and stops the update.
#[test]
fn a_field_dropped_inside_an_input_still_reaches_the_tool() {
    let stow = "      - call: stow
        params: {cargo: '{_saved.cargo}'}";
    assert_eq!(thrown(stow), Some(json!({"hold": "aft", "seal": true})));
}

/// What a rules update accepts when it gives any text its first list of choices: a saved text in
/// the list finishes, and one the list leaves out is refused.
#[test]
fn a_saved_text_a_first_list_leaves_out_is_refused() {
    let signal = |saved: &str| {
        thrown(&format!("      - call: signal\n        params: {{flag: '{{_saved.{saved}}}'}}"))
    };
    assert_eq!(signal("listed"), Some(json!("green")));
    assert_eq!(signal("unlisted"), None);
}
