//! Writing what features' uses need, cost and do (`character_features`, `use`) into the one tool
//! that uses them, when a Ruleset is read.
//!
//! ```yaml
//! character_features:
//!   uses: {tool: use_knack, holder: courier, feature: knack}
//!   features:
//!     flare:
//!       label: Flare
//!       held_by: {trade: lampwright, level: 2}
//!       use:
//!         needs: {condition: state.dark, reason: It isn't dark yet.}
//!         spends: [{resource: oil, amount: 1}]
//!         steps: [{log: {message: The street lights up.}}]
//! ```
//!
//! reads as if the author had written in `use_knack`:
//!
//! ```yaml
//! pre_conditions:
//! - {condition: knack != 'flare' or (state.dark), error: It isn't dark yet., reason: It isn't dark yet.}
//! spends:
//! - {resource: oil, amount: 1, holder: courier, when: knack == 'flare'}
//! effects:
//! - {condition: knack == 'flare', on_true: [{log: {message: The street lights up.}}]}
//! ```
//!
//! A use's `picks`, and what it takes from the panel (`chosen`), become a condition each: the input
//! is given when this feature is the one used.
//!
//! So a use is checked, paid, refused and validated as any other tool's run, and every rule about
//! tools holds for it. Who holds the feature and how often it was used are the engine's
//! (`exec/feature_use.rs`). An author's own conditions, cost and effects of the tool come first.

use super::character_features::{self, SECTION};
use sylvia_base::yaml::Data;

/// The player's words for a use whose pick is missing. The panel asks for it before it sends one.
const PICK_FIRST: &str = "Make your pick first.";

/// Where each part written into the tool came from: its path in the tool, and the author's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origins(Vec<(String, String)>);

impl Origins {
    /// `text` with a path of the tool the author never wrote given as the one they did.
    pub fn restored(&self, text: &str) -> String {
        for (written, authored) in &self.0 {
            if let Some(at) = text.find(written.as_str()) {
                let rest = &text[at + written.len()..];
                // `effects[1]` is no part of `effects[12]`: a written path ends in a bracket.
                return format!("{}{authored}{rest}", &text[..at]);
            }
        }
        text.to_owned()
    }

    fn add(&mut self, written: String, authored: String) {
        self.0.push((written, authored));
    }
}

fn text(value: impl Into<String>) -> Data {
    Data::Str(value.into())
}

/// The mapping's value at `key`, for writing.
fn at<'a>(map: &'a mut Data, key: &str) -> Option<&'a mut Data> {
    let Data::Dict(pairs) = map else { return None };
    pairs.iter_mut().find(|(name, _)| matches!(name, Data::Str(name) if name == key)).map(|(_, value)| value)
}

fn set(map: &mut Data, key: &str, value: Data) {
    if let Some(held) = at(map, key) {
        *held = value;
    } else if let Data::Dict(pairs) = map {
        pairs.push((text(key), value));
    }
}

/// The items of a value written on its own or as a list.
fn items(value: Option<&Data>) -> Vec<Data> {
    match value {
        None | Some(Data::None) => Vec::new(),
        Some(Data::List(items)) => items.clone(),
        Some(one) => vec![one.clone()],
    }
}

