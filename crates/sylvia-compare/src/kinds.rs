//! Say what kind of change each difference is, and collect the same change across sessions.
//!
//! This only sorts what [`crate::diff::compare`] found. Every difference still fails its
//! session, whatever its kind.
//!
//! A kind is read from where the difference is and from its two values. When only a hash
//! stands for some content (a summarised table, a large file), the content's change can't be
//! seen, so the difference counts as a change of that content, never as an identifier.

use crate::diff::{compare, Difference};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use sylvia_base::Json;

/// What a difference is a change of, the most visible first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A reply, which the player's app shows.
    Reply,
    /// A request to the model.
    ModelRequest,
    /// The run itself: its error output, exit code or journal verdict.
    Run,
    /// Saved data other than the installed rules.
    Saved,
    /// A file in the data folder.
    File,
    /// The installed rules packages.
    InstalledRules,
    /// Hashes and generated ids alone.
    Identifier,
}

impl Kind {
    /// The kind in words.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reply => "in a reply",
            Self::ModelRequest => "in a request to the model",
            Self::Run => "in the run itself",
            Self::Saved => "in saved data",
            Self::File => "in a file",
            Self::InstalledRules => "in the installed rules",
            Self::Identifier => "identifiers only",
        }
    }
}

/// Matches hashes and generated ids.
struct Identifiers(Regex);

impl Identifiers {
    fn new() -> Result<Self, String> {
        let pattern = r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9a-f]{12,}";
        Regex::new(pattern).map(Self).map_err(|error| error.to_string())
    }

    /// `text` with each identifier as `<id>`. A run of digits alone is a number, not an identifier.
    fn mask(&self, text: &str) -> String {
        let mask = |found: &regex::Captures<'_>| {
            if found[0].bytes().all(|byte| byte.is_ascii_digit()) {
                found[0].to_owned()
            } else {
                "<id>".into()
            }
        };
        self.0.replace_all(text, mask).into_owned()
    }

    /// Whether two texts differ only in the identifiers they hold.
    fn only(&self, reference: &str, candidate: &str) -> bool {
        self.mask(reference) == self.mask(candidate)
    }

    /// A pointer with list positions as `*` and identifiers as `<id>`.
    fn place(&self, pointer: &str) -> String {
        let segment = |part: &str| {
            let number = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            if number {
                "*".to_owned()
            } else {
                self.mask(part)
            }
        };
        pointer.split('/').map(segment).collect::<Vec<_>>().join("/").replace("~1", "/").replace("~0", "~")
    }
}

/// The table a pointer into the database names.
fn table(pointer: &str) -> Option<&str> {
    pointer.strip_prefix("/database/tables/")?.split('/').next()
}

/// Whether the hash at `pointer` stands for content the recording doesn't hold.
fn stands_for_content(pointer: &str, recording: &Json) -> bool {
    let Some((parent, key)) = pointer.rsplit_once('/') else { return false };
    match key {
        "rows_sha256" | "$blob_sha256" => true,
        "sha256" => recording.pointer(parent).is_some_and(|holder| holder.get("bytes").is_some()),
        _ => false,
    }
}

fn kind(difference: &Difference, reference: &Json, candidate: &Json, identifiers: &Identifiers) -> Kind {
    let pointer = difference.pointer.as_str();
    if table(pointer).is_some_and(|table| table.starts_with("package")) {
        return Kind::InstalledRules;
    }
    let texts = |recording: &Json| recording.pointer(pointer).and_then(Json::as_str).map(str::to_owned);
    if let (Some(left), Some(right)) = (texts(reference), texts(candidate)) {
        if identifiers.only(&left, &right) && !stands_for_content(pointer, reference) {
            return Kind::Identifier;
        }
    }
    match pointer.split('/').nth(1).unwrap_or("") {
        "steps" => Kind::Reply,
        "model_requests" => Kind::ModelRequest,
        "database" => Kind::Saved,
        "files" => Kind::File,
        _ => Kind::Run,
    }
}

/// Two normalised recordings with their files matched, and where they differ.
pub struct Matched {
    reference: Json,
    candidate: Json,
    /// The differences, in the recordings' order.
    pub differences: Vec<Difference>,
}

impl Matched {
    /// Compare two normalised recordings file by file rather than by position in the list of
    /// files, which one more file would shift. At most `limit` differences are listed.
    pub fn new(reference: &Json, candidate: &Json, limit: usize) -> Result<Self, String> {
        let (mut reference, mut candidate) = (reference.clone(), candidate.clone());
        match_files(&mut reference, &mut candidate, &Identifiers::new()?);
        let differences = compare(&reference, &candidate, limit);
        Ok(Self { reference, candidate, differences })
    }

