//! `cargo xtask srd-lite inventory [--check]`: `docs/design/engine-actions-inventory.md`, written
//! from SRD Lite's package record. Every model-visible input of every public tool is classified by
//! its annotation: a fact Sylvia measures (`x-sylvia-gm-fact`) or a role (`x-sylvia-gm-role`, a
//! `choice` or a `ruling`). Inputs the host fills (`x-sylvia-gm-model-hidden`,
//! `x-sylvia-gm-derived`) are counted, not listed. A tool with argument contracts lists its common
//! inputs, and each spell's own inputs follow in a table of their own. `--check` writes nothing
//! and fails when the file would change.

use crate::util::{error, read_json, read_text, write, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

pub(super) const INVENTORY: &str = "docs/design/engine-actions-inventory.md";

const SCENE: &str = "theatre of the mind only";
const SAVED: &str = "derived when saved";
const CALLER: &str = "always (caller)";
const RULING: &str = "always (GM rules)";
const AFTERS: [&str; 4] = [SCENE, SAVED, CALLER, RULING];

/// Each fact Sylvia works out: what the GM gives instead, and why.
const FACTS: &[(&str, &str, &str)] = &[
    ("sight", SCENE, "S1"),
    ("seen_by", SCENE, "S1"),
    ("unseen_by", SCENE, "S1"),
    ("unseen", SCENE, "S1"),
    ("seen_or_heard_by", SCENE, "S1"),
    ("hearing", SCENE, "S1"),
    ("distance", SCENE, "S2"),
    ("space_distance", SCENE, "S2"),
    ("witnesses", SCENE, "S3"),
    ("clear_path", SCENE, "S4"),
    ("touch", SCENE, "S5"),
    ("within_5_feet", SCENE, "S5"),
    ("cover", SCENE, "S9"),
    ("half_cover", SCENE, "S9"),
    ("three_quarters_cover", SCENE, "S9"),
    ("point_distance", SCENE, "S2"),
    ("point_clear_path", SCENE, "S4"),
    ("point_sight", SCENE, "S1"),
    ("point_light", SCENE, "S6"),
    ("point_same_plane", SCENE, "S7"),
    ("space_free", SCENE, "S8"),
    ("mounted", SAVED, "R1"),
    ("charmed_by", SAVED, "R3"),
    ("medicine_modifier", SAVED, "R4"),
];

const REASONS: &[(&str, &str)] = &[
    ("A3", "A fact about the fiction that Sylvia does not model; the GM adjudicates it."),
    ("C1", "A game-level choice the caller makes (what, where, how, which option)."),
    ("C2", "Names a saved creature or object: who acts, who is targeted, what the call is about."),
    ("R1", "Saved on the acting creature (a mount); asked only when nothing is saved."),
    ("R3", "A recorded relationship (who charmed whom); asked only when nothing is recorded."),
    ("R4", "A creature statistic saved on the character or prepared creature."),
    (
        "S1",
        "Sight or hearing between saved bodies: light, blindness, invisibility and obscurement are saved.",
    ),
    ("S2", "A distance between saved bodies or points, measured from the map."),
    ("S3", "Who can perceive the event, from the map and saved senses."),
    ("S4", "Line of effect or a route through saved geometry, measured from the map."),
    ("S5", "Reach or touch between saved bodies, measured from the map."),
    ("S6", "The light at a point, from the map's lit zones and saved light sources."),
    ("S7", "Whether a point is on a creature's plane, from the map's zones."),
    ("S8", "Whether a created creature's space is free, from saved bodies and geometry."),
    ("S9", "Cover from saved walls, objects and bodies, measured from the map."),
];

/// One listed input: its name, whether the GM must give it, and where it comes from.
struct Row {
    name: String,
    today: &'static str,
    after: &'static str,
    why: &'static str,
}

/// Where an input's value comes from, or `None` when the host fills it.
fn classify(property: &Value) -> std::result::Result<Option<(&'static str, &'static str)>, String> {
    if property.get("x-sylvia-gm-model-hidden") == Some(&Value::Bool(true))
        || property.get("x-sylvia-gm-derived").is_some()
    {
        return Ok(None);
    }
    if let Some(fact) = property.get("x-sylvia-gm-fact") {
        let name = fact.get("fact").and_then(Value::as_str).unwrap_or_default();
        return FACTS
            .iter()
            .find(|(known, _, _)| *known == name)
            .map(|(_, after, why)| Some((*after, *why)))
            .ok_or_else(|| format!("fact {name:?} has no inventory reason; add it to FACTS"));
    }
    match property.get("x-sylvia-gm-role").and_then(Value::as_str) {
        Some("choice") if property.get("x-sylvia-gm-reference").is_some() => Ok(Some((CALLER, "C2"))),
        Some("choice") => Ok(Some((CALLER, "C1"))),
        Some("ruling") => Ok(Some((RULING, "A3"))),
        _ => Err("an input has neither a fact nor a role".into()),
    }
}

/// A tool's listed inputs (those `only` allows, or all) and how many the host fills.
fn rows(schema: &Value, only: Option<&BTreeSet<String>>) -> std::result::Result<(Vec<Row>, usize), String> {
    let required: BTreeSet<&str> =
        schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let (mut listed, mut filled) = (Vec::new(), 0);
    for (name, property) in schema["properties"].as_object().into_iter().flatten() {
        if only.is_some_and(|only| !only.contains(name)) {
            continue;
        }
        let today = if required.contains(name.as_str())
            || property.get("x-sylvia-gm-model-required") == Some(&Value::Bool(true))
        {
            "required"
        } else {
            "optional"
        };
        match classify(property).map_err(|problem| format!("{name}: {problem}"))? {
            Some((after, why)) => listed.push(Row { name: name.clone(), today, after, why }),
            None => filled += 1,
        }
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((listed, filled))
}

/// The inventory's text for `record` (the SRD Lite package record).
pub(super) fn inventory_text(record: &Value) -> std::result::Result<String, String> {
    let version = record["version"].as_str().unwrap_or_default();
    let mut tools: Vec<&Value> = record["tools"].as_array().into_iter().flatten().collect();
    tools.sort_by_key(|tool| tool["name"].as_str().unwrap_or_default().to_owned());
    let mut sections = String::new();
    let mut spells = String::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for tool in &tools {
        let name = tool["name"].as_str().unwrap_or_default();
        let schema = &tool["input_schema"];
        let contracts = schema.get("x-sylvia-gm-argument-contracts");
        let common: Option<BTreeSet<String>> = contracts.map(|contracts| {
            let mut common: BTreeSet<String> = contracts["common"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            common.extend(contracts["field"].as_str().map(str::to_owned));
            common
        });
        let (listed, filled) =
            rows(schema, common.as_ref()).map_err(|problem| format!("{name}: {problem}"))?;
        let _ = write!(sections, "\n### `{name}`\n\n");
        if listed.is_empty() {
            sections.push_str("No input the GM gives.\n");
        } else {
            sections.push_str("| Input | Today | After | Why |\n|---|---|---|---|\n");
            for row in &listed {
                let _ =
                    writeln!(sections, "| `{}` | {} | {} | {} |", row.name, row.today, row.after, row.why);
                *totals.entry(row.after).or_default() += 1;
                used.insert(row.why);
            }
        }
        if filled > 0 {
            let _ = write!(sections, "\n{filled} more filled by the host and never shown to the model.\n");
        }
        if let Some(contracts) = contracts {
            let _ = write!(
                spells,
                "\n### `{name}`: each spell's own inputs\n\n| Spell | {} | {} | {} | {} |\n|---|---|---|---|---|\n",
                AFTERS[0], AFTERS[1], AFTERS[2], AFTERS[3]
            );
            for (spell, inputs) in contracts["by_value"].as_object().into_iter().flatten() {
                let only: BTreeSet<String> = inputs
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                let (listed, _) =
                    rows(schema, Some(&only)).map_err(|problem| format!("{name} {spell}: {problem}"))?;
                let cell = |after: &str| {
                    let named: Vec<String> = listed
                        .iter()
                        .filter(|row| row.after == after)
                        .map(|row| format!("`{}` ({})", row.name, row.why))
                        .collect();
                    if named.is_empty() {
                        "–".to_owned()
                    } else {
                        named.join(", ")
                    }
                };
                for row in &listed {
                    *totals.entry(row.after).or_default() += 1;
                    used.insert(row.why);
                }
                let _ = writeln!(
                    spells,
                    "| {spell} | {} | {} | {} | {} |",
                    cell(SCENE),
                    cell(SAVED),
                    cell(CALLER),
                    cell(RULING)
                );
            }
        }
    }
    let mut text = String::new();
    text.push_str("# Engine actions: input inventory\n\n");
    text.push_str(
        "> **Generated** by `cargo xtask srd-lite inventory` from the input annotations in\n\
         > `rulesets/srd-lite/package-record.json`. Don't edit it by hand: change an annotation and\n\
         > run the command. `cargo xtask srd-lite check` fails when this file is stale.\n\n",
    );
    let _ = write!(
        text,
        "Every input the Game Master can give each public SRD Lite {version} tool, and where its value comes\n\
         from ([Engine actions](engine-actions.md)).\n\n"
    );
    text.push_str("## How to read it\n\n");
    text.push_str("- **Today:** `required` or `optional` for the GM.\n");
    text.push_str("- **After:**\n");
    text.push_str("  - **theatre of the mind only:** in a mapped scene, Sylvia measures it from the saved map. The GM\n    gives it only when the scene has no map.\n");
    text.push_str("  - **derived when saved:** Sylvia reads it from saved state. The GM gives it only when nothing is\n    saved.\n");
    text.push_str("  - **always (caller):** a game-level choice: who, what, where or which option.\n");
    text.push_str("  - **always (GM rules):** a fact about the fiction that Sylvia doesn't model.\n");
    text.push_str("- **Why:** a reason id from the table at the end.\n\n");
    text.push_str("Inputs the host fills are counted, not listed.\n\n## Summary\n\n");
    let _ = write!(
        text,
        "{} public tools. Model-visible inputs, each spell's own inputs included:\n\n",
        tools.len()
    );
    text.push_str("| After | Inputs |\n|---|---|\n");
    for after in AFTERS {
        let _ = writeln!(text, "| {after} | {} |", totals.get(after).copied().unwrap_or(0));
    }
    text.push_str("\n## Tools\n");
    text.push_str(&sections);
    if !spells.is_empty() {
        text.push_str("\n## Spell inputs\n");
        text.push_str(&spells);
    }
    text.push_str("\n## Reasons\n\n| Id | Reason |\n|---|---|\n");
    for (id, reason) in REASONS.iter().filter(|(id, _)| used.contains(id)) {
        let _ = writeln!(text, "| {id} | {reason} |");
    }
    Ok(text)
}

/// Write the inventory, or with `check` fail when it would change.
pub(super) fn inventory(root: &Path, check: bool) -> Result<()> {
    let record = read_json(&root.join(super::PRIMARY_RECORD))?;
    let text = inventory_text(&record).map_err(|problem| error(format!("inventory: {problem}")))?;
    let current = read_text(&root.join(INVENTORY)).unwrap_or_default();
    if current == text {
        println!("unchanged {INVENTORY}");
    } else if check {
        return Err(error(format!("{INVENTORY} is stale: run `cargo xtask srd-lite inventory`")));
    } else {
        write(&root.join(INVENTORY), text.as_bytes())?;
        println!("wrote {INVENTORY}");
    }
    Ok(())
}
