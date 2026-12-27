//! Package mechanic execution: one admitted tool runs against an in-memory copy of the package's
//! state roots (`sylvia_engine::exec::MemoryStateBridge`) and returns a `MechanicOutcome`; it
//! never touches storage. [`materialize_player_action_checker`] and
//! [`materialize_player_action_previewer`] check and preview a player's direct action on copied
//! state, the previewer through the player-known scene boundary.

use crate::character_building::action::{self, NotTaken};
use crate::character_building::card::mistaken;
use crate::character_building::{Rules, Stage, Unavailable};
use crate::package_runtime::{parse_runtime, validate_runtime_declaration, PackageRuntimeFailure};
use crate::player_actions::{PlayerControls, SpatialOperation};
use crate::result_cards::{project_activity_label, project_result_card};
use crate::shipped_rules;
use serde_json::json;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use sylvia_base::yaml::Data;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{MechanicContext, MechanicOutcome, MechanicsChoiceRequest};
use sylvia_domain::error::DomainError;
use sylvia_domain::package_library::{canonical_json_bytes, ParticipantArtifactDeclaration, ToolDeclaration};
use sylvia_engine::dice::{Dice, RolledDie};
use sylvia_engine::exec::bridge::{json_safe, mutable_json, nested_get, Held};
use sylvia_engine::exec::context::{deep_copy, ChoiceControl, NestedMode, ProcedureExecutor};
use sylvia_engine::exec::moments::Features;
use sylvia_engine::exec::procedures::ExecProcedure;
use sylvia_engine::exec::spending::{BridgeCounts, Cost, Ledger, TurnCount};
use sylvia_engine::exec::tool::{holder_count, prepare_tool_context, reads_open, Prepared, ToolResult};
use sylvia_engine::exec::ExecutionContext;
use sylvia_engine::exec::{
    execute_tool, Combat, ExecError, ExecTool, FailedValue, MemoryStateBridge, StateBridge, ToolHost,
};
use sylvia_engine::expr::eval::{Limit, RanOut, RanOutAt};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
use sylvia_engine::ruleset::action_guarantees::ActionGuarantees;
use sylvia_engine::ruleset::character_building::ACTION_PARAMETERS;
use sylvia_engine::ruleset::character_features::Feature;
use sylvia_engine::ruleset::expression_names::{roots_read, step_names, tool_names};
use sylvia_engine::ruleset::runtime_tables::RuntimeTables;
use sylvia_store::narration::NarrationState;

/// The kind of a consequence that records one value a rule couldn't work out: `rule`, `value` as
/// the ruleset writes it, `reason` and `player_told`. It is private: the player's page and the Game
/// Master get [`PART_NOT_WORKED_OUT`] instead.
pub const VALUE_NOT_WORKED_OUT: &str = "value_not_worked_out";
/// The result field that says part of an action's rule couldn't be worked out. The player's page
/// shows a sentence of its own for it.
pub const PART_NOT_WORKED_OUT: &str = "part_not_worked_out";
/// The kind of the kept diagnostic for an action that looked for a way and ran out
/// ([`RunNotes::keep_ran_out`]).
pub const RAN_OUT_ON_THE_WAY: &str = "ran_out_on_the_way";
const NOT_WORKED_OUT_FOR_THE_GM: &str =
    "Part of this rule couldn't be worked out, so that part did nothing. The \
     action went ahead. Narrate only what the result shows.";

/// Why one mechanic execution produced no outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum MechanicFailure {
    /// The Ruleset refusing, which the owner passes on.
    Rejected(DomainError),
    /// A tool that declares `failed_values: refuse`, or one that saves the player's choices, met
    /// these values it couldn't work out, so the run writes nothing.
    NotWorkedOut(Vec<FailedValue>),
    /// Any other failure: its class, message and cause, which the owner records in its
    /// `ruleset_execution_defect` audit.
    Failed { class: &'static str, message: String, cause: Option<String> },
}

impl MechanicFailure {
    pub(crate) fn package_runtime(message: &str, cause: Option<String>) -> Self {
        Self::Failed { class: "PackageRuntimeError", message: message.into(), cause }
    }
}

impl From<ExecError> for MechanicFailure {
    /// A failure leaving the mechanic as it was raised, with no cause.
    fn from(error: ExecError) -> Self {
        Self::Failed { class: error.class_name(), message: error.message(), cause: None }
    }
}

/// The private record of one value a rule couldn't work out: a consequence of the action it left
/// empty, or a kept diagnostic when the action was refused for it. The player is told when it is
/// `felt`, and of every refusal.
pub(crate) fn not_worked_out(failed: FailedValue, refused: bool) -> JsonMap {
    object(json!({
        "kind": VALUE_NOT_WORKED_OUT,
        "rule": failed.rule,
        "value": failed.value,
        "reason": failed.reason,
        "player_told": refused || failed.felt,
        "refused": refused,
    }))
}

/// What a run leaves beside its outcome or its failure, the steps it resolves first included.
#[derive(Default)]
pub(crate) struct RunNotes {
    /// The dice it rolled.
    pub(crate) rolled: Vec<RolledDie>,
    /// Each time it looked for a way and ran out.
    ran_out: Vec<RanOut>,
    /// Why an answered question's run failed in the rules themselves.
    pub(crate) mistake: Option<MechanicFailure>,
}

impl RunNotes {
    /// Keeps a private record of each time the run of `tool_name` looked for a way and ran out: which
    /// limit, where, and what it had used. The player is only told to choose a nearer spot.
    pub(crate) fn keep_ran_out(&self, narration: &NarrationState, package_id: &str, tool_name: &str) {
        for ran_out in &self.ran_out {
            narration.record_mechanics_diagnostic(object(json!({
                "kind": RAN_OUT_ON_THE_WAY,
                "package_id": package_id,
                "tool_name": tool_name,
                "limit": match ran_out.limit {
                    Limit::Operations => "operations",
                    Limit::Price => "price_of_the_way",
                    Limit::MapRecords => "map_records",
                },
                "at": match ran_out.at {
                    RanOutAt::BeforeTheMove => "before_the_move",
                    RanOutAt::OnTheRoute => "on_the_way",
                    RanOutAt::AfterTheMove => "after_the_move",
                },
                "operations": ran_out.operations,
                "route_operations": ran_out.route_operations,
                "legs": ran_out.legs,
                "zones": ran_out.zones,
            })));
        }
    }
}

/// A Ruleset refusal, or a failure when its reason is not model-safe.
fn rejected(reason: &str, reasons: &[String]) -> MechanicFailure {
    match DomainError::ruleset_precondition_rejected(reason, reasons) {
        Ok(error) => MechanicFailure::Rejected(error),
        Err(error) => {
            MechanicFailure::Failed { class: "ValueError", message: error.message().into(), cause: None }
        }
    }
}

/// The tools, configuration, definitions and procedures a package mechanic executes with.
/// Execution never writes the configuration or definitions (values are copy-on-write), so one
/// host is shared by every mechanic of a runtime.
pub(crate) struct PackageHost {
    tools: HashMap<String, ExecTool>,
    ruleset_config: Value,
    definitions: Value,
    procedures: Vec<ExecProcedure>,
    ledger: Option<Ledger>,
    features: Option<Features>,
    /// The names each tool and each procedure has, so a value's text is a formula or plain text.
    tool_names: BTreeMap<String, Arc<BTreeSet<String>>>,
    procedure_names: BTreeMap<String, Arc<BTreeSet<String>>>,
}

impl PackageHost {
    fn new(runtime: &RuntimeTables) -> Self {
        let section = |key: &str| match runtime
            .ruleset
            .iter()
            .find(|(k, _)| matches!(k, Data::Str(text) if text == key))
        {
            Some((_, value @ Data::Dict(_))) => sylvia_engine::exec::tool::data_value(value),
            _ => Value::dict(Dict::new()),
        };
        Self {
            tools: runtime
                .tools
                .iter()
                .filter_map(|(name, tool)| match name {
                    Data::Str(name) => Some((name.clone(), ExecTool::from_def(name, tool))),
                    _ => None,
                })
                .collect(),
            ruleset_config: section("features"),
            definitions: section("definitions"),
            procedures: runtime
                .procedures
                .iter()
                .filter_map(|(name, procedure)| match name {
                    Data::Str(name) => Some(ExecProcedure::from_def(name, procedure)),
                    _ => None,
                })
                .collect(),
            ledger: Ledger::read(runtime),
            features: Features::read(runtime),
            tool_names: tool_names(&Data::Dict(runtime.ruleset.clone())),
            procedure_names: runtime
                .procedures
                .iter()
                .filter_map(|(name, procedure)| match name {
                    Data::Str(name) => Some((name.clone(), Arc::new(step_names(&procedure.steps)))),
                    _ => None,
                })
                .collect(),
        }
    }

    /// One host per parsed runtime, for the 16 most recently used runtimes. The host is
    /// immutable, so sharing it cannot change a result.
    pub(crate) fn shared(runtime: &Arc<RuntimeTables>) -> Arc<Self> {
        type Entries = Vec<(Arc<RuntimeTables>, Arc<PackageHost>)>;
        static HOSTS: OnceLock<Mutex<Entries>> = OnceLock::new();
        let hosts = HOSTS.get_or_init(|| Mutex::new(Vec::new()));
        let mut entries = hosts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = entries.iter().position(|(known, _)| Arc::ptr_eq(known, runtime)) {
            let entry = entries.remove(index);
            let host = entry.1.clone();
            entries.push(entry);
            return host;
        }
        let host = Arc::new(Self::new(runtime));
        entries.push((runtime.clone(), host.clone()));
        while entries.len() > 16 {
            entries.remove(0);
        }
        host
    }
}

impl ToolHost for PackageHost {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.ruleset_config
    }
    fn definitions(&self) -> &Value {
        &self.definitions
    }
    fn procedures(&self) -> &[ExecProcedure] {
        &self.procedures
    }
    fn ledger(&self) -> Option<&Ledger> {
        self.ledger.as_ref()
    }
    fn features(&self) -> Option<&Features> {
        self.features.as_ref()
    }
    fn tool_names(&self, tool: &str) -> Option<Arc<BTreeSet<String>>> {
        self.tool_names.get(tool).cloned()
    }
    fn procedure_names(&self, procedure: &str) -> Option<Arc<BTreeSet<String>>> {
        self.procedure_names.get(procedure).cloned()
    }
    /// Nested calls: a declared tool's state-bound parameters are bound, keeping the arguments the
    /// Ruleset passed explicitly.
    fn nested_parameters(
        &self,
        tool: &str,
        params: Dict,
        bridge: Option<&dyn StateBridge>,
    ) -> Result<Dict, ExecError> {
        match (self.tools.get(tool), bridge) {
            (Some(tool), Some(bridge)) => runtime_parameters(tool, &params, bridge, true),
            _ => Ok(params),
        }
    }
}