    /// The kind of each difference, in the same order.
    pub fn kinds(&self) -> Result<Vec<Kind>, String> {
        let identifiers = Identifiers::new()?;
        let kind = |item| kind(item, &self.reference, &self.candidate, &identifiers);
        Ok(self.differences.iter().map(kind).collect())
    }
}

/// Key both lists of files by path, so each file is compared with its own counterpart. A file
/// whose path holds an identifier that changed is matched with the nearest such path. A file
/// one side lacks is `no such file` there and `a file` on the other.
fn match_files(reference: &mut Json, candidate: &mut Json, identifiers: &Identifiers) {
    let take =
        |recording: &mut Json| recording.get_mut("files").and_then(Json::as_array_mut).map(std::mem::take);
    let (Some(left), Some(right)) = (take(reference), take(candidate)) else { return };
    let path = |file: &Json| file["path"].as_str().unwrap_or_default().to_owned();
    let mut right: BTreeMap<String, Json> = right.into_iter().map(|file| (path(&file), file)).collect();
    let mut unmatched: Vec<Option<Json>> = left.iter().map(|file| right.remove(&path(file))).collect();
    for (file, found) in left.iter().zip(&mut unmatched).filter(|(_, found)| found.is_none()) {
        let own = path(file);
        let alike = |other: &&String| identifiers.only(&own, other);
        let shared = |other: &&String| own.bytes().zip(other.bytes()).take_while(|(a, b)| a == b).count();
        let nearest = right.keys().filter(alike).max_by_key(shared).cloned();
        *found = nearest.and_then(|name| right.remove(&name));
    }
    let (absent, present) = (|| Json::from("no such file"), || Json::from("a file"));
    let (mut left_files, mut right_files) = (Vec::new(), Vec::new());
    for (mut file, found) in left.into_iter().zip(unmatched) {
        let name = path(&file);
        let other = match found {
            Some(mut other) => {
                open_text(&mut file, &mut other);
                other
            }
            None => {
                file = present();
                absent()
            }
        };
        left_files.push((name.clone(), file));
        right_files.push((name, other));
    }
    for name in right.into_keys() {
        left_files.push((name.clone(), absent()));
        right_files.push((name, present()));
    }
    reference["files"] = left_files.into_iter().collect();
    candidate["files"] = right_files.into_iter().collect();
}

/// Where a file's text is JSON on both sides and holds different values, compare the values
/// rather than the text and its length.
fn open_text(left: &mut Json, right: &mut Json) {
    let parsed = |file: &Json| serde_json::from_str::<Json>(file.get("text")?.as_str()?).ok();
    let (Some(left_value), Some(right_value)) = (parsed(left), parsed(right)) else { return };
    if left_value == right_value {
        return;
    }
    for (file, value) in [(left, left_value), (right, right_value)] {
        file["text"] = value;
        file["bytes"] = Json::Null;
    }
}

/// The items of a list of plain values.
fn plain_list(value: Option<&Json>) -> Option<Vec<String>> {
    let items = value?.as_array()?;
    let plain = items.iter().all(|item| item.as_array().is_none() && item.as_object().is_none());
    plain.then(|| items.iter().map(Json::to_string).collect())
}

/// The items of `list` that `other` doesn't have, counting repeats.
fn missing_from(list: &[String], other: &[String]) -> Vec<String> {
    let mut other = other.to_vec();
    let mut missing = Vec::new();
    for item in list {
        match other.iter().position(|kept| kept == item) {
            Some(index) => {
                other.swap_remove(index);
            }
            None => missing.push(item.clone()),
        }
    }
    missing
}

/// A package a campaign plays on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Ruleset {
    package: String,
    version: String,
    hash: String,
}

impl Ruleset {
    fn short(&self) -> &str {
        self.hash.get(..12).unwrap_or(&self.hash)
    }
}

/// The rulesets a recording's campaigns are locked to.
fn rulesets(recording: &Json) -> BTreeSet<Ruleset> {
    let rows = recording.pointer("/database/tables/campaign_lock_memberships/rows").and_then(Json::as_array);
    rows.into_iter()
        .flatten()
        .filter(|row| row["role"] == "primary")
        .map(|row| {
            let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
            Ruleset { package: text("package_id"), version: text("version"), hash: text("content_sha256") }
        })
        .collect()
}

