//! What a Ruleset's tools run with: its tools, settings, definitions and procedures ([`PackageHost`]), and the
//! inputs a tool takes from the campaign or from its own defaults ([`runtime_parameters`]). Actions and the
//! building of characters both run on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use sylvia_base::yaml::Data;
use sylvia_engine::exec::bridge::{mutable_json, nested_get};
use sylvia_engine::exec::context::deep_copy;
use sylvia_engine::exec::moments::Features;
use sylvia_engine::exec::procedures::ExecProcedure;
use sylvia_engine::exec::spending::Ledger;
use sylvia_engine::exec::{ExecError, ExecTool, StateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::ruleset::expression_names::{step_names, tool_names};
use sylvia_engine::ruleset::runtime_tables::RuntimeTables;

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

    /// One host per parsed runtime, kept while anything keeps the runtime. The host is immutable, so
    /// sharing it cannot change a result.
    pub(crate) fn shared(runtime: &Arc<RuntimeTables>) -> Arc<Self> {
        let mut entries = prepared_hosts();
        // A dead runtime's address isn't used again while its `Weak` is here, so no other matches it.
        if let Some((_, host)) = entries.iter().find(|(known, _)| known.as_ptr() == Arc::as_ptr(runtime)) {
            return host.clone();
        }
        let gone = without_runtime(&mut entries);
        let host = Arc::new(Self::new(runtime));
        entries.push((Arc::downgrade(runtime), host.clone()));
        drop(entries);
        drop(gone);
        host
    }

    /// Let go of the hosts whose runtime nothing keeps any more.
    pub(crate) fn let_go_of_unused() {
        let gone = without_runtime(&mut prepared_hosts());
        drop(gone);
    }

    /// How many hosts are kept (for tests).
    pub(crate) fn kept() -> usize {
        prepared_hosts().len()
    }
}

type PreparedHosts = Vec<(Weak<RuntimeTables>, Arc<PackageHost>)>;

fn prepared_hosts() -> std::sync::MutexGuard<'static, PreparedHosts> {
    static HOSTS: Mutex<PreparedHosts> = Mutex::new(Vec::new());
    HOSTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Take the hosts out whose runtime is gone; the caller frees them once the lock is let go.
fn without_runtime(entries: &mut PreparedHosts) -> PreparedHosts {
    entries.extract_if(.., |(runtime, _)| runtime.strong_count() == 0).collect()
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