/// One Ruleset-owned parameter read from package state.
fn bound_runtime_parameter(bridge: &dyn StateBridge, path: &str) -> Result<Value, ExecError> {
    let (root, child_path) = path.split_once('.').unwrap_or((path, ""));
    if child_path.is_empty() {
        return Err(ExecError::package_runtime("Runtime state-bound parameter path is invalid"));
    }
    let value = match root {
        "combat" => nested_get(&Value::dict(bridge.combat().clone()), child_path),
        "state" => bridge.read_field("state", child_path)?,
        // Rejected by runtime validation before materialization.
        _ => return Err(ExecError::package_runtime("Runtime state-bound parameter root is unsupported")),
    };
    if value == Value::None {
        return Err(ExecError::package_runtime(format!(
            "Runtime state-bound parameter '{path}' is unavailable"
        )));
    }
    Ok(deep_copy(&value))
}

/// Bind public inputs to authority, and fill declared defaults; internal Ruleset calls keep their
/// explicit arguments.
pub(crate) fn runtime_parameters(
    tool: &ExecTool,
    parameters: &Dict,
    bridge: &dyn StateBridge,
    preserve_explicit: bool,
) -> Result<Dict, ExecError> {
    let Value::Dict(bound) = mutable_json(&Value::dict(parameters.clone())) else { unreachable!("a dict") };
    let mut bound = (*bound).clone();
    for parameter in &tool.parameters {
        let name = parameter.name.to_str();
        if parameter.from_state != Value::None && !(preserve_explicit && bound.contains_key(&name)) {
            let path = match &parameter.from_state {
                Value::Str(path) => path.to_string(),
                other => other.to_str(),
            };
            bound.insert(name, bound_runtime_parameter(bridge, &path)?);
        } else if !bound.contains_key(&name) && parameter.default != Value::None {
            bound.insert(name, deep_copy(&parameter.default));
        }
    }
    Ok(bound)
}

/// Whether `text` may be repeated to the model: a match of `[A-Za-z0-9][A-Za-z0-9_.:-]{0,63}`,
/// whole.
fn model_safe(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && text.chars().count() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

/// Bounded model-safe text saying a chosen ID has no saved game state, naming the model's own
/// inputs that chose it (`inputs`).
fn unknown_reference_reason(references: &[String], inputs: &[String]) -> String {
    let named: Vec<&str> = references.iter().map(String::as_str).filter(|r| model_safe(r)).take(3).collect();
    let opening = if !named.is_empty() && named.len() == references.len() {
        let subject = named.iter().map(|r| format!("'{r}'")).collect::<Vec<_>>().join(", ");
        format!("This campaign has no saved game statistics for {subject}.")
    } else {
        "This campaign has no saved game statistics for a chosen target.".to_owned()
    };
    let mut reason = format!(
        "{opening} This action only works on creatures and objects in the campaign's game state. Choose one that is listed there, add the missing one first if a tool for that is offered, or narrate the outcome without this action."
    );
    let fields: Vec<String> = inputs.iter().map(|input| format!("input '{input}'")).collect();
    match fields.as_slice() {
        [] => {}
        [one] => reason.push_str(&format!(" Check {one}.")),
        [rest @ .., last] => reason.push_str(&format!(" Check {} and {last}.", rest.join(", "))),
    }
    reason
}

/// The tool's own parameters, in order, whose argument from the model (`argument` gives it by
/// name) is one of `references` or is a list holding one: at most three, each model-safe. An input
/// the model does not choose (`model_inputs` leaves out derived and hidden ones) is never named.
fn unknown_reference_inputs<'a>(
    tool: &ExecTool,
    model_inputs: &[String],
    argument: impl Fn(&str) -> Option<&'a Json>,
    references: &[String],
) -> Vec<String> {
    let unknown = |value: &Json| value.as_str().is_some_and(|id| references.iter().any(|r| r == id));
    let mut inputs: Vec<String> = Vec::new();
    for parameter in &tool.parameters {
        let name = parameter.name.to_str();
        if inputs.len() == 3 || inputs.contains(&name) || !model_safe(&name) || !model_inputs.contains(&name)
        {
            continue;
        }
        let chose = match argument(&name) {
            Some(Json::Array(items)) => items.iter().any(unknown),
            Some(value) => unknown(value),
            None => false,
        };
        if chose {
            inputs.push(name);
        }
    }
    inputs
}

