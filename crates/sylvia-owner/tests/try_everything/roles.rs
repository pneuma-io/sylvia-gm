//! The roles the check needs to know about a ruleset: those the package declares itself
//! (`model_decision_boundary`), and those the format doesn't declare yet, from
//! `rulesets/undeclared-roles.json`. A role with neither is a named skip, never a silent one.

use crate::common::{read_json, repository};
use serde_json::Value as J;
use std::collections::BTreeMap;

pub const DATA_FILE: &str = "rulesets/undeclared-roles.json";

/// One entry of the data file.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub role: String,
    pub needed_by: String,
    pub value: J,
    pub declare_as: String,
    pub retired_by: String,
}

/// The packages the check runs on, and every entry by package.
#[derive(Debug, Clone, Default)]
pub struct DataFile {
    pub packages: Vec<String>,
    pub entries: BTreeMap<String, Vec<Entry>>,
}

pub fn data_file() -> Result<DataFile, String> {
    let file = read_json(&repository().join(DATA_FILE))?;
    if file["format"] != 1 {
        return Err(format!("{DATA_FILE}: unknown format"));
    }
    let packages = file["packages"]
        .as_array()
        .ok_or(format!("{DATA_FILE}: no packages"))?
        .iter()
        .map(|package| {
            package["id"].as_str().map(str::to_owned).ok_or(format!("{DATA_FILE}: a package with no id"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut entries: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in file["entries"].as_array().into_iter().flatten() {
        let text = |key: &str| {
            entry[key]
                .as_str()
                .map(str::to_owned)
                .ok_or(format!("{DATA_FILE}: an entry with no {key}: {entry}"))
        };
        let package = text("package")?;
        let parsed = Entry {
            id: text("id")?,
            role: text("role")?,
            needed_by: text("needed_by")?,
            value: entry["value"].clone(),
            declare_as: text("declare_as")?,
            retired_by: text("retired_by")?,
        };
        let list = entries.entry(package).or_default();
        if list.iter().any(|known| known.role == parsed.role) {
            return Err(format!("{DATA_FILE}: role {} twice", parsed.role));
        }
        list.push(parsed);
    }
    Ok(DataFile { packages, entries })
}

/// One package's roles.
#[derive(Debug, Clone, Default)]
pub struct Roles {
    pub package: String,
    pub undeclared: Vec<Entry>,
    /// The package's own `model_decision_boundary`, once a campaign has read it.
    pub declared: Option<J>,
    /// The package's own `participant_artifacts`: the kinds of participant it declares.
    pub participants: Option<J>,
}

impl Roles {
    pub fn new(package: &str, data: &DataFile) -> Self {
        Roles {
            package: package.to_owned(),
            undeclared: data.entries.get(package).cloned().unwrap_or_default(),
            declared: None,
            participants: None,
        }
    }

    /// The value the data file gives `role`.
    pub fn get(&self, role: &str) -> Option<&J> {
        self.undeclared.iter().find(|entry| entry.role == role).map(|entry| &entry.value)
    }

    /// The value for `role`, or the named reason the step that needs it is skipped.
    pub fn need(&self, role: &str, step: &str) -> Result<&J, String> {
        self.get(role).ok_or_else(|| format!("{step} skipped: no {role} role (declared or in {DATA_FILE})"))
    }

    /// Selection source entries (`selection.*`), by source name.
    pub fn selection(&self, source: &str) -> Option<&J> {
        self.get(&format!("selection.{source}"))
    }
}
