//! The rules about what a package's tools cost: its counted `resources` and each tool's `spends`.
//!
//! The engine spends, refills and refreshes a declared resource and states its cost, so these
//! rules hold the declarations to what the engine can do: each resource is a declared integer
//! field of a declared kind, each payment's holder and amount are inputs the tool has, and no
//! tool writes a resource's field except through the engine or as one of the tools the resource
//! says may give it back. Nothing here names a ruleset, a tool or a resource.

use super::rules::{finding, runtime_tool};
use super::PACKAGE_RECORD_PATH;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::BTreeMap;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parse_expression;
use sylvia_engine::ruleset::resources::{
    self, Amount, Payment, Resource, ENTITY_ROOT, SECTION, SPENDS, TURN_START,
};
use sylvia_engine::ruleset::state_draft::Access;
use sylvia_engine::ruleset::state_kinds::{writes_to, Declarations, Root, COMBAT_KIND, STATE_KIND};

const RESOURCE_INVALID: &str = "resource_invalid";
const RESOURCE_UNKNOWN: &str = "spends_resource_unknown";
const SPENDS_INVALID: &str = "spends_invalid";
const WRITTEN_OUTSIDE: &str = "resource_written_outside_spends";
const COST_HINT: &str = "control_cost_hint";

/// The schema key of an input the engine measures before the tool runs (a distance, a sight line).
const MEASURED_FACT: &str = "x-sylvia-gm-fact";

/// The findings about the package's resources, its tools' costs, the writes to a resource's
/// field and its controls' cost hints.
pub(super) fn resources(
    id: &str,
    manifest: &PackageManifest,
    raw: &Data,
    declarations: Option<&Declarations>,
    writes: &[(String, Access)],
    runtime: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let declared = resources::declared(raw).unwrap_or_default();
    let check = Check { id, declared: &declared, declarations, writes, runtime };
    let mut found = Vec::new();
    for (name, resource) in &declared {
        found.extend(check.resource(name, resource));
    }
    for (tool, definition) in runtime {
        found.extend(check.spends(manifest, tool, definition));
    }
    found.extend(check.written_outside());
    if !declared.is_empty() {
        found.extend(cost_hints(id, manifest));
    }
    found
}

struct Check<'a> {
    id: &'a str,
    declared: &'a BTreeMap<String, Resource>,
    declarations: Option<&'a Declarations>,
    writes: &'a [(String, Access)],
    runtime: &'a [(String, &'a Data)],
}