/// The inputs `declaration` has the model choose: its schema's properties that are neither
/// derived nor hidden from the model.
fn model_chosen_inputs(declaration: &ToolDeclaration) -> Vec<String> {
    let Some(properties) = declaration.input_schema.get("properties").and_then(Json::as_object) else {
        return Vec::new();
    };
    properties
        .iter()
        .filter(|(_, schema)| {
            schema.get("x-sylvia-gm-derived").is_none_or(Json::is_null)
                && schema.get("x-sylvia-gm-model-hidden") != Some(&Json::Bool(true))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

fn dict_of(map: &JsonMap) -> Dict {
    match Value::from_json(&Json::Object(map.clone())) {
        Value::Dict(map) => (*map).clone(),
        _ => unreachable!("an object"),
    }
}

fn object(value: Json) -> JsonMap {
    match value {
        Json::Object(map) => map,
        _ => unreachable!("a dict is an object"),
    }
}

struct Inner {
    package_id: String,
    package_version: String,
    package_sha256: String,
    tool_name: String,
    /// The declaration's inputs the model chooses (`model_chosen_inputs`).
    model_inputs: Vec<String>,
    runtime: Arc<RuntimeTables>,
    host: OnceLock<Arc<PackageHost>>,
    /// The runtime's `action_guarantees`, read on first use.
    guarantees: OnceLock<Option<Arc<ActionGuarantees>>>,
    /// The character rules, when this tool is the one that takes a level by them.
    character_rules: Option<(Arc<Rules>, Stage)>,
}

/// One exact package declaration compiled into a data-only closure. Cloning shares it; two
/// mechanics are equal when they are the same materialization.
#[derive(Clone)]
pub struct PackageMechanic(Arc<Inner>);

impl std::fmt::Debug for PackageMechanic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PackageMechanic")
            .field("package_id", &self.0.package_id)
            .field("package_version", &self.0.package_version)
            .field("tool_name", &self.0.tool_name)
            .finish()
    }
}

impl PartialEq for PackageMechanic {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `participants` are the package's character declarations: a level is held to the schema and the
/// state kind of the one it builds.
pub fn materialize_package_mechanic(
    package_id: &str,
    package_version: &str,
    package_sha256: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl crate::package_runtime::RuntimeBytes + ?Sized),
    participants: &[ParticipantArtifactDeclaration],
) -> Result<PackageMechanic, PackageRuntimeFailure> {
    if package_id == "wotc.srd.5.2.1" {
        return Err(crate::package_runtime::rejection(
            "Full is archived; migrate this executable binding to SRD Lite before launch.",
        ));
    }
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    validate_runtime_declaration(&runtime, declaration)?;
    let character_rules = match carries_out(&runtime, &declaration.name) {
        Some(stage) => match Rules::of_package(package_id, runtime_bytes, participants) {
            Ok(rules) => Some((Arc::new(rules), stage)),
            Err(Unavailable::NoCharacterBuilding) => None,
            Err(Unavailable::Invalid(errors)) => {
                return Err(crate::package_runtime::rejection(&errors.join("; ")))
            }
        },
        None => None,
    };
    Ok(PackageMechanic(Arc::new(Inner {
        package_id: package_id.to_owned(),
        package_version: package_version.to_owned(),
        package_sha256: package_sha256.to_owned(),
        tool_name: declaration.name.clone(),
        model_inputs: model_chosen_inputs(declaration),
        runtime,
        host: OnceLock::new(),
        guarantees: OnceLock::new(),
        character_rules,
    })))
}

/// The flow of the runtime's `character_building` that names `tool` as its `action`.
fn carries_out(runtime: &RuntimeTables, tool: &str) -> Option<Stage> {
    use sylvia_engine::ruleset::character_building::{flow_actions, SECTION};
    let actions = flow_actions(runtime.section(SECTION)?);
    let (flow, _) = actions.iter().find(|(_, action)| action == tool)?;
    [Stage::Advancement, Stage::BetweenLevels].into_iter().find(|stage| stage.name() == *flow)
}

/// A runtime's `action_guarantees`, if it declares any. Package admission validated the section,
/// so a section that doesn't parse is treated as absent.
pub(crate) fn runtime_guarantees(runtime: &RuntimeTables) -> Option<ActionGuarantees> {
    let section = runtime.section("action_guarantees").filter(|section| !matches!(section, Data::None))?;
    ActionGuarantees::parse(section, runtime.authored_tools()).ok()
}

impl PackageMechanic {
    /// Run the tool once against `context`, with the host's action guarantees when its runtime
    /// declares them (`crate::action_guarantees`).
    pub fn execute(&self, context: &MechanicContext) -> Result<MechanicOutcome, MechanicFailure> {
        self.execute_noting(context, &mut RunNotes::default())
    }

    /// [`Self::execute`], adding to `notes`.
    pub(crate) fn execute_noting(
        &self,
        context: &MechanicContext,
        notes: &mut RunNotes,
    ) -> Result<MechanicOutcome, MechanicFailure> {
        crate::action_guarantees::execute(self, context, notes)
    }

    /// The dice an action had rolled when it stopped to ask `context`'s question, which is still
    /// open: `context` holds the answers given before it. The action runs again and changes
    /// nothing; `None` when it now comes to another question.
    pub(crate) fn dice_before(
        &self,
        context: &MechanicContext,
        question: &MechanicsChoiceRequest,
    ) -> Option<Vec<RolledDie>> {
        let mut notes = RunNotes::default();
        let outcome = self.execute_noting(context, &mut notes).ok()?;
        (outcome.choice.as_ref() == Some(question)).then_some(notes.rolled)
    }

    pub(crate) fn tool_name(&self) -> &str {
        &self.0.tool_name
    }

    pub(crate) fn namespace(&self) -> &str {
        &self.0.package_id
    }

    /// The package's character rules, when this tool is the action that takes a level by them.
    pub(crate) fn level_rules(&self) -> Option<&Rules> {
        self.rules_of(Stage::Advancement)
    }

    /// The package's character rules, when this tool is the action that carries out `stage`.
    pub(crate) fn rules_of(&self, stage: Stage) -> Option<&Rules> {
        self.0.character_rules.as_ref().filter(|(_, own)| *own == stage).map(|(rules, _)| &**rules)
    }

    /// What the player reads when this tool, which carries out their choices, can't because of a mistake in
    /// the rules; `None` for every other tool.
    pub(crate) fn mistaken(&self) -> Option<&'static str> {
        self.0.character_rules.as_ref().map(|(_, stage)| mistaken(*stage))
    }

    /// Whether only the player's card runs this tool: the action of the choices asked outside a level.
    /// The campaign's catalog leaves it out, so the Game Master is not offered it and can't call it.
    pub(crate) fn runs_from_a_card_only(&self) -> bool {
        self.rules_of(Stage::BetweenLevels).is_some()
    }

    /// Whether the runtime declares this tool as an end of the turn.
    pub(crate) fn ends_turn(&self) -> bool {
        self.guarantees().is_some_and(|declared| declared.boundaries.turn_end.contains(&self.0.tool_name))
    }

    /// The runtime's `action_guarantees`, if it declares any. Package admission validated the
    /// section, so a section that doesn't parse is treated as absent.
    pub(crate) fn guarantees(&self) -> Option<Arc<ActionGuarantees>> {
        let inner = &*self.0;
        inner.guarantees.get_or_init(|| runtime_guarantees(&inner.runtime).map(Arc::new)).clone()
    }

    /// Run one tool of this runtime once against `context`. `name` is the declared tool for an
    /// ordinary call; the host's guarantees run others (a completion's dry run, a boundary's
    /// resolution), each with `salt` added to the seed's basis so its dice are its own. A
    /// run that isn't [`Rolls::Campaign`] (a dry run, a measurement, a preview) is thrown away. A
    /// boundary's resolution draws from the campaign's saved revision and the step instead of the call
    /// and the reply it runs in: a refused end saves nothing, so ending the turn again gives the
    /// unfinished action the same roll, and any later turn or fight begins from a later revision and
    /// rolls anew.
    pub(crate) fn run(
        &self,
        name: &str,
        context: &MechanicContext,
        salt: Option<&str>,
        rolls: Rolls,
    ) -> Result<MechanicOutcome, MechanicFailure> {
        self.run_noting(name, context, salt, rolls, &mut RunNotes::default())
    }

    /// [`Self::run`], adding to `notes`.
    pub(crate) fn run_noting(
        &self,
        name: &str,
        context: &MechanicContext,
        salt: Option<&str>,
        rolls: Rolls,
        notes: &mut RunNotes,
    ) -> Result<MechanicOutcome, MechanicFailure> {
        let inner = &*self.0;
        let host = inner.host.get_or_init(|| PackageHost::shared(&inner.runtime)).clone();
        let tool = host.tool(name).ok_or_else(|| {
            MechanicFailure::package_runtime("Package tool is not in its runtime", Some(name.into()))
        })?;
        let state = dict_of(&context.state);
        let participants = dict_of(&context.participants);
        let mut bridge = MemoryStateBridge::new(&inner.package_id, &state, Some(&participants))?;
        let parameters = runtime_parameters(tool, &dict_of(&context.parameters), &bridge, false)?;
        let control = context.choice_resolution.as_ref().map(|resolution| ChoiceControl {
            choice_id: resolution.choice_id.clone(),
            option_id: resolution.option_id.clone(),
            expected_request: resolution.expected_request.clone(),
            consumed: Cell::new(false),
            prior_answers: resolution
                .prior_answers
                .iter()
                .map(|answer| (answer.request.clone(), answer.option_id.clone()))
                .collect(),
            replayed_answers: Cell::new(0),
        });
        let parameters_json = json_safe(&Value::dict(parameters.clone()))?;
        let mut basis = JsonMap::new();
        if salt.is_none() || !matches!(rolls, Rolls::Campaign) {
            basis.insert("turn_id".into(), Json::String(context.turn_id.clone()));
            basis.insert("action_id".into(), Json::String(context.action_id.clone()));
        } else {
            basis.insert("campaign_revision".into(), context.campaign_revision.into());
        }
        for (key, item) in [
            ("campaign_id", &context.campaign_id),
            ("package_id", &inner.package_id),
            ("package_version", &inner.package_version),
            ("package_sha256", &inner.package_sha256),
        ] {
            basis.insert(key.into(), Json::String(item.clone()));
        }
        basis.insert("tool_name".into(), Json::String(name.to_owned()));
        if let Some(salt) = salt {
            basis.insert("guarantee_run".into(), Json::String(salt.to_owned()));
        }
        basis.insert("parameters".into(), parameters_json.clone());
        let digest = sylvia_base::hash::sha256(canonical_json_bytes(&Json::Object(basis)));
        let seed = u64::from_be_bytes(digest[..8].try_into().expect("eight bytes"));
        // The picks are checked before the action runs, and the character is finished after.
        let level = match inner.character_rules.as_ref().filter(|_| name == inner.tool_name) {
            None => None,
            Some((rules, stage)) => {
                let given = object(parameters_json.clone());
                match rules.begin_level(*stage, &given, &context.state, &context.participants) {
                    Ok(level) => Some(level),
                    Err(NotTaken::Refused(lines)) => {
                        let first = lines.first().map_or("", String::as_str);
                        return Err(rejected(first, &lines));
                    }
                    Err(NotTaken::Defect(defect)) => {
                        return Err(MechanicFailure::package_runtime(
                            "Package mechanic execution failed",
                            Some(defect),
                        ))
                    }
                }
            }
        };
        let parameters = match &level {
            Some(level) => level.inputs(&parameters, !context.by_player),
            None => parameters,
        };
        let mut dice = Dice::new();
        let shipped =
            shipped_rules::is_shipped(&inner.package_id, &inner.package_version, &inner.package_sha256);
        let stands_as = if shipped { shipped_rules::stand_as().clone() } else { Default::default() };
        let budget = ExecutionBudget { stands_as, ..ExecutionBudget::default() };
        let mut execute = |dice: &mut Dice| {
            dice.seeded_rolls(Some(i128::from(seed)), |dice| {
                execute_tool(
                    name,
                    &parameters,
                    &*host,
                    Some(&mut bridge),
                    Combat::Bridge,
                    Some(&budget),
                    dice,
                    control.as_ref(),
                    Some(ProcedureExecutor { depth: 0, combat: Combat::Bridge }),
                    NestedMode::Package,
                )
            })
        };
        // A source of the run's own takes precedence over an installed one.
        let executed = match rolls {
            Rolls::Campaign => execute(&mut dice),
            Rolls::Isolated => {
                dice.use_roll_source(
                    Box::new(sylvia_engine::dice_stream::DiceStream::from_u64(seed)),
                    execute,
                )
                .0
            }
            Rolls::Lowest => dice.use_roll_source(Box::new(Edge { highest: false }), execute).0,
            Rolls::Highest => dice.use_roll_source(Box::new(Edge { highest: true }), execute).0,
        };
        notes.rolled.extend_from_slice(dice.rolled());
        notes.ran_out.extend(budget.ran_out_on.take());
        let result = match executed {
            Ok(result) => result,
            Err(ExecError::Suspended(request)) => {
                if control.as_ref().is_some_and(|control| !control.consumed.get()) {
                    return Err(MechanicFailure::package_runtime(
                        "Package did not consume the authorized choice",
                        Some("Package mechanic is awaiting an authorized choice".into()),
                    ));
                }
                let mut result = JsonMap::new();
                result.insert("status".into(), Json::from("awaiting_choice"));
                result.insert("tool".into(), Json::from(name));
                return Ok(MechanicOutcome { result, choice: Some(*request), ..MechanicOutcome::default() });
            }
            Err(error) => return Err(error.into()),
        };
        if !result.success {
            if budget.refused_failed_value.get() {
                return Err(MechanicFailure::NotWorkedOut(budget.failed_values.into_inner()));
            }
            let kind = result.failure_kind.as_deref();
            if matches!(kind, Some("precondition" | "parameter_validation"))
                && !result.unknown_references.is_empty()
            {
                // The model chose a target the campaign holds no game state for, itself or on the
                // map a rule read: a refusal it can act on, not a Ruleset defect.
                let inputs = unknown_reference_inputs(
                    tool,
                    &inner.model_inputs,
                    |name| context.parameters.get(name),
                    &result.unknown_references,
                );
                return Err(rejected(&unknown_reference_reason(&result.unknown_references, &inputs), &[]));
            }
            if kind == Some("precondition") {
                if let Some(error) = &result.error {
                    return Err(rejected(error, &result.failure_reasons));
                }
            }
            let cause = result.error.clone().filter(|e| !e.is_empty());
            return Err(MechanicFailure::package_runtime(
                "Package mechanic execution failed",
                Some(cause.unwrap_or_else(|| "Unknown Ruleset execution failure".into())),
            ));
        }
        if control.as_ref().is_some_and(|control| !control.consumed.get()) {
            return Err(MechanicFailure::package_runtime(
                "Package mechanic did not consume the authorized choice",
                None,
            ));
        }
        if result.private_random_sampled && result.public_context.is_none() {
            return Err(MechanicFailure::package_runtime(
                "Hidden random results require explicit publication",
                None,
            ));
        }
        let isolated = inner.runtime.ruleset.iter().any(|(key, value)| {
            matches!(key, Data::Str(key) if key == "model_decision_boundary")
                && matches!(value, Data::Dict(_))
                && value
                    .get_str("isolated_participant")
                    .is_some_and(sylvia_engine::ruleset::data_ops::declared)
        });
        if isolated && result.public_context.is_none() {
            return Err(MechanicFailure::package_runtime(
                "Isolated participant actions require explicit publication",
                None,
            ));
        }
        let published = match &result.public_context {
            None => result.context.clone(),
            Some(Value::Dict(published)) => (**published).clone(),
            Some(other) => {
                return Err(MechanicFailure::Failed {
                    class: "AttributeError",
                    message: format!("'{}' object has no attribute 'items'", other.type_name()),
                    cause: None,
                })
            }
        };
        let mut published = published;
        let mut disagreements = Vec::new();
        if let Some(level) = &level {
            // The player has read what their choices give, so they get all of it or keep what they had.
            let failed = budget.failed_values.borrow();
            if failed.iter().any(|failed| failed.felt) {
                return Err(MechanicFailure::NotWorkedOut(failed.clone()));
            }
            drop(failed);
            let defect =
                |defect| MechanicFailure::package_runtime("Package mechanic execution failed", Some(defect));
            disagreements = level.finish(&mut bridge).map_err(defect)?;
            let answered = context.choice_resolution.is_some();
            if let Some(choice) = level.unsaved(&mut bridge, answered).map_err(defect)? {
                return Err(MechanicFailure::NotWorkedOut(vec![FailedValue {
                    rule: name.to_owned(),
                    value: format!("picks.{choice}"),
                    reason: "The action didn't save this pick: the character is still asked for it".into(),
                    felt: true,
                }]));
            }
            // The result shows the finished character.
            let [character, character_state, _] = ACTION_PARAMETERS;
            if let Some(Value::Str(id)) = parameters.get(character) {
                if published.contains_key(character) {
                    published.insert(character.into(), bridge.get_participant(id)?);
                }
                if published.contains_key(character_state) {
                    published.insert(character_state.into(), bridge.get_entity(id)?);
                }
            }
        }
        // Spatial results, and what was copied from them, stay private.
        let private = bridge.spatial().private_variables();
        let visible_context: Dict = published.into_iter().filter(|(key, _)| !private.contains(key)).collect();
        let visible_context = Value::dict(visible_context);
        let evidence: Vec<JsonMap> = bridge.spatial().evidence().to_vec();
        let mut payload = Dict::new();
        payload.insert("status".into(), Value::str("committed"));
        payload.insert("tool".into(), Value::str(result.tool_name.as_str()));
        payload.insert("context".into(), visible_context);
        payload.insert("narrative_hooks".into(), Value::dict(result.narrative_hooks.clone()));
        payload.insert("narrative_directives".into(), Value::list(result.narrative_directives.clone()));
        payload.insert("logs".into(), result.logs.clone());
        let mut safe_result = object(json_safe(&Value::dict(payload))?);
        if !evidence.is_empty() {
            safe_result.insert(
                "spatial_evidence".into(),
                Json::Array(evidence.iter().cloned().map(Json::Object).collect()),
            );
        }
        if let Some(presentation) = bridge.spatial().shot_presentation() {
            safe_result.insert("shot_effects".into(), Json::Object(presentation));
        }
        if let Some(presentation) = bridge.spatial().effect_presentation(&safe_result["context"]) {
            safe_result.insert("effects".into(), serde_json::to_value(presentation).expect("plain data"));
        }
        let metadata = match crate::package_runtime::tool_metadata_of(&inner.runtime, name) {
            Ok(metadata) => metadata,
            Err(PackageRuntimeFailure::Uncaught { class, message }) => {
                return Err(MechanicFailure::Failed { class, message, cause: None })
            }
            Err(PackageRuntimeFailure::Rejected(error)) => {
                return Err(MechanicFailure::package_runtime(&error.message, None))
            }
        };
        let parameters_json = object(parameters_json);
        let public_context = match &safe_result["context"] {
            Json::Object(map) => map.clone(),
            _ => unreachable!("the context is a dict"),
        };
        let mut card = project_result_card(metadata.get("result_card"), &parameters_json, &public_context);
        let activity_label =
            project_activity_label(metadata.get("activity_label"), &parameters_json, &public_context);
        if let Some(label) = activity_label {
            safe_result.insert("activity_label".into(), Json::String(label));
            let full = |card: &JsonMap| {
                ["summary", "details", "actions", "equation", "equations", "subtitle"].iter().any(|key| {
                    match card.get(*key) {
                        Some(Json::Array(items)) => !items.is_empty(),
                        Some(Json::Object(map)) => !map.is_empty(),
                        Some(Json::String(text)) => !text.is_empty(),
                        _ => false,
                    }
                })
            };
            if card.as_ref().is_some_and(|card| !full(card)) {
                // A quiet lifecycle transition is already represented by its activity label.
                card = None;
            }
        }
        if metadata.contains_key("result_card") {
            safe_result.insert("result_card".into(), card.map_or(Json::Null, Json::Object));
        }
        let mut consequences = Vec::new();
        // One entry per log.
        let logs: Vec<Value> = match &result.logs {
            Value::List(items) | Value::Tuple(items) => (**items).clone(),
            Value::Dict(map) => map.keys().map(|key| Value::str(key.as_str())).collect(),
            Value::Str(text) => text.chars().map(|c| Value::str(c.to_string())).collect(),
            other => {
                return Err(MechanicFailure::Failed {
                    class: "TypeError",
                    message: format!("'{}' object is not iterable", other.type_name()),
                    cause: None,
                })
            }
        };
        for log in &logs {
            let Value::Dict(log) = log else {
                return Err(MechanicFailure::Failed {
                    class: "TypeError",
                    message: format!("'{}' object is not a mapping", log.type_name()),
                    cause: None,
                });
            };
            let mut consequence = Dict::new();
            consequence.insert("kind".into(), Value::str("runtime_log"));
            for (key, item) in log.iter() {
                consequence.insert(key.clone(), item.clone());
            }
            consequences.push(object(json_safe(&Value::dict(consequence))?));
        }
        let mut failed = budget.failed_values.into_inner();
        if shipped {
            for failed in &mut failed {
                failed.felt &= !shipped_rules::is_listed(&failed.rule, &failed.value);
            }
        }
        if failed.iter().any(|failed| failed.felt) {
            safe_result.insert(PART_NOT_WORKED_OUT.into(), Json::from(NOT_WORKED_OUT_FOR_THE_GM));
        }
        consequences.extend(failed.into_iter().map(|failed| not_worked_out(failed, false)));
        for item in evidence {
            let mut consequence = JsonMap::new();
            consequence.insert("kind".into(), Json::from("spatial_query"));
            consequence.insert("evidence".into(), Json::Object(item));
            consequences.push(consequence);
        }
        let character = parameters_json.get(ACTION_PARAMETERS[0]).cloned().unwrap_or(Json::Null);
        consequences.extend(disagreements.iter().map(|found| action::consequence(&character, found)));
        Ok(MechanicOutcome {
            result: safe_result,
            mutations: bridge.mutations()?,
            participant_mutations: bridge.participant_mutations()?,
            consequences,
            choice: None,
        })
    }
}