/// Each ruleset the candidate's campaigns play on, as one line. Give it the recordings as saved: a
/// session's rules may leave the package hash out.
pub fn ruleset_lines(reference: &Json, candidate: &Json) -> Vec<String> {
    let recorded = rulesets(reference);
    rulesets(candidate)
        .iter()
        .map(|ruleset| {
            let name = format!("{} {} ({})", ruleset.package, ruleset.version, ruleset.short());
            if recorded.contains(ruleset) {
                return format!("{name}, as recorded");
            }
            let before: Vec<String> = recorded
                .iter()
                .filter(|other| other.package == ruleset.package)
                .map(|other| format!("{} ({})", other.version, other.short()))
                .collect();
            if before.is_empty() {
                format!("{name}, not in the reference")
            } else {
                format!("{name}, recorded on {}", before.join(" and "))
            }
        })
        .collect()
}

/// One change, wherever it happened.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Change {
    kind: Kind,
    place: String,
    reference: String,
    candidate: String,
}

/// The same changes and rulesets across sessions.
#[derive(Default)]
pub struct Groups {
    /// How many times each session has each change.
    changes: BTreeMap<Change, BTreeMap<String, usize>>,
    rulesets: BTreeMap<String, BTreeSet<String>>,
    /// The most visible kind each session has.
    sessions: BTreeMap<String, Kind>,
}

impl Groups {
    /// Add one session: its candidate's `ruleset_lines`, and where it differs.
    pub fn add(&mut self, session: &str, rulesets: Vec<String>, matched: &Matched) -> Result<(), String> {
        let identifiers = Identifiers::new()?;
        let Matched { reference, candidate, differences } = matched;
        for line in rulesets {
            self.rulesets.entry(line).or_default().insert(session.to_owned());
        }
        // One item more in a list of plain values moves every item after it: that is one change.
        let mut longer_list: Option<String> = None;
        for difference in differences {
            let pointer = difference.pointer.as_str();
            if longer_list.as_ref().is_some_and(|list| pointer.starts_with(list.as_str())) {
                continue;
            }
            let kind = kind(difference, reference, candidate, &identifiers);
            let most = self.sessions.entry(session.to_owned()).or_insert(kind);
            *most = kind.min(*most);
            let mut change = Change {
                kind,
                place: identifiers.place(pointer),
                reference: identifiers.mask(&difference.reference),
                candidate: identifiers.mask(&difference.candidate),
            };
            let lists = (plain_list(reference.pointer(pointer)), plain_list(candidate.pointer(pointer)));
            if let (Some(left), Some(right)) = lists {
                longer_list = Some(format!("{pointer}/"));
                let side = |list: &[String], other: &[String]| {
                    let own = missing_from(list, other);
                    let named = if own.is_empty() {
                        String::new()
                    } else {
                        format!(", only here: {}", own.join(", "))
                    };
                    identifiers.mask(&format!("{}{named}", count(list.len(), "item")))
                };
                change.reference = side(&left, &right);
                change.candidate = side(&right, &left);
            }
            if kind == Kind::InstalledRules {
                change.place = format!("/database/tables/{}", table(pointer).unwrap_or_default());
                change.reference.clear();
                change.candidate.clear();
            }
            // Only identifiers, or the hash of content not in the recording: nothing to show.
            if change.reference == change.candidate {
                change.reference.clear();
                change.candidate.clear();
            }
            *self.changes.entry(change).or_default().entry(session.to_owned()).or_default() += 1;
        }
        Ok(())
    }

    /// The groups as text, at most `limit` changes of each kind.
    pub fn render(&self, limit: usize) -> String {
        let mut out = String::new();
        let names = |sessions: &mut dyn Iterator<Item = &String>| {
            sessions.map(String::as_str).collect::<Vec<_>>().join(" ")
        };
        let _ =
            writeln!(out, "{} by the most visible difference in each", count(self.sessions.len(), "session"));
        let mut by_kind = BTreeMap::<Kind, Vec<&String>>::new();
        for (session, kind) in &self.sessions {
            by_kind.entry(*kind).or_default().push(session);
        }
        for (kind, sessions) in &by_kind {
            let _ = writeln!(out, "  {}: {}", kind.name(), count(sessions.len(), "session"));
            let _ = writeln!(out, "    {}", names(&mut sessions.iter().copied()));
        }
        let _ = writeln!(out, "rules the campaigns played on");
        for (ruleset, sessions) in &self.rulesets {
            let _ = writeln!(out, "  {ruleset}: {}", count(sessions.len(), "session"));
            let _ = writeln!(out, "    {}", names(&mut sessions.iter()));
        }
        if self.rulesets.is_empty() {
            let _ = writeln!(out, "  no campaign has a ruleset");
        }
        let mut kinds: Vec<Kind> = self.changes.keys().map(|change| change.kind).collect();
        kinds.dedup();
        for kind in kinds {
            self.render_kind(&mut out, kind, limit, &names);
        }
        out
    }