/// Writes each feature's `use` into the tool the section names. A section that names no tool, or
/// one that doesn't exist, writes nothing, and neither does a feature that can't be read: the
/// Ruleset check reports them.
pub fn expand(ruleset: &mut Data) -> Origins {
    let mut origins = Origins::default();
    let Some(section) = ruleset.get_str(SECTION).cloned() else { return origins };
    let Ok(declared) = character_features::read(&section) else { return origins };
    let Some(uses) = &declared.uses else { return origins };
    let Some(Data::Dict(features)) = section.get_str("features") else { return origins };
    let Some(tool) = at(ruleset, "tools").and_then(|tools| at(tools, &uses.tool)) else { return origins };
    let [mut conditions, mut spends, mut effects] =
        ["pre_conditions", "spends", "effects"].map(|key| items(tool.get_str(key)));
    let written = |key: &str, index: usize| format!("tools.{}.{key}[{index}]", uses.tool);
    let mut pays = tool.get_str("spends").is_some();
    for (name, feature) in features {
        let (Data::Str(name), Some(used)) = (name, feature.get_str("use")) else { continue };
        if !declared.features.contains_key(&**name) {
            continue;
        }
        let authored = |key: &str| format!("{SECTION}.features.{name}.use.{key}");
        let (chosen, other) =
            (format!("{} == '{name}'", uses.feature), format!("{} != '{name}'", uses.feature));
        let picked: Vec<&str> = ["picks", "chosen"]
            .iter()
            .filter_map(|key| used.get_str(key))
            .filter_map(|inputs| if let Data::Dict(inputs) = inputs { Some(inputs) } else { None })
            .flatten()
            .filter_map(|(input, _)| if let Data::Str(input) = input { Some(&**input) } else { None })
            .collect();
        let needs = items(used.get_str("needs"));
        let several = needs.len() > 1;
        // What must be true whatever is picked is said first: there may be nothing to pick because of it.
        let (mut first, mut then) = (Vec::new(), Vec::new());
        for (index, mut need) in needs.into_iter().enumerate() {
            let condition = need.get_str("condition").map(super::data_ops::to_str).unwrap_or_default();
            let mut words = condition.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
            let list = if words.any(|word| picked.contains(&word)) { &mut then } else { &mut first };
            set(&mut need, "condition", text(format!("{other} or ({condition})")));
            if need.get_str("error").is_none() {
                if let Some(reason) = need.get_str("reason").cloned() {
                    set(&mut need, "error", reason);
                }
            }
            let at = if several { format!("{}[{index}]", authored("needs")) } else { authored("needs") };
            list.push((at, need));
        }
        for (at, need) in first {
            origins.add(written("pre_conditions", conditions.len()), at);
            conditions.push(need);
        }
        // A pick is asked of whoever uses this feature, and of nobody who uses another.
        if let Some(Data::Dict(picks)) = used.get_str("picks") {
            for (input, _) in picks {
                let Data::Str(input) = input else { continue };
                origins.add(written("pre_conditions", conditions.len()), authored(&format!("picks.{input}")));
                conditions.push(Data::Dict(vec![
                    (text("condition"), text(format!("{other} or {input} != null"))),
                    (text("error"), text(format!("'{name}' needs {input}."))),
                    (text("reason"), text(PICK_FIRST)),
                ]));
            }
        }
        if let Some(Data::Dict(chosen)) = used.get_str("chosen") {
            for (input, words) in chosen {
                let Data::Str(input) = input else { continue };
                origins
                    .add(written("pre_conditions", conditions.len()), authored(&format!("chosen.{input}")));
                conditions.push(Data::Dict(vec![
                    (text("condition"), text(format!("{other} or {input} != null"))),
                    (text("error"), text(format!("'{name}' needs {input}."))),
                    (text("reason"), words.clone()),
                ]));
            }
        }
        for (at, need) in then {
            origins.add(written("pre_conditions", conditions.len()), at);
            conditions.push(need);
        }
        for (index, mut cost) in items(used.get_str("spends")).into_iter().enumerate() {
            match at(&mut cost, "one_of") {
                Some(Data::List(payments)) => {
                    payments.iter_mut().for_each(|payment| pay(payment, &uses.holder, &chosen));
                }
                _ => pay(&mut cost, &uses.holder, &chosen),
            }
            origins.add(written("spends", spends.len()), format!("{}[{index}]", authored("spends")));
            spends.push(cost);
            pays = true;
        }
        let steps = items(used.get_str("steps"));
        if !steps.is_empty() {
            let at = written("effects", effects.len());
            // Both ways the checks write a branch's path.
            for branch in [".on_true", ".condition.on_true"] {
                origins.add(format!("{at}{branch}"), authored("steps"));
            }
            origins.add(at, authored("steps"));
            effects.push(Data::Dict(vec![
                (text("condition"), text(chosen)),
                (text("on_true"), Data::List(steps)),
            ]));
        }
    }
    set(tool, "pre_conditions", Data::List(conditions));
    if pays {
        set(tool, "spends", Data::List(spends));
    }
    set(tool, "effects", Data::List(effects));
    origins
}