/// Where a run's rolls come from ([`PackageMechanic::run`]). All but the first leave the campaign's
/// dice, and a scripted or recorded source installed for the process, where they were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rolls {
    /// The action's own dice.
    Campaign,
    /// The run's own seeded stream.
    Isolated,
    /// Every die at its lowest face.
    Lowest,
    /// Every die at its highest face.
    Highest,
}

/// Every roll at one end of its range.
struct Edge {
    highest: bool,
}

impl sylvia_engine::dice::RollSource for Edge {
    fn randint(&mut self, a: i128, b: i128) -> sylvia_engine::error::EngineResult<i128> {
        Ok(if self.highest { b } else { a })
    }
}

/// How a check or preview stopped: a Ruleset refusal, returned as its reason, or any other
/// failure, which gives the generic reason (a check) or no preview.
enum ControlError {
    Rejected(String),
    Other,
}

impl From<ExecError> for ControlError {
    fn from(_: ExecError) -> Self {
        Self::Other
    }
}

type Control<T> = Result<T, ControlError>;

/// Entity, participant and combat reads pass through the player-known scene boundary. The combat
/// state is projected once, and every top-level call gets its own copy, so no write reaches it.
struct PlayerViewBridge {
    inner: MemoryStateBridge,
    combat: Dict,
}

/// The player-known view of an execution value.
fn player_known(value: &Value) -> Result<Value, ExecError> {
    Ok(match value {
        Value::Dict(map) => {
            let format_is_one = match map.get("format") {
                Some(Value::Int(1) | Value::Bool(true)) => true,
                Some(Value::Float(number)) => *number == 1.0,
                _ => false,
            };
            if format_is_one
                && ["map", "entities", "geometry", "zones", "terrain"]
                    .iter()
                    .all(|key| map.contains_key(*key))
            {
                let scene = crate::tactical_grid::player_known_spatial_scene(&json_safe(value)?, true)
                    .map_err(|error| {
                        let class = match &error {
                            sylvia_engine::spatial::SpatialError::Validation(_) => "SpatialValidationError",
                            sylvia_engine::spatial::SpatialError::Uncaught { error_type, .. } => error_type,
                        };
                        ExecError::Python { class, message: error.to_string() }
                    })?;
                Value::from_json(&Json::Object(scene))
            } else {
                let mut projected = Dict::new();
                for (key, child) in map.iter() {
                    projected.insert(key.clone(), player_known(child)?);
                }
                Value::dict(projected)
            }
        }
        Value::List(items) | Value::Tuple(items) => {
            Value::list(items.iter().map(player_known).collect::<Result<_, _>>()?)
        }
        other => other.clone(),
    })
}

impl PlayerViewBridge {
    fn new(inner: MemoryStateBridge) -> Result<Self, ExecError> {
        let Value::Dict(combat) = player_known(&Value::dict(inner.combat().clone()))? else {
            unreachable!("a dict projects to a dict")
        };
        Ok(Self { inner, combat: (*combat).clone() })
    }
}

