//! The completion dry run draws from its own stream (docs/design/engine-actions.md, section
//! 5.1): a scripted or recorded roll source installed for the process gives the real completion
//! its roll, not the dry run. Its own test file, so no other test rolls while the source is
//! installed.

use serde_json::{json, Value as Json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use sylvia_app::package_mechanic::materialize_package_mechanic;
use sylvia_base::JsonMap;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.dice";

const RUNTIME: &str = r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.dice
action_guarantees:
  format: 1
  pending:
    - kind: cast
      collection: state.pending
      kind_field: kind
      opened_by: [begin_cast]
      complete: {tool: complete_cast, id_parameter: pending_id}
      abandon: null
      no_abandon_reason: the cast resolves
      lifetime: turn_bound
tools:
  begin_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''cast'''}}
  complete_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - dice: {expression: d20}
        store_as: _cast_roll
      - set: {field: 'state.pending.{pending_id}.kind', value: '''done'''}
";

/// A scripted source counting the rolls it gives.
struct Counted(Arc<AtomicUsize>);

impl sylvia_engine::dice::RollSource for Counted {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(a)
    }
}

fn call(name: &str, state: &Json, pending_id: &str) -> Json {
    let declaration = ToolDeclaration {
        name: name.into(),
        capability: "test.dice".into(),
        input_schema: json!({"type": "object", "properties": {"pending_id": {"type": "string"}},
                             "required": ["pending_id"], "additionalProperties": false})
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
        &"d".repeat(64),
        &declaration,
        RUNTIME.as_bytes(),
        &[],
    )
    .unwrap();
    let mut roots = JsonMap::new();
    roots.insert(format!("{NAMESPACE}.state"), state.clone());
    let context = MechanicContext {
        campaign_id: "campaign".into(),
        campaign_revision: 1,
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: roots,
        parameters: json!({"pending_id": pending_id}).as_object().unwrap().clone(),
        participants: JsonMap::new(),
        choice_resolution: None,
        by_player: false,
    };
    let outcome = mechanic.execute(&context).unwrap();
    outcome
        .mutations
        .iter()
        .find(|mutation| mutation.key == "state")
        .map_or_else(|| state.clone(), |mutation| mutation.value.clone())
}

#[test]
fn the_dry_run_leaves_an_installed_roll_source_alone() {
    let given = Arc::new(AtomicUsize::new(0));
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Counted(Arc::clone(&given)))).unwrap();
    let opened = call("begin_cast", &json!({}), "a");
    let after_open = given.load(Ordering::SeqCst);
    let completed = call("complete_cast", &opened, "a");
    let after_complete = given.load(Ordering::SeqCst);
    drop(guard);
    assert_eq!(completed["pending"]["a"]["kind"], "done");
    assert_eq!(
        (after_open, after_complete),
        (0, 1),
        "the dry run took no scripted roll; the completion took one"
    );
}
