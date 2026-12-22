//! What a saved call keeps after an update drops one of its tool's optional inputs. A Ruleset
//! finishes a saved call by naming a tool and each input it passes, so a leftover saved input goes
//! nowhere; and an input a call passes that its tool doesn't declare is ignored, not refused. The
//! rules update (`campaign_rules_update`) relies on both.

use serde_json::{json, Value as Json};
use sylvia_app::package_mechanic::materialize_package_mechanic;
use sylvia_base::JsonMap;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.tidewatch";

/// `finish` completes the saved throw through `call`. The saved throw still holds `keep_line`,
/// which `throw_rope` doesn't declare.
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
"
    )
}

/// How far the rope went, or `None` when the rules can't run the call.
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
    )
    .ok()?;
    let mut roots = JsonMap::new();
    roots.insert(
        format!("{NAMESPACE}.state"),
        json!({"saved_throw": {"tool": "throw_rope", "inputs": {"distance": 7, "keep_line": true}}}),
    );
    roots.insert(format!("{NAMESPACE}.entities"), json!({}));
    roots.insert(format!("{NAMESPACE}.combat"), json!({}));
    let outcome = mechanic
        .execute(&MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: roots,
            parameters: JsonMap::new(),
            participants: JsonMap::new(),
            choice_resolution: None,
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