impl StateBridge for PlayerViewBridge {
    fn entity_exists(&self, entity_id: &str) -> bool {
        self.inner.entity_exists(entity_id)
    }
    fn entity_ids(&self) -> Vec<String> {
        self.inner.entity_ids()
    }
    fn get_entity(&self, entity_id: &str) -> Result<Value, ExecError> {
        player_known(&self.inner.get_entity(entity_id)?)
    }
    fn participant_exists(&self, participant_id: &str) -> bool {
        self.inner.participant_exists(participant_id)
    }
    fn get_participant(&self, participant_id: &str) -> Result<Value, ExecError> {
        player_known(&self.inner.get_participant(participant_id)?)
    }
    fn get_position(&self, entity_id: &str) -> Option<Value> {
        self.inner.get_position(entity_id)
    }
    fn read_field(&self, entity_id: &str, field_path: &str) -> Result<Value, ExecError> {
        Ok(deep_copy(&nested_get(&self.get_entity(entity_id)?, field_path)))
    }
    fn write_field(&mut self, entity_id: &str, field_path: &str, value: Value) -> Result<(), ExecError> {
        self.inner.write_field(entity_id, field_path, value)
    }
    /// `modify_field` reads through the player view.
    fn modify_field(&mut self, entity_id: &str, field_path: &str, delta: i64) -> Result<i64, ExecError> {
        let current = match self.read_field(entity_id, field_path)? {
            Value::None => Value::Int(0),
            other => other,
        };
        let replacement = match current {
            Value::Int(current) => match current.checked_add(delta) {
                Some(sum) => Value::Int(sum),
                None => return Err(ExecError::value_error(sylvia_base::text::INT_RANGE_MESSAGE)),
            },
            Value::Float(current) => Value::Float(current + delta as f64),
            _ => return Err(ExecError::package_runtime("Runtime numeric mutation targeted a non-number")),
        };
        self.write_field(entity_id, field_path, replacement.clone())?;
        match replacement {
            Value::Int(value) => Ok(value),
            Value::Float(value) => sylvia_engine::exec::error::float_to_int(value),
            _ => unreachable!("a number"),
        }
    }
    fn create_entity(&mut self, entity_id: &Value, value: &Value) -> Result<(), ExecError> {
        self.inner.create_entity(entity_id, value)
    }
    fn write_participant_field(
        &mut self,
        participant_id: &str,
        field_path: &str,
        value: Value,
    ) -> Result<(), ExecError> {
        self.inner.write_participant_field(participant_id, field_path, value)
    }
    fn combat_mut(&mut self) -> &mut Dict {
        &mut self.combat
    }
    fn combat(&self) -> &Dict {
        &self.combat
    }

    fn supports_spatial(&self) -> bool {
        true
    }

    fn spatial_snapshot(&mut self, scene_path: &str) -> Result<Value, ExecError> {
        let scene = self.player_scene(scene_path)?;
        Ok(Value::from_json(&self.inner.spatial_mut().snapshot(scene_path, &scene)?))
    }

    fn spatial_zones(&mut self, scene_path: &str) -> u64 {
        self.inner.spatial_mut().zones(scene_path)
    }

    fn spatial_query(
        &mut self,
        scene_path: &str,
        operation: &str,
        query: &Value,
        snapshot: &Value,
    ) -> Result<Value, ExecError> {
        let Value::Dict(_) = query else {
            return Err(ExecError::package_runtime("Spatial query input must be an object"));
        };
        let query = json_safe(query)?;
        let scene = self.player_scene(scene_path)?;
        let Json::Object(query) = query else { unreachable!("a dict") };
        let snapshot = match snapshot {
            Value::None => Json::Null,
            Value::Dict(_) => json_safe(snapshot)?,
            _ => {
                self.inner.spatial_mut().engine(scene_path, &scene)?;
                return Err(ExecError::package_runtime("Spatial snapshot reference is invalid"));
            }
        };
        Ok(Value::from_json(
            &self.inner.spatial_mut().query(scene_path, &scene, operation, &query, &snapshot)?,
        ))
    }

    fn spatial_mutation(&mut self, scene_path: &str, request: &Value) -> Result<Value, ExecError> {
        let Value::Dict(_) = request else {
            return Err(ExecError::package_runtime("Spatial mutation input must be an object"));
        };
        let request = json_safe(request)?;
        let scene = self.player_scene(scene_path)?;
        let (advanced, result) = self.inner.spatial_mut().mutation(scene_path, &scene, &request)?;
        let field = scene_path.strip_prefix("state.").unwrap_or(scene_path);
        self.write_field("state", field, Value::from_json(&Json::Object(advanced)))?;
        Ok(Value::from_json(&result))
    }

    fn hold(&self) -> Held {
        let mut held = self.inner.hold();
        held.shown_combat = Some(self.combat.clone());
        held
    }

    fn put_back(&mut self, mut held: Held) {
        if let Some(combat) = held.shown_combat.take() {
            self.combat = combat;
        }
        self.inner.put_back(held);
    }

    fn register_spatial_private_variable(&mut self, name: &str) {
        self.inner.spatial_mut().register_private(name);
    }

    fn register_state_parameter(&mut self, name: &str, source: &str) {
        self.inner.spatial_mut().register_state_parameter(name, source);
    }

    fn register_spatial_aggregate(&mut self, name: &str, source: &Value) {
        self.inner.spatial_mut().register_aggregate(name, source);
    }

    fn record_shot_effect(&mut self, request: &Value) -> Result<(), ExecError> {
        let mut spatial = std::mem::take(self.inner.spatial_mut());
        let result = spatial.record_shot(request, |path| self.player_scene(path));
        *self.inner.spatial_mut() = spatial;
        result
    }

    fn record_effect(&mut self, request: &Value, params: &[(String, String)]) -> Result<(), ExecError> {
        let mut spatial = std::mem::take(self.inner.spatial_mut());
        let result = spatial.record_effect(request, params, |path| self.player_scene(path));
        *self.inner.spatial_mut() = spatial;
        result
    }
}

impl PlayerViewBridge {
    fn scene_snapshot(&mut self, scene_path: &str) -> Result<JsonMap, ExecError> {
        let scene = self.player_scene(scene_path)?;
        Ok(self.inner.spatial_mut().engine(scene_path, &scene)?.snapshot().as_payload())
    }

    /// A scene read in the player view: the scene read through the player-known boundary, then
    /// filtered to its player-known membership again, keeping the mechanical metadata of the rows
    /// kept.
    fn player_scene(&self, scene_path: &str) -> Result<Json, ExecError> {
        let field = sylvia_engine::exec::spatial_bridge::scene_field(scene_path)?;
        let value = sylvia_engine::exec::spatial_bridge::scene_value(&self.read_field("state", field)?)?;
        crate::tactical_grid::player_known_spatial_scene(&value, true)
            .map(Json::Object)
            .map_err(sylvia_engine::exec::spatial_bridge::spatial_error)
    }
}

fn condition_holds(expression: &str, ctx: &ExecutionContext<'_>) -> Control<bool> {
    ctx.with_eval(|eval| sylvia_engine::expr::evaluate_condition(expression, eval))
        .map_err(|_| ControlError::Other)
}

/// The declared physical queries and local scalar calculations, without effects or dice. Each
/// query's resolved input is returned, for a map preview.
fn prepare_player_control_values(
    policy: &PlayerControls,
    ctx: &mut ExecutionContext<'_>,
) -> Control<JsonMap> {
    let mut resolved_queries = JsonMap::new();
    for declaration in &policy.queries {
        let name = declaration.store_as.as_str();
        if ctx.vars.contains_key(name) {
            // "Player query would replace a bound variable".
            return Err(ControlError::Other);
        }
        let query = sylvia_engine::exec::effects::resolve_spatial_input(
            &Value::from_json(&Json::Object(declaration.query.clone())),
            ctx,
        );
        let Value::Dict(query_map) = &query else {
            // "Player query is unavailable".
            return Err(ControlError::Other);
        };
        let operation = declaration.operation;
        if operation == SpatialOperation::Path
            && !matches!(query_map.get("max_steps"), Some(Value::Int(steps)) if (1..=4096).contains(steps))
        {
            // "Player path query exceeds the selection limit".
            return Err(ControlError::Other);
        }
        let bridge = ctx.state_bridge.as_deref_mut().ok_or(ControlError::Other)?;
        let result = bridge.spatial_query(&declaration.scene, operation.as_str(), &query, &Value::None)?;
        ctx.vars.insert(name.to_owned(), result);
        ctx.state_bridge.as_deref_mut().ok_or(ControlError::Other)?.register_spatial_private_variable(name);
        resolved_queries.insert(name.to_owned(), json_safe(&query).map_err(|_| ControlError::Other)?);
    }
    for calculation in &policy.calculations {
        let (name, expression) = (calculation.field.as_str(), calculation.value.as_str());
        if ctx.vars.contains_key(name) {
            // "Player calculation would replace a bound variable".
            return Err(ControlError::Other);
        }
        let condition = calculation.condition.as_deref().unwrap_or("true");
        let mut value = Value::None;
        if condition_holds(condition, ctx)? {
            value = ctx
                .with_eval(|eval| sylvia_engine::expr::evaluate_expression(expression, eval))
                .map_err(|_| ControlError::Other)?;
            let scalar = match &value {
                Value::None | Value::Bool(_) | Value::Int(_) | Value::Str(_) => true,
                Value::Float(number) => number.is_finite(),
                _ => false,
            };
            if !scalar {
                // "Player calculation did not return a scalar".
                return Err(ControlError::Other);
            }
        }
        ctx.vars.insert(name.to_owned(), value);
    }
    Ok(resolved_queries)
}

/// The policy's deterministic owners on the disposable bridge, without rolls, relocation, commit or
/// choices; their scalar results. Only the player view projects a preflight path.
fn player_preflight(
    host: &PackageHost,
    policy: &PlayerControls,
    parameters: &Dict,
    bridge: &mut (dyn StateBridge + 'static),
    player_view: bool,
    open: &BTreeSet<String>,
) -> Control<(Dict, Value)> {
    let budget = ExecutionBudget { preflight_only: true, ..ExecutionBudget::default() };
    let mut dice = Dice::new();
    let mut scalars = Dict::new();
    let mut selected_route = Value::None;
    let route_name = policy.preflight_path.as_ref().map(|path| path.route.clone());
    for name in &policy.preflight {
        let target = host.tool(name).ok_or(ControlError::Other)?;
        let names: Vec<String> = target.parameters.iter().map(|parameter| parameter.name.to_str()).collect();
        // A preflight that takes an input still to pick runs on the pick.
        if names.iter().any(|name| open.contains(name) && !parameters.contains_key(name)) {
            continue;
        }
        let values: Dict = parameters
            .iter()
            .filter(|(key, _)| names.contains(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        // The live combat state, or the player view's own projection.
        let combat = if player_view { Combat::own(bridge.combat().clone()) } else { Combat::Bridge };
        let result = execute_tool(
            name,
            &values,
            host,
            Some(&mut *bridge),
            combat,
            Some(&budget),
            &mut dice,
            None,
            None,
            NestedMode::Preflight,
        )?;
        if !result.success {
            // Authored refusals are preserved; unexpected runtime failures stay private.
            if let (Some("precondition"), Some(error)) = (result.failure_kind.as_deref(), &result.error) {
                return match DomainError::ruleset_precondition_rejected(error, &result.failure_reasons) {
                    Ok(error) => Err(ControlError::Rejected(error.message().to_owned())),
                    Err(_) => Err(ControlError::Other),
                };
            }
            return Err(ControlError::Other);
        }
        for (key, value) in &result.context {
            if matches!(value, Value::None | Value::Str(_) | Value::Bool(_) | Value::Int(_) | Value::Float(_))
            {
                scalars.insert(key.clone(), value.clone());
            }
        }
        if let Some(route) = route_name.as_ref().and_then(|name| result.context.get(name)) {
            selected_route = route.clone();
        }
    }
    let _ = player_view;
    Ok((scalars, selected_route))
}

struct ControlInner {
    package_id: String,
    tool_name: String,
    runtime: Arc<RuntimeTables>,
    policy: PlayerControls,
    host: OnceLock<Arc<PackageHost>>,
}

impl ControlInner {
    fn new(
        package_id: &str,
        declaration: &ToolDeclaration,
        runtime_bytes: &(impl crate::package_runtime::RuntimeBytes + ?Sized),
    ) -> Result<Self, PackageRuntimeFailure> {
        let runtime = parse_runtime(package_id, runtime_bytes)?;
        let metadata = crate::package_runtime::tool_metadata_of(&runtime, &declaration.name)?;
        let policy = crate::player_actions::parse_player_controls(metadata.get("player_controls"));
        Ok(Self {
            package_id: package_id.to_owned(),
            tool_name: declaration.name.clone(),
            runtime,
            policy,
            host: OnceLock::new(),
        })
    }

    fn host(&self) -> Arc<PackageHost> {
        self.host.get_or_init(|| PackageHost::shared(&self.runtime)).clone()
    }

    fn fmt(&self, name: &str, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct(name)
            .field("package_id", &self.package_id)
            .field("tool_name", &self.tool_name)
            .finish()
    }
}

/// Player prerequisites on copied state, without effects or raw context output. Cloning shares
/// it; equality is identity.
#[derive(Clone)]
pub struct PlayerActionChecker(Arc<ControlInner>);

/// The declared calculations with player-known geometry, without revealing hidden detours.
/// Cloning shares it; equality is identity.
#[derive(Clone)]
pub struct PlayerActionPreviewer(Arc<ControlInner>);

impl std::fmt::Debug for PlayerActionChecker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt("PlayerActionChecker", formatter)
    }
}

impl std::fmt::Debug for PlayerActionPreviewer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt("PlayerActionPreviewer", formatter)
    }
}

