//! Spending a tool's declared cost and refreshing per-turn resources (`sylvia_engine::exec::
//! spending`), run through the package mechanic on a small made-up runtime: sailors on a watch
//! who fire loaded shots, refilled from stamina, and spend nerve.

use serde_json::{json, Value as Json};
use sylvia_app::package_mechanic::{materialize_package_mechanic, MechanicFailure, PackageMechanic};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.tidewatch";

/// Shots refresh to one at a sailor's turn start and are refilled from stamina; stamina
/// refreshes to the sailor's most; nerve is spent as stored and never refreshes.
const RUNTIME: &str = r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.tidewatch
state_kinds:
  sailor:
    type: object
    properties:
      stamina: {type: integer}
      max_stamina: {type: integer}
      shots: {type: integer}
      nerve: {type: integer}
resources:
  stamina:
    label: Stamina
    kind: sailor
    field: stamina
    refresh: {at: turn_start, to: actor_state.max_stamina}
  shots:
    label: Loaded shot
    kind: sailor
    field: shots
    refresh: {at: turn_start, to: 1}
    refill: {from: stamina, spend: 1, gives: 1}
  nerve:
    label: Nerve
    kind: sailor
    field: nerve
action_guarantees:
  format: 1
  boundaries:
    turn_start: [{tool: begin_turn, holder: sailor}]
    fight_end: [end_fight]
procedures:
  salute:
    trigger: on_salute
    steps:
      - call: fire_shot
        params: {sailor: '{sailor}'}
tools:
  fire_shot:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
      - {name: lands, type: boolean, required: false, default: true}
    spends:
      - {resource: shots, amount: 1, holder: sailor}
    effects:
      - require: {condition: lands == true, error: The shot has nowhere to land.}
      - set: {field: state.fired_with, value: sailor.shots}
  steady:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    spends:
      - one_of:
          - {resource: nerve, amount: 1, holder: sailor}
          - {resource: stamina, amount: 2, holder: sailor}
    effects:
      - set: {field: state.steadied, value: true}
  volley:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    effects:
      - call: fire_shot
        params: {sailor: '{_sailor_id}'}
      - call: fire_shot
        params: {sailor: '{_sailor_id}'}
  salute:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    effects:
      - trigger: {name: on_salute, context: {sailor: '{_sailor_id}'}}
      - defer: {call: fire_shot, params: {sailor: '{_sailor_id}'}}
  begin_turn:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    effects:
      - set: {field: state.turn_of, value: sailor.stamina}
  begin_round:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    effects:
      - call: begin_turn
        params: {sailor: '{_sailor_id}'}
  end_fight:
    parameters: []
    effects:
      - set: {field: state.fight_over, value: true}
";

