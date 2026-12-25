//! Spending a tool's declared cost and refreshing per-turn resources (`sylvia_engine::exec::
//! spending`), run through the package mechanic on a small made-up runtime: sailors on a watch
//! who fire loaded shots, refilled from stamina, and spend nerve. Then the player's check of the
//! same tools, as the owner's availability check and options projection run it: the cost it
//! gives as data, and an option's check before the player picks every input.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use sylvia_app::package_mechanic::{
    materialize_package_mechanic, materialize_player_action_checker, MechanicFailure, PackageMechanic,
    PlayerActionChecker, PlayerDecision, Seen,
};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_engine::exec::spending::{Cost, Price};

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
      line: {type: integer}
      hands: {type: integer}
      windless: {type: boolean}
      crates: {type: array}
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
    refresh: {at: turn_start, to: 'if(actor_state.windless == true, 0, 1)'}
    refill: {from: stamina, spend: 1, gives: 1}
  nerve:
    label: Nerve
    kind: sailor
    field: nerve
  line:
    label: Line
    kind: sailor
    field: line
    refill:
      - {from: nerve, spend: 1, gives: 1}
      - {from: stamina, spend: 1, gives: 'if(actor_state.hands == null, 2, actor_state.hands + 1)'}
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
  aim_shot:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
      - {name: mark, type: string, resolve: entity}
    pre_conditions:
      - {condition: sailor.nerve >= 1, error: The sailor is too shaken to aim.}
      - {condition: mark.range <= 3, error: The mark is out of range.}
    spends:
      - {resource: shots, amount: 1, holder: sailor}
    effects:
      - set: {field: state.aimed, value: true}
  heave:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
      - {name: effort, type: integer}
    spends:
      - {resource: stamina, amount: 1, holder: sailor}
      - {resource: nerve, amount: effort, holder: sailor}
    effects:
      - set: {field: state.heaved, value: true}
  haul:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
    spends:
      - {resource: line, amount: 1, holder: sailor}
    effects:
      - set: {field: state.hauled, value: true}
  climb:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
      - {name: grip, type: string}
    spends:
      - {resource: stamina, amount: 2, holder: sailor, when: grip == 'both'}
      - one_of:
          - {resource: nerve, amount: 1, holder: sailor, when: grip == 'bare' and sailor.max_stamina < 9}
          - {resource: shots, amount: 1, holder: sailor, when: grip == 'hooked'}
    effects:
      - set: {field: state.climbed, value: true}
  stow:
    parameters:
      - {name: sailor, type: string, resolve: entity, kind: sailor}
      - {name: left, type: integer}
    works_out:
      - {name: _held, value: len(sailor.crates)}
      - {name: _stowed, value: _held - left}
    pre_conditions:
      - {condition: _stowed >= 0, error: 'The sailor holds {_held} crates.'}
    spends:
      - one_of:
          - {resource: nerve, amount: _stowed, holder: sailor}
          - {resource: shots, amount: 1, holder: sailor, when: _stowed > 0}
    effects:
      - set: {field: state.stowed, value: _stowed}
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
    if name == "aim_shot" {
        properties.insert("mark".into(), json!({"type": "string", "x-sylvia-gm-reference": "entity"}));
        required.push("mark");
    }
    if name == "climb" {
        properties.insert("grip".into(), json!({"type": "string"}));
        required.push("grip");
    }
    if name == "stow" {
        properties.insert("left".into(), json!({"type": "integer"}));
        required.push("left");
    }
    if name == "heave" {
        properties.insert("effort".into(), json!({"type": "integer"}));
        required.push("effort");
    }
    materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &declaration(name, properties, required),
        RUNTIME.as_bytes(),
    )
    .unwrap_or_else(|error| panic!("{name} materializes: {error:?}"))
}

fn declaration(name: &str, properties: JsonMap, required: Vec<&str>) -> ToolDeclaration {
    ToolDeclaration {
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
    }
}

