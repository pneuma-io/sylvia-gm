//! Single values a reviewed rules update corrects in a campaign's saved records.
//!
//! The activation's stored report lists them. Replaying a campaign's history applies or undoes them
//! at that activation's revision, so a corrected sheet or state still follows from what came before.

use serde::{Deserialize, Serialize};
use sylvia_base::Json;

/// The saved record a corrected value is in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CorrectedRecord {
    /// A participant's data.
    Sheet { participant_id: String },
    /// One campaign state value.
    State { namespace: String, key: String },
}

/// One value, by the field names that lead to it inside its record.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ValueCorrection {
    pub record: CorrectedRecord,
    pub path: Vec<String>,
    pub was: Json,
    pub now: Json,
}

/// The value at `path` inside `record`, through objects only.
pub fn value_at<'a>(record: &'a Json, path: &[String]) -> Option<&'a Json> {
    path.iter().try_fold(record, |value, name| value.as_object()?.get(name))
}

/// Put `now` at `path` when it holds `was`, and say whether it did.
fn exchange(record: &mut Json, path: &[String], was: &Json, now: &Json) -> bool {
    let found = path.iter().try_fold(record, |value, name| value.as_object_mut()?.get_mut(name));
    match found {
        Some(value) if !path.is_empty() && value == was => {
            *value = now.clone();
            true
        }
        _ => false,
    }
}

impl ValueCorrection {
    /// Correct the value in `record`. False, changing nothing, when it isn't `was`.
    #[must_use]
    pub fn apply(&self, record: &mut Json) -> bool {
        exchange(record, &self.path, &self.was, &self.now)
    }

    /// Put the earlier value back. False, changing nothing, when it isn't `now`.
    #[must_use]
    pub fn undo(&self, record: &mut Json) -> bool {
        exchange(record, &self.path, &self.now, &self.was)
    }
}

/// The corrections as a stored report lists them.
pub fn corrections_as_json(corrections: &[ValueCorrection]) -> Json {
    serde_json::to_value(corrections).expect("corrections are plain JSON")
}

/// The corrections a stored report lists: at least one, each naming a value. `None` otherwise.
pub fn corrections_from_json(value: &Json) -> Option<Vec<ValueCorrection>> {
    let corrections = Vec::<ValueCorrection>::deserialize(value).ok()?;
    let named = !corrections.is_empty() && corrections.iter().all(|correction| !correction.path.is_empty());
    named.then_some(corrections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ropes(was: i64, now: i64) -> ValueCorrection {
        ValueCorrection {
            record: CorrectedRecord::State { namespace: "ship".into(), key: "crew".into() },
            path: vec!["cook".into(), "ropes".into()],
            was: json!(was),
            now: json!(now),
        }
    }

    #[test]
    fn a_correction_applies_to_the_wrong_value_only_and_can_be_undone() {
        let before = json!({"cook": {"ropes": 1}, "mate": {"ropes": 1}});
        let mut crew = before.clone();
        assert!(ropes(1, 2).apply(&mut crew));
        assert_eq!(crew, json!({"cook": {"ropes": 2}, "mate": {"ropes": 1}}));
        assert!(!ropes(1, 2).apply(&mut crew));
        assert!(ropes(1, 2).undo(&mut crew));
        assert_eq!(crew, before);
        let mut missing = json!({"cook": 3});
        assert!(!ropes(1, 2).apply(&mut missing));
        assert_eq!(missing, json!({"cook": 3}));
    }

    #[test]
    fn a_stored_list_names_its_values() {
        let sheet = ValueCorrection {
            record: CorrectedRecord::Sheet { participant_id: "participant-1".into() },
            ..ropes(1, 2)
        };
        let listed = [ropes(1, 2), sheet];
        assert_eq!(corrections_from_json(&corrections_as_json(&listed)).unwrap(), listed);
        let mut nameless = corrections_as_json(&listed);
        nameless[0]["path"] = json!([]);
        for broken in [json!([]), json!({}), json!([{"path": ["ropes"]}]), nameless] {
            assert!(corrections_from_json(&broken).is_none(), "{broken}");
        }
    }
}