/// One payment, paid by the holder when this feature is the one used.
fn pay(payment: &mut Data, holder: &str, chosen: &str) {
    if payment.get_str("holder").is_none() {
        set(payment, "holder", text(holder));
    }
    let when = match payment.get_str("when") {
        None | Some(Data::None) => chosen.to_owned(),
        Some(when) => format!("{chosen} and ({})", super::data_ops::to_str(when)),
    };
    set(payment, "when", text(when));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    const RUNTIME: &str = "
character_features:
  kind: courier
  sources: {trade: {from: actor.data.trades, id: row.id}}
  moments: {errand_roll: {changes: {bonus: sum}}}
  uses: {tool: use_knack, holder: courier, feature: knack}
  features:
    night_eyes:
      label: Night Eyes
      held_by: {trade: lampwright}
      answers: {at: errand_roll, changes: {bonus: 1}}
    flare:
      label: Flare
      held_by: {trade: lampwright}
      use:
        needs: {condition: state.dark or state.fog, reason: It isn't dark yet., opens: between_levels}
        spends:
        - {resource: oil, amount: 1}
        - one_of: [{resource: breath, amount: 1}, {resource: nerve, amount: 1, when: state.dark}]
        steps: [{log: {message: Light!}}, {log: {message: More light!}}]
tools:
  use_knack:
    pre_conditions: [courier.awake]
    effects: [{log: {message: A knack.}}]
";

    #[test]
    fn a_use_is_written_into_the_tool_that_uses_features() {
        let mut ruleset = data(RUNTIME);
        let origins = expand(&mut ruleset);
        let wanted = data(
            "
pre_conditions:
- courier.awake
- {condition: \"knack != 'flare' or (state.dark or state.fog)\", reason: It isn't dark yet., opens: between_levels, error: It isn't dark yet.}
effects:
- {log: {message: A knack.}}
- condition: knack == 'flare'
  on_true: [{log: {message: Light!}}, {log: {message: More light!}}]
spends:
- {resource: oil, amount: 1, holder: courier, when: knack == 'flare'}
- one_of:
  - {resource: breath, amount: 1, holder: courier, when: knack == 'flare'}
  - {resource: nerve, amount: 1, when: knack == 'flare' and (state.dark), holder: courier}
",
        );
        let tool = ruleset.get_str("tools").and_then(|tools| tools.get_str("use_knack")).expect("the tool");
        for key in ["pre_conditions", "effects", "spends"] {
            assert_eq!(json(tool.get_str(key)), json(wanted.get_str(key)), "{key}");
        }
        for (written, authored) in [
            (
                "$.tools.use_knack.effects[1].on_true[1].log",
                "$.character_features.features.flare.use.steps[1].log",
            ),
            (
                "$.tools.use_knack.spends[1].one_of[0]",
                "$.character_features.features.flare.use.spends[1].one_of[0]",
            ),
            ("$.tools.use_knack.pre_conditions[1]", "$.character_features.features.flare.use.needs"),
            ("$.tools.use_knack.pre_conditions[0]", "$.tools.use_knack.pre_conditions[0]"),
        ] {
            assert_eq!(origins.restored(written), authored);
        }
    }

    fn json(value: Option<&Data>) -> sylvia_base::Json {
        value.expect("a value").to_loaded().to_json().expect("JSON")
    }

    #[test]
    fn a_pick_is_needed_by_the_feature_that_names_it() {
        let mut ruleset = data(&RUNTIME.replace(
            "        needs: {",
            "        picks: {street: {from: state.streets, label: value}}\n        needs: {",
        ));
        let origins = expand(&mut ruleset);
        let tool = ruleset.get_str("tools").and_then(|tools| tools.get_str("use_knack")).expect("the tool");
        let Some(Data::List(conditions)) = tool.get_str("pre_conditions") else { panic!("conditions") };
        // What it needs whatever is picked comes before the pick, and what reads the pick after it.
        assert_eq!(json(conditions[1].get_str("condition")), "knack != 'flare' or (state.dark or state.fog)");
        assert_eq!(json(conditions[2].get_str("condition")), "knack != 'flare' or street != null");
        assert_eq!(json(conditions[2].get_str("error")), "'flare' needs street.");
        for (written, authored) in [(1, "needs"), (2, "picks.street")] {
            assert_eq!(
                origins.restored(&format!("$.tools.use_knack.pre_conditions[{written}]")),
                format!("$.character_features.features.flare.use.{authored}")
            );
        }
        let mut ruleset = data(&RUNTIME.replace(
            "        needs: {condition: state.dark or state.fog,",
            "        picks: {street: {from: state.streets, label: value}}\n        needs: {condition: street in state.dark,",
        ));
        expand(&mut ruleset);
        let tool = ruleset.get_str("tools").and_then(|tools| tools.get_str("use_knack")).expect("the tool");
        let Some(Data::List(conditions)) = tool.get_str("pre_conditions") else { panic!("conditions") };
        assert_eq!(json(conditions[1].get_str("condition")), "knack != 'flare' or street != null");
        assert_eq!(json(conditions[2].get_str("condition")), "knack != 'flare' or (street in state.dark)");
    }

    #[test]
    fn a_section_that_names_no_tool_writes_nothing() {
        for left_out in ["  uses: {tool: use_knack, holder: courier, feature: knack}\n", "\n  use_knack:"] {
            let mut ruleset =
                data(&RUNTIME.replace(left_out, if left_out.starts_with('\n') { "\n  other:" } else { "" }));
            let before = ruleset.clone();
            assert_eq!(expand(&mut ruleset), Origins::default());
            assert_eq!(ruleset, before);
        }
    }

    #[test]
    fn a_feature_that_cant_be_read_is_no_use_of_the_tool_and_the_others_are() {
        let broken = RUNTIME.replace(
            "    flare:\n",
            "    glare: {label: Glare, held_by: {level: 2}, use: {steps: [{log: {message: Glare!}}]}}\n    flare:\n",
        );
        assert_ne!(broken, RUNTIME);
        let (mut with, mut without) = (data(&broken), data(RUNTIME));
        assert_eq!(expand(&mut with), expand(&mut without));
        assert_eq!(with.get_str("tools"), without.get_str("tools"));
    }
}