    fn render_kind(
        &self,
        out: &mut String,
        kind: Kind,
        limit: usize,
        names: &dyn Fn(&mut dyn Iterator<Item = &String>) -> String,
    ) {
        // Changes the same sessions have are listed together, the most shared first.
        let mut shared = BTreeMap::<Vec<&String>, Vec<(&Change, usize)>>::new();
        for (change, sessions) in self.changes.iter().filter(|(change, _)| change.kind == kind) {
            shared.entry(sessions.keys().collect()).or_default().push((change, sessions.values().sum()));
        }
        let total: usize = shared.values().map(Vec::len).sum();
        let mut shared: Vec<_> = shared.into_iter().collect();
        shared.sort_by_key(|(sessions, _)| std::cmp::Reverse(sessions.len()));
        let _ = writeln!(out, "{}: {}", kind.name(), count(total, "change"));
        let mut left = limit;
        for (sessions, changes) in shared {
            if left == 0 {
                break;
            }
            let _ =
                writeln!(out, "  {}: {}", count(sessions.len(), "session"), names(&mut sessions.into_iter()));
            for (change, times) in changes.into_iter().take(left) {
                left -= 1;
                let _ = writeln!(out, "    {} ({})", change.place, count(times, "place"));
                if !change.reference.is_empty() || !change.candidate.is_empty() {
                    let _ = writeln!(out, "      reference: {}", change.reference);
                    let _ = writeln!(out, "      candidate: {}", change.candidate);
                }
            }
        }
        if total > limit {
            let _ = writeln!(out, "  and {} more", count(total - limit, "change"));
        }
    }
}