/// A player's check of `name`, as the owner's availability check and options projection run it.
fn checker(name: &str) -> PlayerActionChecker {
    let properties = JsonMap::new();
    materialize_player_action_checker(
        NAMESPACE,
        &declaration(name, properties, Vec::new()),
        RUNTIME.as_bytes(),
    )
    .unwrap_or_else(|error| panic!("{name}'s check materializes: {error:?}"))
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

    fn roots(&self) -> JsonMap {
        let mut roots = JsonMap::new();
        roots.insert(format!("{NAMESPACE}.state"), self.state.clone());
        roots.insert(format!("{NAMESPACE}.entities"), self.entities.clone());
        roots.insert(format!("{NAMESPACE}.combat"), self.combat.clone());
        roots
    }

    /// The player's check of `name` with these inputs, the inputs in `open` still to pick.
    fn decide(&self, name: &str, parameters: Json, open: &[&str]) -> PlayerDecision {
        let open: BTreeSet<String> = open.iter().map(|input| (*input).to_owned()).collect();
        checker(name).decide(
            parameters.as_object().unwrap(),
            &Seen { state: self.roots(), participants: JsonMap::new() },
            &open,
        )
    }

    fn context(&self, parameters: Json) -> MechanicContext {
        MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: self.roots(),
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
    assert!(refusal.contains("No Loaded shot left"), "{refusal}");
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
fn a_listed_refill_converts_the_first_source_that_can_pay() {
    let left = |sailor: Json| {
        let ann_after =
            Watch::new(json!({ "ann": sailor })).running().after("haul", ann()).entities["ann"].clone();
        (ann_after["line"].clone(), ann_after["nerve"].clone(), ann_after["stamina"].clone())
    };
    assert_eq!(left(json!({"line": 0, "nerve": 1, "stamina": 1})), (json!(0), json!(0), json!(1)));
    assert_eq!(left(json!({"line": 0, "nerve": 0, "stamina": 1})), (json!(1), json!(0), json!(0)));
    // A count may choose: the branch for a sailor whose hands were never written isn't read here.
    assert_eq!(
        left(json!({"line": 0, "nerve": 0, "stamina": 1, "hands": 3})),
        (json!(3), json!(0), json!(0))
    );
    let empty = Watch::new(json!({"ann": {"line": 0, "nerve": 0, "stamina": 0}})).running();
    assert!(empty.refusal("haul", ann()).contains("No Line left"));
}

fn climb(grip: &str) -> Json {
    json!({"sailor": "ann", "grip": grip})
}

#[test]
fn a_payment_is_charged_only_when_its_condition_holds() {
    let sailor = json!({"stamina": 3, "max_stamina": 3, "nerve": 1, "shots": 1});
    let watch = Watch::new(json!({ "ann": sailor })).running();
    let left = |grip: &str| {
        let after = watch.after("climb", climb(grip)).entities["ann"].clone();
        (after["stamina"].clone(), after["nerve"].clone(), after["shots"].clone())
    };
    assert_eq!(left("both"), (json!(1), json!(1), json!(1)));
    assert_eq!(left("bare"), (json!(3), json!(0), json!(1)));
    assert_eq!(left("hooked"), (json!(3), json!(1), json!(0)));
    // No entry applies, inside one_of or out of it: the climb costs nothing.
    assert_eq!(left("ladder"), (json!(3), json!(1), json!(1)));
}

#[test]
fn an_amount_is_worked_out_from_the_inputs() {
    let watch = |nerve: i64| {
        Watch::new(json!({"ann": {"shots": 1, "nerve": nerve, "crates": ["rum", "salt", "rope"]}})).running()
    };
    let stow = |left: i64| json!({"sailor": "ann", "left": left});
    let held = |after: Watch| {
        (after.entities["ann"]["nerve"].as_i64().unwrap(), after.entities["ann"]["shots"].as_i64().unwrap())
    };
    assert_eq!(held(watch(3).after("stow", stow(1))), (1, 1));
    // One of three crates' worth isn't enough, so the other way pays for all of them.
    assert_eq!(held(watch(1).after("stow", stow(0))), (1, 0));
    // Nothing to stow costs nothing.
    assert_eq!(held(watch(0).after("stow", stow(3))), (0, 1));
    let PlayerDecision { cost, .. } = watch(3).decide("stow", stow(1), &[]);
    assert_eq!(sylvia_engine::exec::spending::cost_text(&cost), "2 Nerve or 1 Loaded shot");
    // Before the player picks how many stay, what is worked out from it is left to the pick.
    let open = watch(0).decide("stow", json!({"sailor": "ann"}), &["left"]);
    assert_eq!((open.reason, open.cost.len()), (None, 0));
    assert_eq!(watch(3).refusal("stow", stow(4)), "The sailor holds 3 crates.");
}

#[test]
fn an_alternative_that_applies_and_cannot_be_paid_is_unpaid_whatever_else_is_held() {
    let sailor = json!({"stamina": 3, "max_stamina": 3, "nerve": 0, "shots": 1});
    let watch = Watch::new(json!({ "ann": sailor })).running();
    assert!(watch.refusal("climb", climb("bare")).contains("No Nerve left"));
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
fn a_refresh_may_choose_its_count_by_the_holder() {
    for (windless, shots) in [(true, 0), (false, 1)] {
        let sailor = json!({"shots": 5, "stamina": 1, "max_stamina": 1, "windless": windless});
        let after = Watch::new(json!({ "ann": sailor })).after("begin_turn", ann());
        assert_eq!(after.entities["ann"]["shots"], shots);
    }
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

fn price(resource: &str, label: &str, amount: i64) -> Price {
    Price { resource: resource.into(), label: label.into(), amount, key: None }
}

#[test]
fn the_players_check_gives_the_cost_as_data() {
    let watch = Watch::new(json!({"ann": {"shots": 2, "stamina": 3, "nerve": 1}})).running();
    let decision = watch.decide("steady", ann(), &[]);
    assert_eq!(decision.reason, None);
    assert_eq!(
        decision.cost,
        vec![Cost { alternatives: vec![price("nerve", "Nerve", 1), price("stamina", "Stamina", 2)] }]
    );
    assert_eq!(sylvia_engine::exec::spending::cost_text(&decision.cost), "1 Nerve or 2 Stamina");
}

#[test]
fn a_cost_the_player_cannot_pay_is_refused_in_the_engines_own_words() {
    let watch = Watch::new(json!({"ann": {"shots": 0, "stamina": 0, "nerve": 0}})).running();
    let decision = watch.decide("steady", ann(), &[]);
    assert_eq!(decision.reason.as_deref(), Some("Not enough Nerve or Stamina left"));
    assert_eq!(decision.cost.len(), 1, "the refusing cost comes with it");
}

#[test]
fn an_options_check_leaves_what_reads_an_input_still_to_pick_to_the_check_on_the_pick() {
    let watch = Watch::new(json!({
        "ann": {"shots": 1, "stamina": 0, "nerve": 1},
        "far": {"range": 9},
        "near": {"range": 2},
    }))
    .running();
    // Before the mark is picked: not missing, and its range isn't read.
    let option = watch.decide("aim_shot", ann(), &["mark"]);
    assert_eq!((option.reason, option.cost.len()), (None, 1));
    // On the pick, the mark's precondition decides.
    let far = watch.decide("aim_shot", json!({"sailor": "ann", "mark": "far"}), &[]);
    assert!(far.reason.is_some_and(|reason| reason.contains("out of range")));
    let near = watch.decide("aim_shot", json!({"sailor": "ann", "mark": "near"}), &[]);
    assert_eq!(near.reason, None);
    // Without the mark and without it open, the check refuses as before.
    assert!(watch.decide("aim_shot", ann(), &[]).reason.is_some());
}

#[test]
fn an_options_check_still_refuses_on_what_it_can_read_now() {
    let shaken = Watch::new(json!({"ann": {"shots": 1, "nerve": 0}})).running();
    let option = shaken.decide("aim_shot", ann(), &["mark"]);
    assert!(option.reason.is_some_and(|reason| reason.contains("too shaken")));
    let unloaded = Watch::new(json!({"ann": {"shots": 0, "stamina": 0, "nerve": 1}})).running();
    let option = unloaded.decide("aim_shot", ann(), &["mark"]);
    assert_eq!(option.reason.as_deref(), Some("No Loaded shot left"));
}

#[test]
fn a_payment_whose_amount_is_still_to_pick_is_left_to_the_pick() {
    let watch = Watch::new(json!({"ann": {"stamina": 1, "nerve": 1}})).running();
    let option = watch.decide("heave", ann(), &["effort"]);
    assert_eq!(option.reason, None);
    assert_eq!(option.cost, vec![Cost { alternatives: vec![price("stamina", "Stamina", 1)] }]);
    let picked = watch.decide("heave", json!({"sailor": "ann", "effort": 2}), &[]);
    assert_eq!(picked.reason.as_deref(), Some("Not enough Nerve left"));
    // An amount that works out to none is no part of the cost.
    let idle = watch.decide("heave", json!({"sailor": "ann", "effort": 0}), &[]);
    assert_eq!((idle.reason, idle.cost), (None, option.cost));
}

#[test]
fn each_pick_of_an_option_shows_the_cost_that_applies_to_it() {
    let watch =
        Watch::new(json!({"ann": {"stamina": 0, "max_stamina": 3, "nerve": 1, "shots": 0}})).running();
    // Which cost applies turns on the grip, so nothing is stated or refused before the pick.
    let option = watch.decide("climb", ann(), &["grip"]);
    assert_eq!((option.reason, option.cost), (None, Vec::new()));
    let both = watch.decide("climb", climb("both"), &[]);
    assert_eq!(both.reason.as_deref(), Some("Not enough Stamina left"));
    assert_eq!(both.cost, vec![Cost { alternatives: vec![price("stamina", "Stamina", 2)] }]);
    let bare = watch.decide("climb", climb("bare"), &[]);
    assert_eq!(
        (bare.reason, bare.cost),
        (None, vec![Cost { alternatives: vec![price("nerve", "Nerve", 1)] }])
    );
    let ladder = watch.decide("climb", climb("ladder"), &[]);
    assert_eq!((ladder.reason, ladder.cost), (None, Vec::new()));
}