impl PartialEq for PlayerActionChecker {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for PlayerActionPreviewer {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The tool is read without checking the declaration, so an undeclared tool fails.
pub fn materialize_player_action_checker(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl crate::package_runtime::RuntimeBytes + ?Sized),
) -> Result<PlayerActionChecker, PackageRuntimeFailure> {
    Ok(PlayerActionChecker(Arc::new(ControlInner::new(package_id, declaration, runtime_bytes)?)))
}

pub fn materialize_player_action_previewer(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl crate::package_runtime::RuntimeBytes + ?Sized),
) -> Result<PlayerActionPreviewer, PackageRuntimeFailure> {
    Ok(PlayerActionPreviewer(Arc::new(ControlInner::new(package_id, declaration, runtime_bytes)?)))
}

/// The owner's answer for one control and the inputs given: why it can't be done now, if it
/// can't, and its declared cost as the player is told it (empty when the tool declares none).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerDecision {
    pub reason: Option<String>,
    /// What the refusing precondition says answers it (its `opens`).
    pub opens: Option<String>,
    /// Whether the reason is a cost the holder can't pay.
    pub unpaid: bool,
    pub cost: Vec<Cost>,
}

/// The campaign as one check reads it: its state roots and its participants' records, whole or
/// as the player's view knows them.
#[derive(Debug, Clone)]
pub struct Seen {
    pub state: JsonMap,
    pub participants: JsonMap,
}

impl Seen {
    /// A copy of the records as `package`'s tools read them.
    fn bridge(&self, package: &str) -> Result<MemoryStateBridge, ExecError> {
        MemoryStateBridge::new(package, &dict_of(&self.state), Some(&dict_of(&self.participants)))
    }
}

/// The features one tool uses, and the inputs that say whose and which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFeatures {
    pub holder_input: String,
    pub feature_input: String,
    /// In the author's order.
    pub features: Vec<UsedFeature>,
}

/// A feature a character can use, in the player's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFeature {
    pub id: String,
    pub label: String,
    pub text: Option<String>,
    /// The inputs it needs picked, as a control's `choices`; null for none.
    pub choices: Json,
    /// The inputs the panel fills with what the player chose on it.
    pub chosen: BTreeSet<String>,
    /// The older control its own stands in for.
    pub replaces: Option<String>,
}

/// The names a control's own declaration reads, with their values. They are kept as the evaluator
/// reads them: a character's whole record is converted once, not for every expression over it.
#[derive(Debug, Clone)]
pub struct ControlNames(Dict);

impl<const N: usize> From<[(&str, Json); N]> for ControlNames {
    fn from(names: [(&str, Json); N]) -> Self {
        Self(names.iter().map(|(name, value)| ((*name).to_owned(), Value::from_json(value))).collect())
    }
}

impl ControlNames {
    pub fn insert(&mut self, name: &str, value: &Json) {
        self.0.insert(name.to_owned(), Value::from_json(value));
    }

    pub fn remove(&mut self, name: &str) {
        self.0.shift_remove(name);
    }

    /// Whether the names record a field path; a path whose root isn't one of them always counts.
    pub fn record(&self, path: &[String]) -> bool {
        let Some((root, fields)) = path.split_first() else { return true };
        let Some(mut at) = self.0.get(root) else { return true };
        for name in fields {
            let Value::Dict(held) = at else { return false };
            let Some(next) = held.get(name) else { return false };
            at = next;
        }
        true
    }
}

impl PlayerActionChecker {
    /// An expression of the control's own declaration (who has it, where a choice's values come
    /// from) over `names`, with the Ruleset's definitions and configuration. `None` when it
    /// doesn't evaluate: such an expression can't grant a control or offer a value.
    pub fn evaluate(&self, expression: &str, names: &ControlNames) -> Option<Json> {
        let host = self.0.host();
        let ControlNames(vars) = names;
        let combat = vars.get("combat").cloned().unwrap_or_else(|| Value::dict(Dict::new()));
        let empty = Dict::new();
        let eval = sylvia_engine::expr::eval::EvalContext {
            params: &empty,
            vars,
            entities: &empty,
            combat_state: &combat,
            ruleset_config: host.ruleset_config(),
            definitions: host.definitions(),
            budget: None,
            required_inputs: false,
        };
        let value = sylvia_engine::expr::eval::evaluate_expression(expression, &eval).ok()?;
        json_safe(&value).ok()
    }

    /// The texts in each list `names` names, as the runtime's tool `rule` leaves them after running on a
    /// copy of the campaign. `None` when it can't run or sets no such list.
    pub fn lists<const N: usize>(
        &self,
        rule: &str,
        names: [&str; N],
        seen: &Seen,
    ) -> Option<[Vec<String>; N]> {
        let host = self.0.host();
        let mut bridge = MemoryStateBridge::new(
            &self.0.package_id,
            &dict_of(&seen.state),
            Some(&dict_of(&seen.participants)),
        )
        .ok()?;
        let bound = runtime_parameters(host.tool(rule)?, &Dict::new(), &bridge, false).ok()?;
        let budget = ExecutionBudget { preflight_only: true, ..ExecutionBudget::default() };
        let result = execute_tool(
            rule,
            &bound,
            &*host,
            Some(&mut bridge),
            Combat::Bridge,
            Some(&budget),
            &mut Dice::new(),
            None,
            None,
            NestedMode::Preflight,
        )
        .ok()
        .filter(|result| result.success)?;
        let mut lists = [const { Vec::new() }; N];
        for (list, name) in lists.iter_mut().zip(names) {
            let Value::List(items) = result.context.get(name)? else { return None };
            *list = items.iter().map(Value::to_str).collect();
        }
        Some(lists)
    }

    /// The decision for these inputs. `open` names the inputs the player hasn't picked yet (an
    /// option's check): what reads one of them is left to the check on the pick.
    pub fn decide(&self, parameters: &JsonMap, seen: &Seen, open: &BTreeSet<String>) -> PlayerDecision {
        self.decide_from(parameters, seen, open, true)
    }

    /// [`Self::decide`], leaving what the tool works out from where its creature stands to the run
    /// when that place isn't `placed` (known).
    pub(crate) fn decide_from(
        &self,
        parameters: &JsonMap,
        seen: &Seen,
        open: &BTreeSet<String>,
        placed: bool,
    ) -> PlayerDecision {
        if !self.0.policy.available {
            return PlayerDecision {
                reason: Some("This Ruleset's player controls are unavailable".into()),
                ..PlayerDecision::default()
            };
        }
        let mut told = PlayerDecision::default();
        let reason = match self.run(parameters, seen, open, placed, &mut told) {
            Ok(reason) => reason,
            Err(ControlError::Rejected(reason)) => Some(reason),
            // An invalid expression or missing state cannot enable a control or expose its inputs.
            Err(ControlError::Other) => Some(UNDETERMINED.into()),
        };
        let reason = match reason {
            Some(general) if [GENERAL, UNDETERMINED].contains(&general.as_str()) => {
                Some(self.refused_by_the_fight(seen).unwrap_or(general))
            }
            reason => reason,
        };
        PlayerDecision { reason, ..told }
    }

    /// The Ruleset's words for the first condition it declares that the fight alone already fails.
    /// They stand in for general words where a tool couldn't be read far enough to say why: one that
    /// takes its creature from the turn has none to take while nobody has one.
    fn refused_by_the_fight(&self, seen: &Seen) -> Option<String> {
        let host = self.0.host();
        let tool = host.tool(&self.0.tool_name)?;
        let combat = Value::dict(seen.bridge(&self.0.package_id).ok()?.combat().clone());
        let names = ControlNames::from([("combat", json_safe(&combat).ok()?)]);
        let fails = |condition: &str| {
            roots_read(condition).is_some_and(|roots| roots.iter().all(|root| root == "combat"))
                && self.evaluate(condition, &names) == Some(Json::Bool(false))
        };
        let declared = match &tool.pre_conditions {
            Value::List(items) | Value::Tuple(items) => items.as_slice(),
            _ => &[],
        };
        let of_tool = declared.iter().find_map(|condition| {
            let Value::Dict(map) = condition else { return None };
            let text = |key: &str| map.get(key).map(Value::to_str);
            if !fails(&text("condition")?) {
                return None;
            }
            // An `error` is written for the Game Master: one in the package format's own word isn't
            // the player's.
            let error = || text("error").filter(|words| !words.contains("package"));
            let words = text("reason").or_else(error)?;
            let words = without_input_hint(&words);
            let fixed = !words.is_empty() && !words.contains(['{', '}']) && !names_an_internal_id(words);
            fixed.then(|| words.to_owned())
        });
        of_tool.or_else(|| {
            let failed = self.0.policy.checks.iter().find(|check| fails(&check.condition));
            failed.map(|check| check.reason.clone())
        })
    }

