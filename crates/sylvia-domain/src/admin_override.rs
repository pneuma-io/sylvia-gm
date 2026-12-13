//! The GM admin override (`gm_admin_override`): its arguments as the model sends them, and the
//! change lines and entry a card and the GM read (`docs/design/gm-admin-overrides.md`).

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// The tool's name on every GM tool list.
pub const ADMIN_OVERRIDE_TOOL_NAME: &str = "gm_admin_override";
/// The first path step of a Ruleset-owned value, then `ruleset_owned_values`.
pub const STATE_ROOT: &str = "campaign_state";
pub const RULESET_VALUES: &str = "ruleset_owned_values";
/// The first path step of a Campaign State record, then its id and `attributes`.
pub const RECORD_ROOT: &str = "campaign_record";
pub const RECORD_ATTRIBUTES: &str = "attributes";
/// The most characters a reason may have.
pub const REASON_MAX_CHARS: usize = 500;

/// The tool's arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminOverride {
    pub reason_kind: ReasonKind,
    pub reason: String,
    pub change: AdminChange,
}

/// Why the GM stepped outside the rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonKind {
    /// The player asked out of character: a cheat, a wish, a do-over.
    PlayerRequest,
    /// A mistake by the GM or Sylvia that the Ruleset's tools can't fix.
    Correction,
}

impl ReasonKind {
    /// The words a card shows.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlayerRequest => "Player request",
            Self::Correction => "Correction",
        }
    }
}

/// What the override does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdminChange {
    /// Replace values together, checked as one change.
    Set { values: Vec<SetValue> },
    /// Restore the campaign to before the last `turns` player turns.
    ReverseTurns { turns: u32 },
}

/// One value to replace: its path in the GM's state view and the new value as JSON text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetValue {
    pub path: Vec<String>,
    pub value_json: String,
}

/// Whether an override applied or was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideOutcome {
    Applied,
    Refused,
}

/// One changed value, in the words the card and the GM read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeLine {
    pub path: Vec<String>,
    pub before: Json,
    pub after: Json,
    pub text: String,
}

/// A GM admin override, applied or refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdminOverrideEntry {
    pub reason_kind: ReasonKind,
    pub reason: String,
    pub outcome: OverrideOutcome,
    pub changes: Vec<ChangeLine>,
    /// Why it was refused, in words; `None` when it applied.
    pub refusal: Option<String>,
    /// The committed action that made the change, when it changed Ruleset-owned values.
    pub action_id: Option<String>,
    /// The campaign revision after the change; `None` when refused.
    pub campaign_revision: Option<i64>,
}

/// A field name as a player reads it: `hp` → `HP`, `max_hp` → `max HP`, `temp_hp` → `temp HP`.
pub fn field_words(field: &str) -> String {
    field
        .split('_')
        .filter(|word| !word.is_empty())
        .map(|word| match word {
            "hp" | "ac" | "xp" | "gp" | "sp" | "cp" | "pp" | "ep" | "dc" => word.to_uppercase(),
            _ => word.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value as a card shows it: text without quotes, numbers and booleans as written, a list or
/// an object by its size.
pub fn value_words(value: &Json) -> String {
    match value {
        Json::Null => "nothing".to_owned(),
        Json::String(text) => text.clone(),
        Json::Array(items) => format!("a list of {}", items.len()),
        Json::Bool(_) | Json::Number(_) => value.to_string(),
        record => format!("a record of {} fields", record.as_object().map_or(0, |fields| fields.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{BuilderRepairEntry, LabelledEntry, LabelledEntryContent, RepairRestoredEntry};
    use serde_json::json;

    #[test]
    fn arguments_parse_and_refuse_unknown_fields() {
        let parsed: AdminOverride = serde_json::from_value(json!({
            "reason_kind": "player_request",
            "reason": "cheat",
            "change": {"kind": "set", "values": [{"path": ["campaign_state"], "value_json": "1"}]},
        }))
        .unwrap();
        assert_eq!(parsed.reason_kind, ReasonKind::PlayerRequest);
        let reverse: AdminOverride = serde_json::from_value(json!({
            "reason_kind": "correction", "reason": "misclick",
            "change": {"kind": "reverse_turns", "turns": 2},
        }))
        .unwrap();
        assert_eq!(reverse.change, AdminChange::ReverseTurns { turns: 2 });
        assert!(serde_json::from_value::<AdminOverride>(json!({
            "reason_kind": "correction", "reason": "x", "change": {"kind": "set", "values": []}, "extra": 1,
        }))
        .is_err());
    }

    #[test]
    fn a_labelled_entry_round_trips_with_its_kind_and_label() {
        let content = LabelledEntryContent::new(LabelledEntry::BuilderRepair(BuilderRepairEntry {
            summary: "fixed a lock".into(),
            backup_id: "backup-1".into(),
            changed_files: vec!["state.json".into()],
        }));
        let saved = content.to_json();
        assert_eq!(saved["kind"], "labelled_entry");
        assert_eq!(saved["label"], "builder_repair");
        assert_eq!(LabelledEntryContent::read(&saved), Some(content));
        assert_eq!(LabelledEntryContent::read(&json!({"kind": "campaign_start"})), None);
        let restored = LabelledEntryContent::new(LabelledEntry::RepairRestored(RepairRestoredEntry {
            backup_id: "backup-1".into(),
            new_backup_id: "backup-2".into(),
        }));
        let saved = restored.to_json();
        assert_eq!(saved["label"], "repair_restored");
        assert_eq!(LabelledEntryContent::read(&saved), Some(restored.clone()));
        assert_eq!(restored.entry.line(), "Restored from the backup made before a Builder repair");
    }

    #[test]
    fn field_and_value_words() {
        assert_eq!(field_words("max_hp"), "max HP");
        assert_eq!(field_words("conditions"), "conditions");
        assert_eq!(value_words(&json!("poisoned")), "poisoned");
        assert_eq!(value_words(&json!(9999)), "9999");
        assert_eq!(value_words(&json!([1, 2])), "a list of 2");
    }
}