impl Check<'_> {
    fn finding(&self, code: &str, path: String, message: String, guidance: &str) -> RulesetDiagnostic {
        finding(code, self.id, PACKAGE_RUNTIME_PATH, Some(path), message, guidance)
    }

    /// Whether a resource's holder kind is one the engine can hold it on: a declared entity kind.
    /// When it isn't, that is the resource's one finding, not also each spend's and give-back's.
    fn holder_known(&self, resource: &Resource) -> bool {
        ![STATE_KIND, COMBAT_KIND].contains(&resource.kind.as_str())
            && self.declarations.is_some_and(|declarations| declarations.kinds.contains_key(&resource.kind))
    }

    fn invalid(&self, path: String, message: String, guidance: &str) -> RulesetDiagnostic {
        self.finding(RESOURCE_INVALID, path, message, guidance)
    }

    /// One resource's declaration against the kinds, the other resources and the tools.
    fn resource(&self, name: &str, resource: &Resource) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.{name}");
        let mut found = Vec::new();
        if [STATE_KIND, COMBAT_KIND].contains(&resource.kind.as_str()) {
            found.push(self.invalid(
                format!("{at}.kind"),
                format!("resource '{name}' is held by '{}': a resource shared by a party or side can't be declared yet", resource.kind),
                "Hold the resource on the entity of the character who spends it.",
            ));
            return found;
        }
        match self.declarations {
            None => found.push(self.invalid(
                format!("{at}.kind"),
                format!(
                    "resource '{name}' names kind '{}', and the runtime declares no state_kinds",
                    resource.kind
                ),
                "Declare the kind and the resource's field under state_kinds.",
            )),
            Some(declarations) if !declarations.kinds.contains_key(&resource.kind) => {
                found.push(self.invalid(
                    format!("{at}.kind"),
                    format!(
                        "resource '{name}' names kind '{}', which state_kinds doesn't declare",
                        resource.kind
                    ),
                    "Declare the kind under state_kinds, or correct its name.",
                ))
            }
            Some(declarations) => found.extend(self.field(name, resource, declarations, &at)),
        }
        if let Some(refresh) = &resource.refresh {
            if refresh.at != TURN_START {
                found.push(self.invalid(
                    format!("{at}.refresh.at"),
                    format!(
                        "resource '{name}' is refreshed at '{}': only the holder's own turn start ({TURN_START}) \
                         can be declared yet",
                        refresh.at
                    ),
                    "Refresh it at turn_start, or have a tool in granted_by give it back.",
                ));
            }
            found.extend(self.expression(
                name,
                resource,
                &refresh.to,
                &format!("{at}.refresh.to"),
                "refresh",
            ));
        }
        if let Some(refill) = &resource.refill {
            let from = self.declared.get(&refill.from);
            let problem = match from {
                None => Some(format!("is refilled from '{}', which isn't a declared resource", refill.from)),
                Some(_) if refill.from == name => Some("is refilled from itself".to_owned()),
                Some(from) if from.refill.is_some() => Some(format!(
                    "is refilled from '{}', which is itself refilled: a refill that chains can't be declared yet",
                    refill.from
                )),
                Some(from) if from.kind != resource.kind => Some(format!(
                    "is refilled from '{}', which a character of another kind holds",
                    refill.from
                )),
                Some(from) if from.keyed || resource.keyed => {
                    Some("is refilled with a keyed resource on one side, which has no one count to refill".to_owned())
                }
                Some(_) => None,
            };
            if let Some(problem) = problem {
                found.push(self.invalid(
                    format!("{at}.refill.from"),
                    format!("resource '{name}' {problem}"),
                    "Refill from another unkeyed resource of the same holder that isn't refilled itself.",
                ));
            }
            found.extend(self.expression(
                name,
                resource,
                &refill.gives,
                &format!("{at}.refill.gives"),
                "refill",
            ));
        }
        let field = resource.path();
        for (index, tool) in resource.granted_by.iter().enumerate() {
            let writes = self.writes.iter().any(|(kind, access)| {
                kind == &resource.kind && &access.tool == tool && writes_to(access, &field)
            });
            let message = if runtime_tool(self.runtime, tool).is_none() {
                format!("resource '{name}' is given back by '{tool}', which isn't a tool")
            } else if !writes && self.holder_known(resource) {
                format!(
                    "resource '{name}' is given back by '{tool}', which doesn't write '{}'",
                    resource.field
                )
            } else {
                continue;
            };
            found.push(self.invalid(
                format!("{at}.granted_by[{index}]"),
                message,
                "List only the tools whose effects give the resource back.",
            ));
        }
        found
    }

    /// The resource's field: declared in its kind as an integer, or a map of integers when keyed.
    fn field(
        &self,
        name: &str,
        resource: &Resource,
        declarations: &Declarations,
        at: &str,
    ) -> Option<RulesetDiagnostic> {
        let integer =
            |types: &std::collections::BTreeSet<String>| types.len() == 1 && types.contains("integer");
        let (fits, wanted) = match declarations.field(&resource.kind, &resource.path()) {
            None => (false, "declared"),
            Some(shape) if resource.keyed => (
                matches!(&shape.others, sylvia_engine::ruleset::state_kinds::Others::Values(values) if integer(&values.types))
                    && shape.properties.is_empty(),
                "a map of integers (additionalProperties: {type: integer})",
            ),
            Some(shape) => (integer(&shape.types), "an integer (type: integer)"),
        };
        (!fits).then(|| {
            self.invalid(
                format!("{at}.field"),
                format!(
                    "resource '{name}' is held in '{}' of kind '{}', which must be {wanted}",
                    resource.field, resource.kind
                ),
                "Declare the field in the kind with that type, or correct the name.",
            )
        })
    }

    /// A refresh's or refill's count: a number, or an expression over the holder's entity.
    fn expression(
        &self,
        name: &str,
        resource: &Resource,
        amount: &Amount,
        at: &str,
        what: &str,
    ) -> Vec<RulesetDiagnostic> {
        let Amount::Text(text) = amount else { return Vec::new() };
        if parse_expression(text).is_err() {
            return vec![self.invalid(
                at.to_owned(),
                format!("resource '{name}': its {what} count {text:?} doesn't parse"),
                "Write a number, or an expression over the holder's entity.",
            )];
        }
        let Some(declarations) = self.declarations else { return Vec::new() };
        let scope = BTreeMap::from([(ENTITY_ROOT, Root::Kind(resource.kind.clone()))]);
        let (fields, outside) = declarations.reads(text, at, &scope);
        let mut found: Vec<RulesetDiagnostic> = outside
            .into_iter()
            .map(|root| {
                self.invalid(
                    at.to_owned(),
                    format!("resource '{name}': its {what} count {text:?} reads '{root}', which it can't: it reads only {ENTITY_ROOT}"),
                    "Read the count from the holder's entity, or write a number.",
                )
            })
            .collect();
        found.extend(fields.into_iter().map(|field| {
            self.finding(
                field.code,
                field.path,
                field.message,
                "Declare the field in its kind, or correct the name.",
            )
        }));
        found
    }

    /// One tool's `spends`, against the resources and the tool's own inputs.
    fn spends(&self, manifest: &PackageManifest, tool: &str, definition: &Data) -> Vec<RulesetDiagnostic> {
        let Some(spends) = resources::spends(definition) else { return Vec::new() };
        let facts = measured_facts(manifest, tool);
        let mut found = Vec::new();
        for (index, spend) in spends.iter().enumerate() {
            let alternatives = matches!(spend, resources::Spend::OneOf { .. });
            for (choice, payment) in spend.payments().iter().enumerate() {
                let at = if alternatives {
                    format!("$.tools.{tool}.{SPENDS}[{index}].one_of[{choice}]")
                } else {
                    format!("$.tools.{tool}.{SPENDS}[{index}]")
                };
                found.extend(self.payment(tool, definition, payment, &facts, &at));
            }
        }
        found
    }

    fn payment(
        &self,
        tool: &str,
        definition: &Data,
        payment: &Payment,
        facts: &[String],
        at: &str,
    ) -> Vec<RulesetDiagnostic> {
        let Some(resource) = self.declared.get(&payment.resource) else {
            return vec![self.finding(
                RESOURCE_UNKNOWN,
                format!("{at}.resource"),
                format!("tool '{tool}' spends '{}', which isn't a declared resource", payment.resource),
                "Declare the resource under resources, or correct its name.",
            )];
        };
        let invalid = |path: &str, message: String, guidance: &str| {
            self.finding(
                SPENDS_INVALID,
                format!("{at}.{path}"),
                format!("tool '{tool}': {message}"),
                guidance,
            )
        };
        let mut found = Vec::new();
        match parameter(definition, &payment.holder) {
            None => found.push(invalid(
                "holder",
                format!("the holder '{}' isn't an input of the tool", payment.holder),
                "Name the tool input that holds the resource.",
            )),
            Some(holder)
                if self.holder_known(resource)
                    && text(holder.get_str("kind")) != Some(resource.kind.as_str()) =>
            {
                found
                .push(invalid(
                "holder",
                format!(
                    "the holder '{}' isn't an entity of kind '{}', which holds '{}'",
                    payment.holder, resource.kind, payment.resource
                ),
                "Give the input resolve: entity and the resource's kind, or name the input that holds it.",
            ));
            }
            Some(_) => {}
        }
        match &payment.amount {
            Amount::Number(number) if *number < 1 => found.push(invalid(
                "amount",
                format!("the amount {number} isn't a positive number"),
                "Spend a positive number, or name an integer input.",
            )),
            Amount::Number(_) => {}
            Amount::Text(name) => {
                let input = parameter(definition, name)
                    .is_some_and(|input| text(input.get_str("type")) == Some("integer"));
                if !input && !facts.contains(name) {
                    found.push(invalid(
                        "amount",
                        format!("the amount '{name}' is no integer input or integer measured fact of the tool"),
                        "Spend a positive number, or name an integer input or measured fact the tool declares.",
                    ));
                }
            }
        }
        match (&payment.key, resource.keyed) {
            (None, true) => found.push(invalid(
                "resource",
                format!("'{}' is keyed, and the spend names no key", payment.resource),
                "Add key: the tool input that picks which count is spent.",
            )),
            (Some(key), true) if parameter(definition, key).is_none() => found.push(invalid(
                "key",
                format!("the key '{key}' isn't an input of the tool"),
                "Name the tool input that picks which count is spent.",
            )),
            (Some(_), false) => found.push(invalid(
                "key",
                format!("'{}' has one count, and the spend names a key", payment.resource),
                "Remove key, or declare the resource keyed.",
            )),
            _ => {}
        }
        found
    }

    /// Every write to a resource's field by a tool the resource doesn't name in `granted_by`.
    fn written_outside(&self) -> Vec<RulesetDiagnostic> {
        let mut found = Vec::new();
        for (name, resource) in self.declared {
            let field = resource.path();
            for (kind, access) in self.writes {
                let overlaps = writes_to(access, &field) || access.field.starts_with(&field);
                if kind != &resource.kind || !overlaps || resource.granted_by.contains(&access.tool) {
                    continue;
                }
                found.push(self.finding(
                    WRITTEN_OUTSIDE,
                    access.path.clone(),
                    format!(
                        "tool '{}' writes '{}', the field of resource '{name}': only the engine spends and refreshes it",
                        access.tool, resource.field
                    ),
                    "Declare the cost in the tool's spends; a tool that gives the resource back goes in its granted_by.",
                ));
            }
        }
        found
    }
}