    /// Whether the Ruleset says what this tool costs; an empty `spends` says it costs nothing.
    pub fn declares_cost(&self) -> bool {
        self.0.host().tool(&self.0.tool_name).is_some_and(|tool| tool.spends.is_some())
    }

    /// The features this control's tool uses, when it is the tool its Ruleset uses them with.
    pub fn used_features(&self) -> Option<UsedFeatures> {
        let host = self.0.host();
        let declared = host.features()?.declared();
        let uses = declared.uses.as_ref().filter(|uses| uses.tool == self.0.tool_name)?;
        let used = declared.features.iter().filter(|(_, feature)| feature.used.is_some());
        Some(UsedFeatures {
            holder_input: uses.holder.clone(),
            feature_input: uses.feature.clone(),
            features: used
                .map(|(id, feature)| UsedFeature {
                    id: id.clone(),
                    label: feature.label.clone(),
                    text: feature.text.clone(),
                    choices: feature
                        .used
                        .as_ref()
                        .filter(|used| !used.picks.is_empty())
                        .and_then(|used| serde_json::to_value(&used.picks).ok())
                        .unwrap_or_default(),
                    chosen: feature.used.iter().flat_map(|used| used.chosen.keys().cloned()).collect(),
                    replaces: feature.used.as_ref().and_then(|used| used.replaces.clone()),
                })
                .collect(),
        })
    }

    /// The features `character` has and can use, by id; none when the Ruleset can't work it out.
    pub fn features_held(&self, character: &str, seen: &Seen) -> BTreeSet<String> {
        self.held(character, seen, |feature| feature.used.is_some())
    }

    /// Whether `character` has a feature that answers at `moment` with `change`; not when the Ruleset
    /// can't work it out.
    pub fn has_answer(&self, character: &str, seen: &Seen, moment: &str, change: &str) -> bool {
        !self.held(character, seen, |feature| feature.answers_with(moment, change)).is_empty()
    }

    fn held(&self, character: &str, seen: &Seen, kind: impl Fn(&Feature) -> bool) -> BTreeSet<String> {
        let (host, tool) = (self.0.host(), &self.0.tool_name);
        let held = |mut bridge| {
            sylvia_engine::exec::features_held::held(&*host, &mut bridge, tool, character, kind).ok()
        };
        seen.bridge(&self.0.package_id).ok().and_then(held).unwrap_or_default()
    }

    /// What the Ruleset's turn gives `entity`, and what is left of it.
    pub fn turn_counts(&self, entity: &str, seen: &Seen) -> Vec<TurnCount> {
        let host = self.0.host();
        let (Some(ledger), Ok(bridge)) = (host.ledger(), seen.bridge(&self.0.package_id)) else {
            return Vec::new();
        };
        let counts = BridgeCounts { bridge: &bridge, evaluate: holder_count(&*host) };
        sylvia_engine::exec::spending::turn_counts(&ledger.resources, entity, &counts)
    }

    /// Whether the tool takes its creature along a route.
    pub(crate) fn moves(&self) -> bool {
        self.0.policy.preflight_path.is_some()
    }

    /// The campaign's records once this tool has run for these inputs: what it spends and what it
    /// gives. `None` when nobody can say before it runs, because it rolls dice or asks for a choice,
    /// and when it refuses.
    pub(crate) fn ran(&self, parameters: &JsonMap, seen: &Seen) -> Option<Seen> {
        let inner = &*self.0;
        let host = inner.host();
        let tool = host.tool(&inner.tool_name)?;
        let mut bridge = seen.bridge(&inner.package_id).ok()?;
        let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false).ok()?;
        let run = |dice: &mut Dice| {
            execute_tool(
                &inner.tool_name,
                &bound,
                &*host,
                Some(&mut bridge),
                Combat::Bridge,
                None,
                dice,
                None,
                Some(ProcedureExecutor { depth: 0, combat: Combat::Bridge }),
                NestedMode::Package,
            )
        };
        let (result, _) = Dice::new().use_roll_source(Box::new(sylvia_engine::dice::NoDice), run);
        if !result.ok()?.success {
            return None;
        }
        let mut after = seen.clone();
        for change in bridge.mutations().ok()? {
            after.state.insert(format!("{}.{}", change.namespace, change.key), change.value);
        }
        for change in bridge.participant_mutations().ok()? {
            let participant = after.participants.get_mut(&change.participant_id)?.as_object_mut()?;
            participant.insert("data".into(), Json::Object(change.data));
        }
        Some(after)
    }

    /// The campaign's records once this tool's cost for these inputs is taken, and the use of a
    /// feature is counted, or `None` when it
    /// takes nothing now: it costs nothing, can't be paid, or its own preconditions refuse it.
    pub fn paid(&self, parameters: &JsonMap, seen: &Seen, open: &BTreeSet<String>) -> Option<Seen> {
        let inner = &*self.0;
        let host = inner.host();
        let tool = host.tool(&inner.tool_name)?;
        let mut bridge = seen.bridge(&inner.package_id).ok()?;
        let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false).ok()?;
        let budget = ExecutionBudget { open_inputs: open.clone(), ..ExecutionBudget::default() };
        let mut dice = Dice::new();
        let prepared = prepare_tool_context(
            &inner.tool_name,
            &bound,
            &*host,
            Some(&mut bridge),
            Combat::Bridge,
            &budget,
            &mut dice,
            None,
            None,
            NestedMode::Preflight,
        );
        let Ok(Prepared::Context(mut ctx)) = prepared else { return None };
        let counts = sylvia_engine::exec::spending::after(&ctx.extras.charges);
        let used =
            sylvia_engine::exec::feature_use::recorded(&inner.tool_name, host.features(), &mut ctx).ok()?;
        let mut after = seen.clone();
        let entities = after.state.get_mut(&format!("{}.entities", inner.package_id))?;
        for ((entity, field), count) in counts {
            let mut at = entities.get_mut(&entity)?;
            for part in field.split('.') {
                at = at.as_object_mut()?.entry(part).or_insert_with(|| serde_json::json!({}));
            }
            *at = count.into();
        }
        if let Some((holder, records)) = used {
            let holder = entities.get_mut(&holder)?.as_object_mut()?;
            for (field, record) in &records {
                holder.insert(field.clone(), json_safe(record).ok()?);
            }
        }
        Some(after)
    }

    /// Why it can't be done, if it can't; `told` gets the cost, and what answers a refusal.
    fn run(
        &self,
        parameters: &JsonMap,
        seen: &Seen,
        open: &BTreeSet<String>,
        placed: bool,
        told: &mut PlayerDecision,
    ) -> Control<Option<String>> {
        let inner = &*self.0;
        let host = inner.host();
        let tool = host.tool(&inner.tool_name).ok_or(ControlError::Other)?;
        let mut bridge = seen.bridge(&inner.package_id)?;
        let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false)?;
        let budget = ExecutionBudget { open_inputs: open.clone(), ..ExecutionBudget::default() };
        let mut dice = Dice::new();
        {
            let prepared = prepare_tool_context(
                &inner.tool_name,
                &bound,
                &*host,
                Some(&mut bridge),
                Combat::Bridge,
                &budget,
                &mut dice,
                None,
                None,
                NestedMode::Preflight,
            )?;
            let mut ctx = match prepared {
                Prepared::Result(result) => {
                    told.cost.clone_from(&result.cost);
                    told.opens.clone_from(&result.player_opens);
                    told.unpaid = !result.cost.is_empty();
                    return Ok(Some(unmet_reason(&result, &tool.pre_conditions)));
                }
                Prepared::Context(ctx) => ctx,
            };
            told.cost.clone_from(&ctx.extras.cost);
            prepare_player_control_values(&inner.policy, &mut ctx)?;
            for check in &inner.policy.checks {
                if reads_open(&check.condition, open) {
                    continue;
                }
                if !condition_holds(&check.condition, &ctx)? {
                    return Ok(Some(check.reason.clone()));
                }
            }
        }
        if placed {
            let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false)?;
            player_preflight(&host, &inner.policy, &bound, &mut bridge, false, open)?;
        }
        Ok(None)
    }
}

/// What the player reads when neither the Ruleset's words nor a cost say why.
const GENERAL: &str = "This action's prerequisites are not currently met";
const UNDETERMINED: &str = "This action's availability could not be determined";

/// Why a control is off when its tool refuses before running: the first failed pre-condition's
/// `reason`, the words its author wrote for the player, when it declares one; a cost that can't be
/// paid in the engine's words; otherwise its `error` without the hint that names the GM's input.
/// Of an `error`, only a rule's fixed words reach the player; one filled in from state, any text
/// naming an id, and any other failure (an input the player didn't choose, an unavailable tool)
/// give general words instead, since those can carry what the player isn't meant to see.
fn unmet_reason(result: &ToolResult, conditions: &Value) -> String {
    let reason = match (result.failure_kind.as_deref(), result.error.as_deref()) {
        // A cost the holder can't pay: the engine's own words, made from the cost's labels.
        (Some("precondition"), Some(reason)) if !result.cost.is_empty() => return reason.into(),
        // The precondition's own words for the player, unless they name an internal id.
        (Some("precondition"), Some(_)) if result.player_reason.is_some() => {
            let reason = result.player_reason.as_deref().unwrap_or_default().trim();
            return if reason.is_empty() || names_an_internal_id(reason) {
                GENERAL.into()
            } else {
                reason.into()
            };
        }
        (Some("precondition"), Some(reason)) => without_input_hint(reason),
        _ => return GENERAL.into(),
    };
    let fixed = match conditions {
        Value::List(items) | Value::Tuple(items) => items.iter().any(|condition| match condition {
            Value::Dict(map) => map.get("error").map(Value::to_str).is_some_and(|template| {
                !template.contains(['{', '}']) && without_input_hint(&template) == reason
            }),
            _ => false,
        }),
        _ => false,
    };
    if !fixed || reason.is_empty() || names_an_internal_id(reason) {
        GENERAL.into()
    } else {
        reason.into()
    }
}

fn without_input_hint(reason: &str) -> &str {
    let reason = match reason.rfind(" Check input '") {
        Some(at) if reason[at..].ends_with("'.") => &reason[..at],
        _ if reason.starts_with("Check input '") && reason.ends_with("'.") => "",
        _ => reason,
    };
    reason.trim()
}

