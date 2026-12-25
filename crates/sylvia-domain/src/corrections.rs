//! Single values a reviewed rules update changes in a campaign's saved records.
//!
//! The activation's stored report lists them. Replaying a campaign's history applies or undoes them
//! at that activation's revision, so a corrected sheet or state still follows from what came before.

use serde::{Deserialize, Deserializer, Serialize};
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

/// One value, by the field names that lead to it inside its record. Without `was` the record didn't
/// have it; without `now` it no longer does. A null is a value.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ValueCorrection {
    pub record: CorrectedRecord,
    pub path: Vec<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub was: Option<Json>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub now: Option<Json>,
}

/// A value that is written is there, a null too.
fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Json>, D::Error> {
    Json::deserialize(value).map(Some)
}

/// Every value that differs between two versions of a record's part at `path`: the smallest ones,
/// through objects only, so a changed list is one value.
pub fn values_changed(
    record: &CorrectedRecord,
    path: &[String],
    before: &Json,
    after: &Json,
) -> Vec<ValueCorrection> {
    let mut changed = Vec::new();
    collect_changes(record, path, Some(before), Some(after), &mut changed);
    changed
}

fn collect_changes(
    record: &CorrectedRecord,
    path: &[String],
    before: Option<&Json>,
    after: Option<&Json>,
    changed: &mut Vec<ValueCorrection>,
) {
    if before == after {
        return;
    }
    if let (Some(Json::Object(old)), Some(Json::Object(new))) = (before, after) {
        let added = new.keys().filter(|name| !old.contains_key(*name));
        for name in old.keys().chain(added) {
            let path: Vec<String> = path.iter().chain([name]).cloned().collect();
            collect_changes(record, &path, old.get(name), new.get(name), changed);
        }
        return;
    }
    changed.push(ValueCorrection {
        record: record.clone(),
        path: path.to_vec(),
        was: before.cloned(),
        now: after.cloned(),
    });
}

/// The value at `path` inside `record`, through objects only.
pub fn value_at<'a>(record: &'a Json, path: &[String]) -> Option<&'a Json> {
    path.iter().try_fold(record, |value, name| value.as_object()?.get(name))
}

/// Put `now` at `path` when it holds `was`, and say whether it did.
fn exchange(record: &mut Json, path: &[String], was: Option<&Json>, now: Option<&Json>) -> bool {
    let Some((name, parents)) = path.split_last() else { return false };
    let holder = parents.iter().try_fold(record, |value, name| value.as_object_mut()?.get_mut(name));
    let Some(holder) = holder.and_then(Json::as_object_mut) else { return false };
    if holder.get(name) != was {
        return false;
    }
    match now {
        Some(value) => holder.insert(name.clone(), value.clone()),
        None => holder.shift_remove(name),
    };
    true
}

impl ValueCorrection {
    /// Correct the value in `record`. False, changing nothing, when it isn't `was`.
    #[must_use]
    pub fn apply(&self, record: &mut Json) -> bool {
        exchange(record, &self.path, self.was.as_ref(), self.now.as_ref())
    }

    /// Put the earlier value back. False, changing nothing, when it isn't `now`.
    #[must_use]
    pub fn undo(&self, record: &mut Json) -> bool {
        exchange(record, &self.path, self.now.as_ref(), self.was.as_ref())
    }
}

/// The corrections as a stored report lists them.
pub fn corrections_as_json(corrections: &[ValueCorrection]) -> Json {
    serde_json::to_value(corrections).expect("corrections are plain JSON")
}

/// The corrections a stored report lists: at least one, each naming a value it changes. `None` otherwise.
pub fn corrections_from_json(value: &Json) -> Option<Vec<ValueCorrection>> {
    let corrections = Vec::<ValueCorrection>::deserialize(value).ok()?;
    let named = !corrections.is_empty()
        && corrections.iter().all(|correction| {
            !correction.path.is_empty() && (correction.was.is_some() || correction.now.is_some())
        });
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
            was: Some(json!(was)),
            now: Some(json!(now)),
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
        let mut empty = corrections_as_json(&listed);
        let changes = empty[0].as_object_mut().unwrap();
        changes.shift_remove("was");
        changes.shift_remove("now");
        for broken in [json!([]), json!({}), json!([{"path": ["ropes"]}]), nameless, empty] {
            assert!(corrections_from_json(&broken).is_none(), "{broken}");
        }
    }

    /// A value that comes, goes or was null is a change of its own, and each can be stored and undone.
    #[test]
    fn what_differs_between_two_records_is_listed_value_by_value() {
        let before =
            json!({"ropes": {"hemp": 1, "silk": 2}, "lent": null, "knots": ["bowline"], "name": "Pim"});
        let after = json!({"ropes": {"hemp": 1, "silk": 3}, "knots": ["bowline", "hitch"], "name": "Pim",
                           "stowed": null, "crew": {"mate": true}});
        let record = CorrectedRecord::State { namespace: "ship".into(), key: "crew".into() };
        let changed = values_changed(&record, &["cook".into()], &before, &after);
        let listed: Vec<Json> = changed
            .iter()
            .map(|change| json!([change.path[1..].join("."), change.was, change.now]))
            .collect();
        assert_eq!(
            json!(listed),
            json!([
                ["ropes.silk", 2, 3],
                ["lent", null, null],
                ["knots", ["bowline"], ["bowline", "hitch"]],
                ["stowed", null, null],
                ["crew", null, {"mate": true}],
            ])
        );
        let stored = corrections_as_json(&changed);
        assert_eq!((stored[1].get("was"), stored[1].get("now")), (Some(&Json::Null), None));
        assert_eq!((stored[3].get("was"), stored[3].get("now")), (None, Some(&Json::Null)));
        let changed = corrections_from_json(&stored).unwrap();
        let mut crew = json!({"cook": before.clone()});
        assert!(changed.iter().all(|change| change.apply(&mut crew)));
        assert_eq!(crew, json!({"cook": after}));
        assert!(!changed[3].apply(&mut crew), "it is there already");
        assert!(changed.iter().rev().all(|change| change.undo(&mut crew)));
        assert_eq!(crew, json!({"cook": before}));
        assert!(values_changed(&record, &[], &after, &after).is_empty());
    }
}
