//! What a fight's file reads, checked against the state its Ruleset declares (`state_kinds`). A field
//! the rules don't keep reads as empty in play, so a rule that asks for it never applies and nothing
//! says why: the enemy just ends its turn.

use crate::fight::{name_in, Fight, Test};
use serde_json::json;
use sylvia_base::Json;
use sylvia_engine::ruleset::state_draft::ELEMENT;
use sylvia_engine::ruleset::state_kinds::{
    Declarations, COMBAT_KIND, FIELD_TYPE_UNDECLARED, FIELD_UNDECLARED, STATE_KIND, VALUE_OUTSIDE_LIMITS,
};

/// Every creature's state, by id.
const ENTITIES: &str = "entities";

/// Where in the declared state a name reads: a field of any of these kinds.
struct Place<'a> {
    kinds: Vec<&'a str>,
    field: Vec<String>,
}

/// What is wrong with what `fight` reads, for rules that keep what `declared` says: a field they don't
/// keep, or a comparison that no value they allow there could meet.
pub(crate) fn problems(fight: &Fight, declared: &Declarations) -> Vec<String> {
    let mut found = Vec::new();
    for (name, path) in &fight.names {
        match place(fight, path, declared) {
            Ok(Some(place)) => found.extend(
                misfit(declared, &place, &Json::Null, &[FIELD_UNDECLARED])
                    .map(|why| format!("{{{name}}}: {why}")),
            ),
            Ok(None) => {}
            Err(why) => found.push(format!("{{{name}}}: {why}")),
        }
    }
    let rules = fight.turns.iter().map(|rule| (rule.about.as_str(), &rule.when));
    let endings = fight.endings.iter().map(|ending| (ending.name.as_str(), &ending.when));
    for (about, tests) in rules.chain(endings) {
        for test in tests {
            let Some(name) = test.value.as_str().and_then(name_in) else { continue };
            let Some(path) = fight.names.get(name) else { continue };
            let Ok(Some(place)) = place(fight, path, declared) else { continue };
            found.extend(
                compared(test)
                    .iter()
                    .filter_map(|(value, codes)| misfit(declared, &place, value, codes))
                    .map(|why| format!("\"{about}\" compares {{{name}}} with a value it never has: {why}")),
            );
        }
    }
    found
}

/// The values a test compares with, and the findings that mean it can never meet one. A null stands
/// for a field that isn't there, and a name's value isn't known here.
fn compared(test: &Test) -> Vec<(Json, &'static [&'static str])> {
    let written =
        |value: &Json| !value.is_null() && value.as_str().is_none_or(|text| name_in(text).is_none());
    let mut values: Vec<(Json, &'static [&'static str])> = [&test.is, &test.is_not]
        .into_iter()
        .flatten()
        .filter(|value| written(value))
        .map(|value| (value.clone(), &[FIELD_TYPE_UNDECLARED, VALUE_OUTSIDE_LIMITS] as &[_]))
        .collect();
    if test.at_most.is_some() || test.above.is_some() {
        values.push((json!(0), &[FIELD_TYPE_UNDECLARED]));
    }
    values
}

/// Where `path` reads. `None` when it is a part of the state this fight gave itself, or all of a
/// creature's.
fn place<'a>(fight: &Fight, path: &[Json], declared: &'a Declarations) -> Result<Option<Place<'a>>, String> {
    let root = path.first().and_then(Json::as_str).unwrap_or_default();
    let (kinds, rest) = match root {
        COMBAT_KIND | STATE_KIND => (vec![root_kind(root)], &path[1..]),
        ENTITIES => {
            let creatures = declared.kinds.keys().map(String::as_str);
            let creatures = creatures.filter(|kind| ![COMBAT_KIND, STATE_KIND].contains(kind)).collect();
            (creatures, path.get(2..).unwrap_or_default())
        }
        _ if fight.state.iter().any(|entry| entry.key == root) => return Ok(None),
        _ => return Err(format!("the rules keep no '{root}'")),
    };
    let field: Vec<String> = rest
        .iter()
        .map(|step| match step.as_str() {
            Some(key) if name_in(key).is_none() => key.to_owned(),
            // An element: by its number, by its fields, or by an id read from the state.
            _ => ELEMENT.to_owned(),
        })
        .collect();
    Ok((!field.is_empty()).then_some(Place { kinds, field }))
}