/// Whether text carries a snake_case name (`begin_srd_reaction_retreat`), which a player's
/// reason shouldn't show.
fn names_an_internal_id(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| word.trim_matches('_').contains('_'))
}

/// A preview's public value as card JSON. Preflight scalars may be non-finite floats, which
/// JSON cannot hold; an empty object stands for them, which every card path refuses in the same
/// way.
fn card_value(value: &Value) -> Json {
    json_safe(value).unwrap_or_else(|_| Json::Object(JsonMap::new()))
}

impl PlayerActionPreviewer {
    /// `{"preview": card, "map_preview": ...}`, or `None` when there is nothing to preview or the
    /// selection cannot be previewed.
    pub fn preview(&self, parameters: &JsonMap, state: &JsonMap, participants: &JsonMap) -> Option<JsonMap> {
        let policy = &self.0.policy;
        if !policy.available || !policy.has_own_preview() {
            return None;
        }
        // Selection changes and unsupported declarations cannot expose a private exception.
        self.run(parameters, state, participants).ok().flatten()
    }

    fn run(&self, parameters: &JsonMap, state: &JsonMap, participants: &JsonMap) -> Control<Option<JsonMap>> {
        let inner = &*self.0;
        let policy = &inner.policy;
        let host = inner.host();
        let tool = host.tool(&inner.tool_name).ok_or(ControlError::Other)?;
        let memory =
            MemoryStateBridge::new(&inner.package_id, &dict_of(state), Some(&dict_of(participants)))?;
        let mut bridge = PlayerViewBridge::new(memory)?;
        let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false)?;
        let budget = ExecutionBudget::default();
        let mut dice = Dice::new();
        let calculated: (Vec<(String, Value)>, JsonMap, JsonMap) = {
            let combat = Combat::own(bridge.combat().clone());
            let prepared = prepare_tool_context(
                &inner.tool_name,
                &bound,
                &*host,
                Some(&mut bridge),
                combat,
                &budget,
                &mut dice,
                None,
                None,
                NestedMode::Preflight,
            )?;
            let mut ctx = match prepared {
                Prepared::Result(_) => return Ok(None),
                Prepared::Context(ctx) => ctx,
            };
            let queries = prepare_player_control_values(policy, &mut ctx)?;
            let mut calculated = Vec::new();
            for calculation in &policy.calculations {
                let name = &calculation.field;
                calculated.push((name.clone(), ctx.vars.get(name).cloned().unwrap_or(Value::None)));
            }
            // The query results a map preview draws.
            let mut results = JsonMap::new();
            for name in queries.keys() {
                let value = ctx.vars.get(name).cloned().unwrap_or(Value::None);
                results.insert(name.clone(), json_safe(&value).map_err(|_| ControlError::Other)?);
            }
            (calculated, queries, results)
        };
        let (calculated, queries, results) = calculated;
        let bound = runtime_parameters(tool, &dict_of(parameters), &bridge, false)?;
        let (preflight, selected_route) =
            player_preflight(&host, policy, &bound, &mut bridge, true, &BTreeSet::new())?;
        let mut map_preview = Json::Null;
        if let Some(path) = &policy.preflight_path {
            // The preflight path, projected through its scene's engine.
            let cost = preflight.get(&path.cost).cloned().unwrap_or(Value::None);
            let scene = bridge.scene_snapshot(&path.scene)?;
            let route = match &selected_route {
                Value::Dict(_) => Some(json_safe(&selected_route).map_err(|_| ControlError::Other)?),
                _ => None,
            };
            let cost = match &cost {
                Value::Int(_) | Value::Float(_) => json_safe(&cost).ok(),
                _ => None,
            };
            let projected = crate::spatial_preview::project_preflight_path(
                route.as_ref().and_then(Json::as_object),
                cost.as_ref(),
                &scene,
            )
            .map_err(|_| ControlError::Other)?;
            map_preview = Json::Object(projected);
        }
        if let Some(declaration) = &policy.map_preview {
            let mut scenes = JsonMap::new();
            for query in &policy.queries {
                let scene = bridge.scene_snapshot(&query.scene)?;
                scenes.insert(query.store_as.clone(), Json::Object(scene));
            }
            let projected =
                crate::spatial_preview::project_spatial_preview(declaration, &results, &queries, &scenes)
                    .map_err(|_| ControlError::Other)?;
            map_preview = Json::Object(projected);
        }
        let mut public_context = JsonMap::new();
        for (key, value) in preflight.iter() {
            public_context.insert(key.clone(), card_value(value));
        }
        for (key, value) in &calculated {
            public_context.insert(key.clone(), card_value(value));
        }
        let declaration = policy.preview.clone().map(Json::Object);
        let card = project_result_card(declaration.as_ref(), parameters, &public_context);
        let mut preview = JsonMap::new();
        preview.insert("preview".into(), card.map_or(Json::Null, Json::Object));
        preview.insert("map_preview".into(), map_preview);
        Ok(Some(preview))
    }
}

/// The narrative directive style a Ruleset gives a line written for the player, to be shown as
/// written: `narrate: {text: ..., style: player_facing}`.
pub const PLAYER_FACING_STYLE: &str = "player_facing";

/// Take a committed result's lines for the player out of its `narrative_directives`, in order,
/// leaving its other directives. A result without them is left as it was.
pub fn take_player_facing_lines(result: &mut Json) -> Vec<String> {
    let Some(Json::Array(directives)) = result.get_mut("narrative_directives") else { return Vec::new() };
    let player_facing =
        |directive: &Json| directive.get("style").and_then(Json::as_str) == Some(PLAYER_FACING_STYLE);
    if !directives.iter().any(player_facing) {
        return Vec::new();
    }
    let (lines, kept): (Vec<Json>, Vec<Json>) =
        std::mem::take(directives).into_iter().partition(player_facing);
    *directives = kept;
    lines
        .iter()
        .filter_map(|directive| directive.get("text").and_then(Json::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn rules(errors: &[&str]) -> Value {
        Value::List(Arc::new(
            errors
                .iter()
                .map(|error| {
                    let mut map = Dict::new();
                    map.insert("condition".into(), Value::Str("false".into()));
                    map.insert("error".into(), Value::Str((*error).into()));
                    Value::Dict(Arc::new(map))
                })
                .collect(),
        ))
    }

    fn refused(kind: Option<&str>, error: &str, templates: &[&str]) -> String {
        let result = ToolResult {
            success: false,
            error: Some(error.into()),
            failure_kind: kind.map(Into::into),
            ..ToolResult::default()
        };
        unmet_reason(&result, &rules(templates))
    }

    #[test]
    fn a_rules_fixed_words_reach_the_player_without_the_input_hint() {
        let stabilize = "Only a dying creature at 0 Hit Points can be stabilized. Check input 'target'.";
        assert_eq!(
            refused(Some("precondition"), stabilize, &["Action used.", stabilize]),
            "Only a dying creature at 0 Hit Points can be stabilized."
        );
        assert_eq!(refused(Some("precondition"), "Action used.", &["Action used."]), "Action used.");
    }

    #[test]
    fn filled_in_reasons_ids_and_other_failures_give_general_words() {
        assert_eq!(refused(Some("validation"), "Missing input 'target'.", &[]), GENERAL);
        assert_eq!(
            refused(Some("precondition"), "Check input 'target'.", &["Check input 'target'."]),
            GENERAL
        );
        assert_eq!(
            refused(Some("precondition"), "Grey Wolf is out of reach.", &["{target_name} is out of reach."]),
            GENERAL
        );
        let retreat = "Finish the forced retreat (begin_srd_reaction_retreat) before ending the turn.";
        assert_eq!(refused(Some("precondition"), retreat, &[retreat]), GENERAL);
    }

    /// What a player's own preview reads after steps are taken back: where the body stands, the fight,
    /// and a map that answers again.
    #[test]
    fn a_players_view_goes_back_with_the_steps_taken_back() {
        let runner = json!({
            "id": "runner", "map_id": "field", "position": [2.5, 2.5, 0.0],
            "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 1.8, "facing": [1, 0],
            "active": true, "movement": "blocking", "visibility": "opaque",
            "metadata": {"player": {"label": "Runner", "kind": "unit"}},
        });
        let scene = json!({
            "format": 1,
            "map": {
                "id": "field", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [20, 20, 10]},
                "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 10}],
            },
            "geometry": [], "entities": [runner], "zones": [], "terrain": [],
        });
        let roots = json!({
            "views.state": {"scene": scene}, "views.entities": {}, "views.combat": {"round": 1},
        });
        let Value::Dict(roots) = Value::from_json(&roots) else { unreachable!("an object") };
        let memory = MemoryStateBridge::new("views", &roots, None).expect("a bridge");
        let mut view = PlayerViewBridge::new(memory).expect("a view");
        let step = |to: f64| {
            Value::from_json(&json!({
                "map_id": "field", "expected_revision": 0, "target": {"kind": "entity", "id": "runner"},
                "patch": {"position": [to, 2.5, 0.0]},
            }))
        };
        let clear_way = |view: &mut PlayerViewBridge| {
            let ahead = Value::from_json(&json!({
                "map_id": "field", "moving_entity_id": "runner", "destination": [12.5, 2.5, 0.0],
                "include_entities": true,
            }));
            let result = view.spatial_query("state.scene", "sweep", &ahead, &Value::None).expect("an answer");
            json_safe(&nested_get(&result, "distance")).expect("a number")
        };
        let stands = |view: &PlayerViewBridge| {
            let Value::List(bodies) = view.read_field("state", "scene.entities").expect("the bodies") else {
                panic!("a list of bodies")
            };
            json_safe(&nested_get(&bodies[0], "position")).expect("a place")
        };

        let first = clear_way(&mut view);
        let held = view.hold();
        view.spatial_mutation("state.scene", &step(8.5)).expect("a step");
        view.combat_mut().insert("round".into(), Value::Int(7));
        assert_ne!(clear_way(&mut view), first, "the step counts until it is taken back");
        view.put_back(held);

        assert_eq!(stands(&view), json!([2.5, 2.5, 0.0]));
        assert_eq!(view.combat()["round"], Value::Int(1));
        assert_eq!(clear_way(&mut view), first, "the map answers as it did");
        view.spatial_mutation("state.scene", &step(5.5)).expect("another step from the same place");
        assert_eq!(stands(&view), json!([5.5, 2.5, 0.0]));
    }
}