fn mechanic(name: &str) -> PackageMechanic {
    let mut properties = JsonMap::new();
    let mut required = Vec::new();
    if name != "end_fight" {
        properties.insert("sailor".into(), json!({"type": "string", "x-sylvia-gm-reference": "entity"}));
        required.push("sailor");
    }
    if name == "fire_shot" {
        properties.insert("lands".into(), json!({"type": "boolean"}));
    }
    let declaration = ToolDeclaration {
        name: name.into(),
        capability: NAMESPACE.into(),
        input_schema: json!({"type": "object", "properties": properties, "required": required,
                             "additionalProperties": false})
        .as_object()
        .unwrap()
        .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    materialize_package_mechanic(NAMESPACE, "1.0.0", &"a".repeat(64), &declaration, RUNTIME.as_bytes())
        .unwrap_or_else(|error| panic!("{name} materializes: {error:?}"))
}

/// The campaign's roots: `state`, `entities` and `combat`.
#[derive(Debug, Clone, PartialEq)]
struct Watch {
    state: Json,
    entities: Json,
    combat: Json,
}

impl Watch {
    fn new(entities: Json) -> Self {
        Self { state: json!({}), entities, combat: json!({}) }
    }

    fn running(mut self) -> Self {
        self.combat = json!({"turns_running": true});
        self
    }

    fn context(&self, parameters: Json) -> MechanicContext {
        let mut roots = JsonMap::new();
        roots.insert(format!("{NAMESPACE}.state"), self.state.clone());
        roots.insert(format!("{NAMESPACE}.entities"), self.entities.clone());
        roots.insert(format!("{NAMESPACE}.combat"), self.combat.clone());
        MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: roots,
            parameters: parameters.as_object().unwrap().clone(),
            participants: JsonMap::new(),
            choice_resolution: None,
        }
    }

    fn call(&self, name: &str, parameters: Json) -> Result<MechanicOutcome, MechanicFailure> {
        mechanic(name).execute(&self.context(parameters))
    }

    /// The watch after a call that succeeds.
    fn after(&self, name: &str, parameters: Json) -> Self {
        let outcome = self.call(name, parameters).unwrap_or_else(|error| panic!("{name} runs: {error:?}"));
        let mut next = self.clone();
        for mutation in outcome.mutations.iter().filter(|mutation| mutation.namespace == NAMESPACE) {
            match mutation.key.as_str() {
                "state" => next.state = mutation.value.clone(),
                "entities" => next.entities = mutation.value.clone(),
                "combat" => next.combat = mutation.value.clone(),
                other => panic!("unexpected root {other}"),
            }
        }
        next
    }

    fn refusal(&self, name: &str, parameters: Json) -> String {
        match self.call(name, parameters) {
            Err(MechanicFailure::Rejected(error)) => error.message().to_owned(),
            other => panic!("expected {name} to be refused, got {other:?}"),
        }
    }
}

fn ann() -> Json {
    json!({"sailor": "ann"})
}

#[test]
fn a_decided_run_pays_its_cost_before_its_effects() {
    let watch = Watch::new(json!({"ann": {"shots": 2, "stamina": 3}})).running();
    let after = watch.after("fire_shot", ann());
    assert_eq!(after.entities["ann"]["shots"], 1);
    // The effects see the count already paid.
    assert_eq!(after.state["fired_with"], 1);
}

#[test]
fn a_cost_that_cannot_be_paid_is_refused_in_the_players_words() {
    let watch = Watch::new(json!({"ann": {"shots": 0, "stamina": 0, "nerve": 0}})).running();
    let refusal = watch.refusal("fire_shot", ann());
    assert!(refusal.contains("Not enough Loaded shot left"), "{refusal}");
    let refusal = watch.refusal("steady", ann());
    assert!(refusal.contains("Not enough Nerve or Stamina left"), "{refusal}");
}

#[test]
fn a_refill_converts_stamina_when_no_shot_is_loaded() {
    let watch = Watch::new(json!({"ann": {"shots": 0, "stamina": 2}})).running();
    let after = watch.after("fire_shot", ann());
    assert_eq!(
        (after.entities["ann"]["shots"].clone(), after.entities["ann"]["stamina"].clone()),
        (json!(0), json!(1))
    );
}

#[test]
fn a_tool_refused_after_paying_spends_nothing_even_through_a_refill() {
    for sailor in [json!({"shots": 1, "stamina": 2}), json!({"shots": 0, "stamina": 2})] {
        let watch = Watch::new(json!({ "ann": sailor })).running();
        let refusal = watch.refusal("fire_shot", json!({"sailor": "ann", "lands": false}));
        assert!(refusal.contains("nowhere to land"), "{refusal}");
    }
}

#[test]
fn a_run_from_another_tools_effects_never_pays() {
    let watch = Watch::new(json!({"ann": {"shots": 1, "stamina": 0}})).running();
    let after = watch.after("volley", ann());
    assert_eq!(after.entities["ann"]["shots"], 1);
    // The shot was fired, and saw its count untouched.
    assert_eq!(after.state["fired_with"], 1);
}

#[test]
fn a_run_from_a_trigger_or_a_deferred_call_never_pays() {
    let watch = Watch::new(json!({"ann": {"shots": 1, "stamina": 0}})).running();
    let after = watch.after("salute", ann());
    assert_eq!(after.entities["ann"]["shots"], 1);
    // The shot was fired, and saw its count untouched.
    assert_eq!(after.state["fired_with"], 1);
}