/// A tool input of the runtime tool, by name.
fn parameter<'a>(definition: &'a Data, name: &str) -> Option<&'a Data> {
    let Some(Data::List(parameters)) = definition.get_str("parameters") else { return None };
    parameters.iter().find(|parameter| text(parameter.get_str("name")) == Some(name))
}

/// The integer inputs the engine measures for the tool before it runs.
fn measured_facts(manifest: &PackageManifest, tool: &str) -> Vec<String> {
    let Some(declaration) = manifest.tools.iter().find(|declaration| declaration.name == tool) else {
        return Vec::new();
    };
    let properties = declaration.input_schema.get("properties").and_then(Json::as_object);
    properties
        .into_iter()
        .flatten()
        .filter(|(_, property)| {
            property.get(MEASURED_FACT).is_some_and(|fact| !fact.is_null())
                && property.get("type").and_then(Json::as_str) == Some("integer")
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Each control that still states its own cost, in a package whose tools' `spends` give it.
fn cost_hints(id: &str, manifest: &PackageManifest) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (surface_index, surface) in manifest.ui_surfaces.iter().enumerate() {
        for (action_index, action) in surface.actions.iter().enumerate() {
            if action.contains_key("cost") {
                found.push(finding(
                    COST_HINT,
                    id,
                    PACKAGE_RECORD_PATH,
                    Some(format!("$.ui_surfaces[{surface_index}].actions[{action_index}].cost")),
                    format!(
                        "control '{}' states its own cost, and the package declares resources",
                        action.get("id").and_then(Json::as_str).unwrap_or_default()
                    ),
                    "Remove cost: its tool's spends gives the cost, and the engine states it.",
                ));
            }
        }
    }
    found
}

fn text(value: Option<&Data>) -> Option<&str> {
    match value {
        Some(Data::Str(text)) => Some(text),
        _ => None,
    }
}