fn count(number: usize, word: &str) -> String {
    format!("{number} {word}{}", if number == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OLD: &str = "5e68819eb0f6f4d62ff5d5ff9874528e4ce5b6971284efb05ae6c071cb5e4b69";
    const NEW: &str = "d64e5c4ad4a7e9248dc58acbea6e43199f3f4eb1ab9945f0bf81fe0e8ee4318a";

    fn kinds_by_pointer(reference: &Json, candidate: &Json) -> Vec<(String, Kind)> {
        let matched = Matched::new(reference, candidate, 1000).unwrap();
        let kinds = matched.kinds().unwrap();
        matched.differences.into_iter().map(|item| item.pointer).zip(kinds).collect()
    }

    #[test]
    fn each_difference_has_the_kind_of_its_place_and_values() {
        let recording = |hash: &str, gold: i64, text: &str| {
            json!({
                "steps": [{"reply": {"lock": hash, "gold": gold}}],
                "model_requests": [{"body": {"text": text}}],
                "database": {"tables": {
                    "packages": {"row_count": gold, "rows_sha256": hash},
                    "campaigns": {"rows": [{"lock": format!("lock-{hash}"), "gold": gold}]},
                }},
                "files": [{"path": "a.txt", "text": text}],
                "stderr": [text],
            })
        };
        let found = kinds_by_pointer(&recording(OLD, 1, "old"), &recording(NEW, 2, "new"));
        let expected = [
            ("/steps/0/reply/lock", Kind::Identifier),
            ("/steps/0/reply/gold", Kind::Reply),
            ("/model_requests/0/body/text", Kind::ModelRequest),
            ("/database/tables/packages/row_count", Kind::InstalledRules),
            ("/database/tables/packages/rows_sha256", Kind::InstalledRules),
            ("/database/tables/campaigns/rows/0/lock", Kind::Identifier),
            ("/database/tables/campaigns/rows/0/gold", Kind::Saved),
            ("/files/a.txt/text", Kind::File),
            ("/stderr/0", Kind::Run),
        ];
        assert_eq!(found, expected.map(|(pointer, kind)| (pointer.to_owned(), kind)));
    }

    #[test]
    fn a_hash_standing_for_unseen_content_is_not_an_identifier() {
        let recording = |hash: &str| {
            json!({
                "steps": [{"bytes": 9, "sha256": hash}],
                "database": {"tables": {
                    "narration": {"row_count": 1, "rows_sha256": hash},
                    "images": {"rows": [{"data": {"$blob_sha256": hash, "length": 9}}]},
                }},
                "files": [{"path": "a.bin", "bytes": 9, "sha256": hash}],
            })
        };
        let kinds: Vec<Kind> =
            kinds_by_pointer(&recording(OLD), &recording(NEW)).into_iter().map(|(_, kind)| kind).collect();
        assert_eq!(kinds, [Kind::Reply, Kind::Saved, Kind::Saved, Kind::File]);
    }

    #[test]
    fn a_change_beside_an_identifier_or_past_the_shortened_text_is_seen() {
        let recording =
            |hash: &str, end: &str| json!({"steps": [{"text": format!("{hash} {} {end}", "x".repeat(300))}]});
        assert_eq!(kinds_by_pointer(&recording(OLD, "a"), &recording(NEW, "b"))[0].1, Kind::Reply);
        assert_eq!(kinds_by_pointer(&recording(OLD, "a"), &recording(NEW, "a"))[0].1, Kind::Identifier);
        let digits = |text: &str| json!({"steps": [{"text": text}]});
        assert_eq!(kinds_by_pointer(&digits("100000000000"), &digits("200000000000"))[0].1, Kind::Reply);
    }

    fn add(groups: &mut Groups, session: &str, reference: &Json, candidate: &Json) {
        let matched = Matched::new(reference, candidate, 1000).unwrap();
        groups.add(session, ruleset_lines(reference, candidate), &matched).unwrap();
    }

    #[test]
    fn files_are_compared_by_path_not_position() {
        let hero = |hash: &str, gold: i64| json!({"path": format!("heroes/{hash}.json"), "bytes": 11, "text": format!("{{\"gold\": {gold}}}")});
        let log = json!({"path": "log.txt", "bytes": 3, "text": "log"});
        let first = json!({"path": "a.txt", "bytes": 3, "text": "new"});
        let found =
            |left: Json, right: Json| kinds_by_pointer(&json!({"files": left}), &json!({"files": right}));
        let place = |rest: &str| format!("/files/heroes~1{OLD}.json{rest}");
        assert_eq!(
            found(json!([hero(OLD, 1), log]), json!([first, hero(NEW, 2), log])),
            [
                (place("/path"), Kind::Identifier),
                (place("/text/gold"), Kind::File),
                ("/files/a.txt".to_owned(), Kind::File),
            ]
        );
        assert_eq!(found(json!([hero(OLD, 1), log]), json!([hero(OLD, 1), log])), []);
        // The same values written differently are still a difference.
        let spaced = json!({"path": format!("heroes/{OLD}.json"), "bytes": 11, "text": "{\"gold\":  1}"});
        assert_eq!(found(json!([hero(OLD, 1)]), json!([spaced])), [(place("/text"), Kind::File)]);
    }

    #[test]
    fn the_same_change_in_two_sessions_is_one_group() {
        let recording = |hash: &str, pack: &[&str], before: usize| {
            let mut steps = vec![json!({}); before];
            steps.push(json!({"reply": {"pack": pack}}));
            json!({"steps": steps, "database": {"tables": {
                "packages": {"rows_sha256": hash},
                "campaign_lock_memberships": {"rows": [
                    {"package_id": "rules", "version": "1", "content_sha256": hash, "role": "primary"},
                    {"package_id": "setting", "version": "1", "content_sha256": NEW, "role": "dependency"},
                ]},
            }}})
        };
        let (old, new) = (["cloak", "rope"], ["cloak", "notebook", "rope"]);
        let mut groups = Groups::default();
        for (session, hash, before) in [("first", OLD, 0), ("second", NEW, 3)] {
            let (reference, candidate) = (recording(OLD, &old, before), recording(hash, &new, before));
            add(&mut groups, session, &reference, &candidate);
        }
        add(&mut groups, "third", &recording(OLD, &old, 0), &recording(NEW, &old, 0));
        let expected = "\
3 sessions by the most visible difference in each
  in a reply: 2 sessions
    first second
  in the installed rules: 1 session
    third
rules the campaigns played on
  rules 1 (5e68819eb0f6), as recorded: 1 session
    first
  rules 1 (d64e5c4ad4a7), recorded on 1 (5e68819eb0f6): 2 sessions
    second third
in a reply: 1 change
  2 sessions: first second
    /steps/*/reply/pack (2 places)
      reference: 2 items
      candidate: 3 items, only here: \"notebook\"
in the installed rules: 1 change
  2 sessions: second third
    /database/tables/packages (2 places)
identifiers only: 1 change
  2 sessions: second third
    /database/tables/campaign_lock_memberships/rows/*/content_sha256 (2 places)
";
        assert_eq!(groups.render(40), expected);
        assert!(groups.render(0).contains("in a reply: 1 change\n  and 1 change more\n"));
    }
}
