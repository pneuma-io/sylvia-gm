//! Sylvia's tool loader in the turn (`agent/_provider_turn_phases.py`): `loader_mechanic_names`,
//! `loader_text_call`, `unwrap_loader_calls`, `refuse_unread_mechanic`, `read_loader_mechanic`
//! and `_reject_loader_call`. The loader serves a ledger-mode request whose route has neither
//! provider nor native deferral (L4b-2); the session's ledger keeps the mechanic names.

use super::state::{ProviderTurnState, ToolCallAssembly};
use super::tool_checks::{instruction, record_fixed_tool_refusal};
use crate::argument_contracts::{argument_contract, selected_schema};
use crate::provider_session::context::ProviderSessionAdapter;
use crate::provider_session::tools::model_tool_schema;
use crate::session_loop::SessionProviderInput;
use crate::tool_loader::{
    compact_arguments, read_result, text_call, unread_refusal, unwrap_mechanic_call, MechanicNames,
    CONTRACT_SCHEMA_KEY, DEFINITIONS_LABEL, MECHANIC_TOOL_NAME,
};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::error::DomainError;

fn domain(error: &DomainError) -> CodedError {
    error.rejection().unwrap_or_else(|| {
        CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
    })
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `_tool_name_of(tool)`: a tool's name, from its `function` object when it has one.
fn tool_name_of(tool: &JsonMap) -> String {
    let source = match tool.get("function") {
        Some(Json::Object(function)) => function,
        _ => tool,
    };
    source.get("name").map_or_else(String::new, sylvia_domain::json_read::python_text)
}

/// `loader_mechanic_names(self, provider_input)`: the session ledger's mechanic names when
/// Sylvia's tool loader serves this request. The session's ledger decides, not the adapter: a
/// catalog with room is sent whole where the loader is only the default (differences row 74).
pub fn loader_mechanic_names(
    adapter: &ProviderSessionAdapter,
    input: &SessionProviderInput,
) -> Option<MechanicNames> {
    if adapter.deferred_tool_list().is_none() || !adapter.ledger_active(input) {
        return None;
    }
    let ledger = adapter.session_ledger(input.session.session_id())?;
    let shared = lock(&ledger);
    shared.ledger.mechanic_names.clone()
}

fn alias_names(state: &ProviderTurnState) -> CodedResult<Vec<String>> {
    Ok(state.locals.aliases.get()?.keys().cloned().collect())
}

/// `loader_text_call(self, state, provider_input, text)`: on the loader, a required round's
/// reply that is one call written as JSON text, as that call. Only a declared tool,
/// `call_mechanic` or an offered mechanic's name counts.
pub fn loader_text_call(
    adapter: &ProviderSessionAdapter,
    state: &ProviderTurnState,
    input: &SessionProviderInput,
    text: &str,
) -> CodedResult<Option<ToolCallAssembly>> {
    let Some(names) = loader_mechanic_names(adapter, input) else { return Ok(None) };
    let Some(ledger) = adapter.session_ledger(input.session.session_id()) else { return Ok(None) };
    let declared: Vec<String> =
        lock(&ledger).ledger.declared_tools.iter().flatten().map(tool_name_of).collect();
    let aliases = alias_names(state)?;
    let mut callable: BTreeSet<String> = declared.into_iter().collect();
    callable.extend(aliases.iter().cloned());
    callable.extend(aliases.iter().map(|alias| names.short(alias)));
    let callable: Vec<&str> = callable.iter().map(String::as_str).collect();
    let Some((name, arguments)) = text_call(text, &callable)? else { return Ok(None) };
    Ok(Some(ToolCallAssembly { call_id: format!("call-{}", adapter.uuid_hex()), name, arguments }))
}

/// One call of `unwrap_loader_calls(...)`: on the loader, a `call_mechanic` call as the mechanic
/// it names, with its arguments; a call whose envelope cannot be read keeps its name (and is
/// refused with what a valid one needs). Another call keeps its name through the short-name
/// aliases. `None` when the loader does not serve this request.
pub fn unwrap_loader_call(
    names: &MechanicNames,
    state: &ProviderTurnState,
    assembly: &ToolCallAssembly,
) -> CodedResult<ToolCallAssembly> {
    let aliases = alias_names(state)?;
    let offered: Vec<&str> = aliases.iter().map(String::as_str).collect();
    let mut assembly = assembly.clone();
    if assembly.name != MECHANIC_TOOL_NAME {
        // A route that lets a model call a mechanic by its short name directly.
        assembly.name = names.alias(&assembly.name, &offered);
        return Ok(assembly);
    }
    if let Some((name, arguments)) = unwrap_mechanic_call(&assembly.arguments)? {
        assembly.name = names.alias(&name, &offered);
        assembly.arguments = arguments;
    }
    Ok(assembly)
}

/// `refuse_unread_mechanic(...)`: on the loader, refuse a call to a mechanic listed without
/// arguments and not yet read. Nothing runs; the refusal carries the definition.
pub fn refuse_unread_mechanic(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    name: &str,
    turn_id: &str,
) -> CodedResult<bool> {
    let Some(names) = loader_mechanic_names(adapter, input) else { return Ok(false) };
    let Some(ledger) = adapter.session_ledger(input.session.session_id()) else { return Ok(false) };
    let tools = state.locals.tools.value()?;
    let tool = {
        let shared = lock(&ledger);
        if !shared.ledger.needs_definition(name).map_err(|error| domain(&error))? {
            return Ok(false);
        }
        shared.ledger.mechanic_tool(name, Some(tools.as_slice()))
    };
    let refusal = unread_refusal(&tool, &names.short(name)).map_err(|error| domain(&error))?;
    let call_id = state.locals.assembly.get()?.call_id.clone();
    state.locals.local_tool_results.get_mut()?.insert(call_id.clone(), refusal);
    state.locals.local_tool_failures.get_mut()?.insert(call_id);
    record_fixed_tool_refusal(adapter, state, input, turn_id, "arguments_unread")?;
    Ok(true)
}

/// `read_loader_mechanic(...)`: on the loader, answer `read_tool_arguments` for an offered
/// mechanic with its definition. A read with a value of a tool that keeps a selected value's
/// inputs behind an argument contract (#65) is left to that contract's reader, unless the
/// mechanic is still unread; its first read also gives the chosen value's own inputs.
pub fn read_loader_mechanic(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<bool> {
    let Some(names) = loader_mechanic_names(adapter, input) else { return Ok(false) };
    let Some(ledger) = adapter.session_ledger(input.session.session_id()) else { return Ok(false) };
    let arguments = state.locals.assembly.get()?.arguments.clone();
    let parameters = match super::tool_checks::load_arguments(&arguments)? {
        Ok(parameters) => parameters,
        Err(_) => return Ok(false),
    };
    let Some(requested) =
        parameters.as_object().and_then(|parameters| parameters.get("tool")).and_then(Json::as_str)
    else {
        return Ok(false);
    };
    let aliases = alias_names(state)?;
    let offered: Vec<&str> = aliases.iter().map(String::as_str).collect();
    let alias = names.alias(sylvia_base::text::strip(requested), &offered);
    let Some(tool) = state.locals.aliases.get()?.get(&alias).cloned() else { return Ok(false) };
    let value = parameters.get("value").cloned().unwrap_or(Json::Null);
    let chosen = value.as_str().is_some_and(|text| !sylvia_base::text::strip(text).is_empty());
    let contract_tool = tool.input_schema.contains_key(CONTRACT_SCHEMA_KEY);
    let tools = state.locals.tools.value()?;
    let definition = {
        let shared = lock(&ledger);
        if tool.category != "mechanic"
            || (contract_tool
                && chosen
                && !shared.ledger.needs_definition(&alias).map_err(|error| domain(&error))?)
        {
            return Ok(false);
        }
        shared.ledger.mechanic_tool(&alias, Some(tools.as_slice()))
    };
    let mut result = read_result(&definition, &names.short(&alias)).map_err(|error| domain(&error))?;
    if contract_tool && chosen {
        // The first read of a contract tool with a choice also gives that choice's own inputs
        // (#65), so the model can call it without a second read.
        let schema = model_tool_schema(&tool, false)?;
        if let Some(contract) = argument_contract(&schema)? {
            if let Some(selected) = selected_schema(&schema, &contract, &value)? {
                let compact = compact_arguments(&selected).map_err(|error| domain(&error))?;
                let earlier =
                    result.get("definition").map_or_else(String::new, sylvia_domain::json_read::python_text);
                let canonical = contract.canonical(&value).unwrap_or("None");
                result.insert(
                    "definition".into(),
                    json!(format!(
                        "{earlier}\n{} {canonical}, inside {}: {compact}",
                        contract.selector, contract.field
                    )),
                );
            }
        }
    }
    result.insert("state_changed".into(), json!(false));
    let call_id = state.locals.assembly.get()?.call_id.clone();
    state.locals.local_tool_results.get_mut()?.insert(call_id, result);
    Ok(true)
}

/// `_reject_loader_call(self, state, names)`: a loader call that cannot run now, with the
/// mechanics and tools that can.
pub fn reject_loader_call(names: &MechanicNames, state: &mut ProviderTurnState) -> CodedResult<()> {
    let aliases = state.locals.aliases.get()?;
    let application: BTreeSet<String> = aliases
        .iter()
        .filter(|(_, tool)| tool.category != "mechanic")
        .map(|(alias, _)| alias.clone())
        .collect();
    // `sorted(...)` of a generator: every short name, in code-point order.
    let mut mechanics: Vec<String> = aliases
        .keys()
        .filter(|alias| !application.contains(*alias))
        .map(|alias| names.short(alias))
        .collect();
    mechanics.sort();
    let requested = state.locals.assembly.get()?.name.clone();
    let invalid = requested == MECHANIC_TOOL_NAME;
    let text = instruction(if invalid { "loader_call_invalid" } else { "loader_call_unavailable" })
        .replace("{MECHANIC_TOOL_NAME}", MECHANIC_TOOL_NAME)
        .replace("{DEFINITIONS_LABEL}", DEFINITIONS_LABEL);
    let mut result = JsonMap::new();
    result.insert("status".into(), json!("rejected"));
    result.insert(
        "code".into(),
        json!(if invalid { "mechanic_call_invalid" } else { "unavailable_catalog_tool" }),
    );
    result.insert("state_changed".into(), json!(false));
    result.insert("requested_provider_tool_name".into(), json!(names.short(&requested)));
    result.insert("mechanics_usable_now".into(), json!(mechanics));
    result.insert("tools_callable_now".into(), json!(application));
    result.insert("instruction".into(), json!(text));
    let call_id = state.locals.assembly.get()?.call_id.clone();
    state.locals.local_tool_results.get_mut()?.insert(call_id, result);
    Ok(())
}
