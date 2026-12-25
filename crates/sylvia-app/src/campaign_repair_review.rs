//! What a repair changes, in the words the player reviews before applying it
//! (`docs/design/campaign-repair.md` section 4, "Review, swap and backup"). It is worked out from
//! the original copy and Builder's, so Builder can't misreport it.
//!
//! The values before and after are shown only for what the player knows anyway: the campaign's own
//! settings and the characters of the party. Any other record may hold what the Game Master keeps
//! from the player, so the list says that it changes and in how many places, never what it holds.

use crate::campaign_repair::{changed_rows, repair_changes, RepairCopyError};
use serde::Serialize;
use std::path::Path;
use sylvia_base::{json, Json};
use sylvia_store::archive_row::ArchiveRow;
use sylvia_store::private_records;

/// One saved record the repair changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewedChange {
    /// Which record: "Mira", "Message 212".
    pub what: String,
    /// What changes in it, one line each.
    pub details: Vec<String>,
}

/// The change list, and what else the player should know of the repair.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RepairReview {
    pub changes: Vec<ReviewedChange>,
    pub notes: Vec<String>,
}

/// How many lines one record shows before the rest are counted.
const MOST_DETAILS: usize = 20;
/// How much of a text value is shown.
const MOST_CHARACTERS: usize = 80;

/// The review of the repair whose original copy is `original`, Builder's copy `folder` and the GM's
/// private records `private`.
pub fn repair_review(
    original: &Path,
    folder: &Path,
    private: &Path,
) -> Result<RepairReview, RepairCopyError> {
    let rows = changed_rows(original, folder)?;
    let names = Names::of(rows.all.iter());
    let changes = rows
        .changed
        .iter()
        .filter_map(|(before, after)| {
            let row = after.as_ref().or(before.as_ref())?;
            let details = match (before, after) {
                (Some(before), Some(after)) => changed_details(before, after, names.known(row)),
                (None, _) => vec!["added".to_owned()],
                (_, None) => vec!["removed".to_owned()],
            };
            Some(ReviewedChange { what: names.of_record(row), details })
        })
        .collect();
    let all = repair_changes(original, folder, private)?;
    let mut notes = Vec::new();
    match all.rows.iter().filter(|change| change.table == private_records::TABLE).count() {
        0 => {}
        1 => notes.push("1 saved record of the Game Master's own thinking is removed.".to_owned()),
        count => notes.push(format!("{count} saved records of the Game Master's own thinking are removed.")),
    }
    if all.private_records_unreadable {
        notes.push(
            "The Game Master's saved thinking can't be read, so the repaired campaign goes on without it."
                .to_owned(),
        );
    }
    notes.extend(all.rewritten_note().map(|note| format!("{note}.")));
    Ok(RepairReview { changes, notes })
}

/// The names of the party's characters, by which their other records are told apart.
struct Names(Vec<(String, String)>);

impl Names {
    fn of<'a>(rows: impl Iterator<Item = &'a ArchiveRow>) -> Self {
        Self(
            rows.filter(|row| row.table().name == "participants" && in_the_party(row))
                .filter_map(|row| {
                    let id = row.column("participant_id")?.as_str()?.to_owned();
                    let data = json::loads(row.column("data_json")?.as_str()?).ok()?;
                    Some((id, data.get("name")?.as_str()?.to_owned()))
                })
                .collect(),
        )
    }

    fn named(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(id, _)| key.contains(id.as_str())).map(|(_, name)| name.as_str())
    }

    /// Whether the player knows what the record holds.
    fn known(&self, row: &ArchiveRow) -> bool {
        match row.table().name {
            "campaigns" | "campaign_locks" => true,
            "participants" => in_the_party(row),
            "campaign_state" => {
                row.column("state_key").and_then(Json::as_str).is_some_and(|key| self.named(key).is_some())
            }
            _ => false,
        }
    }

    /// What the player knows the record as.
    fn of_record(&self, row: &ArchiveRow) -> String {
        let text = |column: &str| row.column(column).and_then(Json::as_str).unwrap_or_default();
        let number = |column: &str| row.column(column).map(Json::to_string).unwrap_or_default();
        match row.table().name {
            "campaigns" => "The campaign itself".to_owned(),
            "participants" => {
                let id = text("participant_id");
                match self.named(id) {
                    Some(name) => name.to_owned(),
                    None if in_the_party(row) => "A character of the party".to_owned(),
                    None => "Another character".to_owned(),
                }
            }
            "campaign_state" => match self.named(text("state_key")) {
                Some(name) => format!("{name}, saved state"),
                None => "Another part of the saved game".to_owned(),
            },
            "agent_session_messages" => format!("Message {}", number("sequence")),
            "canonical_events" => format!("Story event {}", number("sequence")),
            "campaign_continuity_records" => format!("Story record {}", number("sequence")),
            "campaign_plans" => "The Campaign Plan".to_owned(),
            "agent_sessions" => "A chat's settings".to_owned(),
            "turns" => "A turn's record".to_owned(),
            "actions"
            | "mutations"
            | "consequences"
            | "idempotency_records"
            | "mechanics_choice_resolutions"
            | "pending_mechanics_actions"
            | "pending_mechanics_action_aliases" => "The record of a rules action".to_owned(),
            "campaign_locks" => "Which packages the campaign uses".to_owned(),
            table if table.starts_with("package") || row.column("package_id").is_some() => {
                match (text("package_id"), text("version")) {
                    ("", _) => "A package's record".to_owned(),
                    (id, version) => format!("Package {id} {version}").trim_end().to_owned(),
                }
            }
            _ => "The campaign's record of its own changes".to_owned(),
        }
    }
}