#[test]
fn outside_running_turns_a_per_turn_count_is_free_and_nerve_is_still_spent() {
    let watch = Watch::new(json!({"ann": {"shots": 0, "stamina": 0, "nerve": 1}}));
    // The shot is fired with no shot loaded and no stamina to refill one: nothing is counted.
    let after = watch.after("fire_shot", ann());
    assert_eq!(
        (after.entities.clone(), after.combat.clone()),
        (watch.entities.clone(), watch.combat.clone())
    );
    assert_eq!(after.state["fired_with"], 0);
    let after = watch.after("steady", ann());
    assert_eq!(after.entities["ann"]["nerve"], 0);
}

#[test]
fn a_turn_start_refreshes_its_holder_and_starts_the_turns() {
    let watch = Watch::new(json!({
        "ann": {"shots": 0, "stamina": 0, "max_stamina": 4, "nerve": 0},
        "bo": {"shots": 0, "stamina": 0, "max_stamina": 4},
    }));
    let after = watch.after("begin_turn", ann());
    assert_eq!(after.entities["ann"], json!({"shots": 1, "stamina": 4, "max_stamina": 4, "nerve": 0}));
    assert_eq!(after.entities["bo"], watch.entities["bo"]);
    assert_eq!(after.combat["turns_running"], true);
    // The effects see the refreshed counts.
    assert_eq!(after.state["turn_of"], 4);
}

#[test]
fn a_turn_start_reached_through_another_tool_refreshes_too() {
    let watch = Watch::new(json!({"ann": {"shots": 0, "stamina": 0, "max_stamina": 3}}));
    let after = watch.after("begin_round", ann());
    assert_eq!(
        (after.entities["ann"]["shots"].clone(), after.entities["ann"]["stamina"].clone()),
        (json!(1), json!(3))
    );
}

#[test]
fn a_lone_sailors_every_turn_start_refreshes_again() {
    let watch = Watch::new(json!({"ann": {"stamina": 2, "max_stamina": 2}}));
    let first = watch.after("begin_turn", ann()).after("fire_shot", ann()).after("fire_shot", ann());
    assert_eq!(
        (first.entities["ann"]["shots"].clone(), first.entities["ann"]["stamina"].clone()),
        (json!(0), json!(1))
    );
    let second = first.after("begin_turn", ann());
    assert_eq!(
        (second.entities["ann"]["shots"].clone(), second.entities["ann"]["stamina"].clone()),
        (json!(1), json!(2))
    );
}

#[test]
fn an_absent_per_turn_count_reads_as_its_refresh() {
    let watch = Watch::new(json!({"ann": {"max_stamina": 2}})).running();
    let after = watch.after("fire_shot", ann());
    assert_eq!(after.entities["ann"], json!({"max_stamina": 2, "shots": 0}));
    // An absent count is left absent at a turn start: it already reads as its refresh.
    let started = Watch::new(json!({"ann": {"max_stamina": 2}})).after("begin_turn", ann());
    assert_eq!(started.entities["ann"], json!({"max_stamina": 2}));
}

#[test]
fn a_fight_end_refreshes_every_holder_and_stops_the_turns() {
    let watch = Watch::new(json!({
        "ann": {"shots": 0, "stamina": 1, "max_stamina": 3, "nerve": 0},
        "bo": {"shots": 1, "stamina": 2, "max_stamina": 2},
        "gull": {"wings": 2},
    }))
    .running();
    let after = watch.after("end_fight", json!({}));
    assert_eq!(after.entities["ann"], json!({"shots": 1, "stamina": 3, "max_stamina": 3, "nerve": 0}));
    assert_eq!(after.entities["bo"], watch.entities["bo"]);
    assert_eq!(after.entities["gull"], watch.entities["gull"]);
    assert_eq!(after.combat["turns_running"], false);
    // Turns not running: a fight end writes no flag it doesn't change.
    let quiet = Watch::new(json!({"bo": {"shots": 1, "stamina": 2, "max_stamina": 2}}));
    assert_eq!(quiet.after("end_fight", json!({})).combat, quiet.combat);
}