fn root_kind(root: &str) -> &'static str {
    if root == COMBAT_KIND {
        COMBAT_KIND
    } else {
        STATE_KIND
    }
}

/// Why `value` doesn't fit there, when it fits none of the kinds that keep the field.
fn misfit(declared: &Declarations, place: &Place, value: &Json, codes: &[&str]) -> Option<String> {
    let mut why = None;
    for kind in &place.kinds {
        let found = declared.validate(kind, &place.field, value);
        if let Some(finding) = found.iter().find(|finding| codes.contains(&finding.code)) {
            why.get_or_insert_with(|| finding.message.clone());
        } else if !found.iter().any(|finding| finding.code == FIELD_UNDECLARED) {
            return None;
        }
    }
    why
}

#[cfg(test)]
mod tests {
    use super::problems;
    use crate::fight::Fight;
    use serde_json::json;
    use sylvia_base::Json;
    use sylvia_engine::ruleset::state_draft::Declared;
    use sylvia_engine::ruleset::state_kinds::Declarations;

    const KINDS: &str = "
state_kinds:
  combat: {type: object, properties: {phase: {type: string, enum: [open, closed]}}}
  state: {type: object, properties: {queue: {type: array, items: {}}}}
  creature: {type: object, properties: {steps: {type: [number, 'null']}, ready: {type: integer}, marks: {}}}
  post: {type: object, properties: {paint: {type: string}}}
";

    /// What is wrong with a fight that has one name, read from `path` and compared as `test` says.
    fn wrong(path: Json, test: Json) -> Vec<String> {
        let mut test = test;
        test["value"] = json!("{it}");
        let fight = json!({
            "format": 1, "title": "A test", "package": "made.up", "picture": {"file": "", "shows": ""},
            "dice": 1, "opening": "", "closings": ["a", "b"], "characters": [], "setup": [], "endings": [],
            "state": [{"key": "weather", "value": {"rain": true}}],
            "names": {"it": path, "whose": ["combat", "current_actor"]},
            "turns": [{"about": "strikes", "when": [test], "tool": "strike"}]
        });
        let fight = Fight::read(fight.to_string().as_bytes()).unwrap();
        let kinds = sylvia_base::yaml::safe_load(KINDS).unwrap().to_data().unwrap().unwrap();
        problems(&fight, &Declarations::read(&kinds, &Declared::default()).unwrap())
    }

    #[test]
    fn a_place_the_rules_keep_can_be_read() {
        for (path, test) in [
            (json!(["combat", "phase"]), json!({"is": "open"})),
            (json!(["combat", "current_actor"]), json!({"is_not": null})),
            (json!(["state", "queue", 0]), json!({"is_not": null})),
            (json!(["entities", "{whose}", "steps"]), json!({"above": 0})),
            (json!(["entities", "fox", "hp"]), json!({"at_most": 0})),
            (json!(["entities", "fox", "marks", {"id": "a"}, "size"]), json!({"above": 0})),
            (json!(["entities", "gate", "paint"]), json!({"is": "{whose}"})),
            (json!(["weather", "rain"]), json!({"is": true})),
        ] {
            assert_eq!(wrong(path.clone(), test), [""; 0], "{path}");
        }
    }

    #[test]
    fn a_place_the_rules_do_not_keep_is_named() {
        for (path, said) in [
            (json!(["combat", "steps"]), "Kind 'combat' doesn't declare 'steps'"),
            (json!(["entities", "{whose}", "action"]), "doesn't declare 'action'"),
            (json!(["state", "line", 0]), "Kind 'state' doesn't declare 'line.*'"),
            (json!(["tides", "high"]), "the rules keep no 'tides'"),
        ] {
            let found = wrong(path.clone(), json!({"is": 1}));
            assert!(found[0].starts_with("{it}: ") && found[0].contains(said), "{path}: {found:?}");
        }
    }

    #[test]
    fn a_comparison_nothing_there_could_meet_is_named() {
        let ready = json!(["entities", "{whose}", "ready"]);
        assert!(wrong(ready.clone(), json!({"is": true}))[0].contains("\"strikes\" compares {it}"));
        assert_eq!(wrong(ready, json!({"is_not": 0})), [""; 0]);
        assert_eq!(wrong(json!(["combat", "phase"]), json!({"is": "over"})).len(), 1);
        assert_eq!(wrong(json!(["combat", "phase"]), json!({"above": 2})).len(), 1);
    }
}