/// The player's own character and the companions, whose sheets the player sees.
fn in_the_party(participant: &ArchiveRow) -> bool {
    let kind = participant.column("kind").and_then(Json::as_str);
    matches!(kind, Some("player_character" | "companion"))
}

/// `hit_points` as "hit points".
fn words(name: &str) -> String {
    name.replace(['_', '.', ':', '/'], " ").trim().to_owned()
}

/// A value as the player reads it: short, and never a whole record.
fn shown(value: &Json) -> String {
    match value {
        Json::Null => "nothing".to_owned(),
        Json::String(text) => {
            let short: String = text.chars().take(MOST_CHARACTERS).collect();
            let cut = if short.len() < text.len() { "…" } else { "" };
            format!("“{short}{cut}”")
        }
        Json::Array(items) => match items.len() {
            1 => "a list of 1".to_owned(),
            count => format!("a list of {count}"),
        },
        Json::Object(_) => "a record".to_owned(),
        other => other.to_string(),
    }
}

/// A checksum is worked out from the rest of the record and says nothing to the player.
fn is_checksum(column: &str) -> bool {
    column.ends_with("sha256") || column.ends_with("hash")
}

/// What differs, one line each; `known` says whether the player may read the values.
fn changed_details(before: &ArchiveRow, after: &ArchiveRow, known: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut now_reads = false;
    let mut checksums = false;
    let gone = before.columns().map(|(name, _)| name).filter(|name| after.column(name).is_none());
    for name in after.columns().map(|(name, _)| name).chain(gone) {
        let (old, new) = (before.column(name), after.column(name));
        if old == new {
            continue;
        }
        if is_checksum(name) {
            checksums = true;
            continue;
        }
        let (old, new) = (old.unwrap_or(&Json::Null), new.unwrap_or(&Json::Null));
        let label = name.strip_suffix("_json");
        let read = |value: &Json| value.as_str().and_then(|text| json::loads(text).ok());
        match (label, read(old), read(new)) {
            (Some(_), Some(old), Some(new)) => differences(&mut Vec::new(), &old, &new, &mut lines),
            (Some(_), None, Some(_)) if old.is_string() => {
                now_reads = true;
            }
            _ => lines.push(format!("{}: {} → {}", words(label.unwrap_or(name)), shown(old), shown(new))),
        }
    }
    if !known && !lines.is_empty() {
        lines = vec![match lines.len() {
            1 => "changed in 1 place".to_owned(),
            count => format!("changed in {count} places"),
        }];
    }
    if now_reads {
        lines.insert(0, "couldn't be read before, and now can".to_owned());
    }
    if lines.is_empty() {
        // Only the checksums, or the order of what the record holds.
        lines.push(
            if checksums { "its checksum was corrected" } else { "written in the standard form" }.into(),
        );
    }
    if lines.len() > MOST_DETAILS {
        let more = lines.len() - MOST_DETAILS;
        lines.truncate(MOST_DETAILS);
        lines.push(format!("and {more} more"));
    }
    lines
}

/// Each place where `new` differs from `old`, as far in as both are the same kind.
fn differences(path: &mut Vec<String>, old: &Json, new: &Json, lines: &mut Vec<String>) {
    match (old, new) {
        (Json::Object(before), Json::Object(after)) => {
            let gone = before.keys().filter(|key| !after.contains_key(*key));
            for key in after.keys().chain(gone) {
                let (old, new) = (before.get(key), after.get(key));
                if old != new {
                    path.push(words(key));
                    differences(path, old.unwrap_or(&Json::Null), new.unwrap_or(&Json::Null), lines);
                    path.pop();
                }
            }
        }
        (Json::Array(before), Json::Array(after)) if before.len() == after.len() => {
            for (index, (old, new)) in before.iter().zip(after).enumerate() {
                if old != new {
                    path.push(format!("item {}", index + 1));
                    differences(path, old, new, lines);
                    path.pop();
                }
            }
        }
        _ => {
            let change = format!("{} → {}", shown(old), shown(new));
            lines.push(if path.is_empty() { change } else { format!("{}: {change}", path.join(", ")) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(line: &str) -> ArchiveRow {
        ArchiveRow::parse_line(line.as_bytes()).expect("a row of a known table")
    }

    fn participant(kind: &str, data: &Json) -> ArchiveRow {
        row(&serde_json::json!({"table": "participants", "row": {
            "campaign_id": "c", "participant_id": "hero-1", "kind": kind, "data_json": data.to_string(),
            "schema_sha256": "a"}})
        .to_string())
    }

    #[test]
    fn a_change_names_the_character_and_shows_the_value_before_and_after() {
        let before = participant(
            "player_character",
            &serde_json::json!({"name": "Mira", "hit_points": "twelve", "items": [1, 2]}),
        );
        let after = participant(
            "player_character",
            &serde_json::json!({"name": "Mira", "hit_points": 12, "items": [1, 3]}),
        );
        assert_eq!(Names::of([&after].into_iter()).of_record(&after), "Mira");
        assert_eq!(
            changed_details(&before, &after, true),
            ["hit points: “twelve” → 12", "items, item 2: 2 → 3"]
        );
    }

    #[test]
    fn what_the_game_master_keeps_from_the_player_is_counted_and_never_shown() {
        let traitor = |role: &str| {
            participant("npc", &serde_json::json!({"name": "Orsolya", "secret": role, "level": "2"}))
        };
        let (before, after) = (traitor("a spy"), traitor("the spy"));
        let names = Names::of([&after].into_iter());
        assert!(!names.known(&after));
        assert_eq!(names.of_record(&after), "Another character");
        assert_eq!(changed_details(&before, &after, names.known(&after)), ["changed in 1 place"]);
        let state = row(&serde_json::json!({"table": "campaign_state", "row": {"campaign_id": "c",
            "namespace": "n", "state_key": "the_traitor", "value_json": "{}"}})
        .to_string());
        assert!(!names.known(&state));
        assert_eq!(names.of_record(&state), "Another part of the saved game");
    }

    #[test]
    fn text_that_did_not_read_and_a_checksum_are_said_in_plain_words() {
        let state = |value: &str, table: &str| {
            row(&serde_json::json!({"table": table, "row": {"campaign_id": "c", "namespace": "n",
                "state_key": "party_gold", "value_json": value}})
            .to_string())
        };
        let (before, after) = (state("{", "campaign_state"), state("{}", "campaign_state"));
        assert_eq!(changed_details(&before, &after, false), ["couldn't be read before, and now can"]);
        let lock = |hash: &str| {
            row(&serde_json::json!({"table": "campaigns", "row": {"campaign_id": "c", "lock_hash": hash}})
                .to_string())
        };
        assert_eq!(changed_details(&lock("a"), &lock("b"), true), ["its checksum was corrected"]);
    }

    #[test]
    fn a_long_value_and_a_long_list_of_changes_are_cut_short() {
        let long = Json::String("é".repeat(200));
        assert_eq!(shown(&long).chars().count(), MOST_CHARACTERS + 3);
        let numbers = |start: i64| Json::Array((0..30).map(|index| Json::from(start + index)).collect());
        let (before, after) =
            (participant("player_character", &numbers(0)), participant("player_character", &numbers(100)));
        let details = changed_details(&before, &after, true);
        assert_eq!(details.len(), MOST_DETAILS + 1);
        assert_eq!(details.last().unwrap(), "and 10 more");
    }
}
